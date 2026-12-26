use super::{Kind, Mark, Position};
use crate::{theme::*, ui::controls::toolbar_button};
use gpui::{App, Div, Pixels, SharedString, Size, Window, div, prelude::*, px, rgb, svg};
use gpui_kit::{
    assets::IconName,
    component::{Selectable, button::Button},
};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum Tool {
    Draw(Kind),
    Erase,
}

const DRAW_ICON: IconName = IconName::PencilLine;

const TOOLS: &[ToolSpec] = &[
    (
        Tool::Draw(Kind::Pen),
        "pen",
        "Pen (P)",
        IconName::Pencil,
        "p",
    ),
    (
        Tool::Draw(Kind::Highlighter),
        "highlighter",
        "Highlighter (H)",
        IconName::Highlighter,
        "h",
    ),
    (
        Tool::Draw(Kind::Arrow),
        "arrow",
        "Draw arrow (A)",
        IconName::MoveUpRight,
        "a",
    ),
    (
        Tool::Erase,
        "eraser",
        "Erase strokes (E)",
        IconName::Eraser,
        "e",
    ),
];

const COLORS: [(&str, u32); 8] = [
    ("Red", 0xff746b),
    ("Orange", 0xffa456),
    ("Yellow", 0xffda58),
    ("Green", 0x62d997),
    ("Blue", 0x65b3ff),
    ("Purple", 0xbb93ff),
    ("White", TEXT),
    ("Black", 0x121212),
];

impl Tool {
    pub(in crate::ui) fn shortcut(key: &str) -> Option<Self> {
        TOOLS
            .iter()
            .find(|(.., shortcut)| *shortcut == key)
            .map(|(tool, ..)| *tool)
    }
}

struct Style {
    color: u32,
    weight: usize,
}

/// The chosen tool, and how the pen and the highlighter are set.
pub(in crate::ui) struct Tools {
    pub(in crate::ui) tool: Option<Tool>,
    pub(in crate::ui) styles_open: bool,
    pen: Style,
    highlighter: Style,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            tool: None,
            styles_open: false,
            pen: Style {
                color: 0xff746b,
                weight: 1,
            },
            highlighter: Style {
                color: 0xffda58,
                weight: 1,
            },
        }
    }
}

/// What was chosen in the toolbar.
#[derive(Clone, Copy)]
pub(in crate::ui) enum Action {
    Tool(Tool),
    Palette,
    Color(u32),
    Weight(usize),
}

impl Tools {
    pub(in crate::ui) fn close(&mut self) {
        self.tool = None;
        self.styles_open = false;
    }

    /// Starts a stroke that looks `zoom` times larger on the screen.
    pub(in crate::ui) fn mark(&self, kind: Kind, zoom: f64, start: Position) -> Mark {
        let style = self.style();
        let widths = if kind == Kind::Highlighter {
            [10., 18., 32.]
        } else {
            [2., 4., 8.]
        };
        Mark::new(kind, style.color, widths[style.weight] / zoom, start)
    }

    fn style(&self) -> &Style {
        if self.tool == Some(Tool::Draw(Kind::Highlighter)) {
            &self.highlighter
        } else {
            &self.pen
        }
    }

    fn style_mut(&mut self) -> &mut Style {
        if self.tool == Some(Tool::Draw(Kind::Highlighter)) {
            &mut self.highlighter
        } else {
            &mut self.pen
        }
    }

    /// The palette belongs to a pen, so opening it from the eraser takes one.
    pub(in crate::ui) fn apply(&mut self, action: Action) {
        match action {
            Action::Tool(tool) => {
                self.tool = Some(tool);
                self.styles_open = false;
            }
            Action::Palette => {
                if !matches!(self.tool, Some(Tool::Draw(_))) {
                    self.tool = Some(Tool::Draw(Kind::Pen));
                }
                self.styles_open = !self.styles_open;
            }
            Action::Color(color) => self.style_mut().color = color,
            Action::Weight(weight) => self.style_mut().weight = weight,
        }
    }
}

fn button(
    id: impl Into<SharedString>,
    label: &'static str,
    side: Pixels,
    selected: bool,
) -> Button {
    let id = id.into();
    let selector = id.to_string();
    toolbar_button(id)
        .debug_selector(move || selector)
        .accessibility_label(label)
        .tooltip(label)
        .size(side)
        .p_0()
        .selected(selected)
        .toggled(selected)
        .when(selected, |b| b.bg(rgb(0x182b40)))
}

fn panel() -> Div {
    div()
        .occlude()
        .flex()
        .flex_col()
        .p(px(3.))
        .bg(rgb(RAISED))
        .border_1()
        .border_color(rgb(LINE))
        .rounded(px(6.))
        .shadow_md()
}

fn swatch(color: u32) -> Div {
    div()
        .size(px(18.))
        .rounded_full()
        .bg(rgb(color))
        .border_1()
        .border_color(rgb(if color == 0x121212 { MUTED } else { color }))
}

pub(in crate::ui) struct ToolbarLayout {
    /// The side of a color, which the tools' buttons surround with some room.
    action: Pixels,
    columns: usize,
    top: Pixels,
    pub(in crate::ui) width: Pixels,
}

impl ToolbarLayout {
    pub(in crate::ui) fn new(room: Size<Pixels>, action: Pixels) -> Self {
        let size = action + px(8.);
        let foot = if room.width < px(440.) {
            px(104.)
        } else {
            px(60.)
        };
        let available = (room.height - foot - px(8.)).max(px(0.));
        // Keep the rail clear of the zoom controls, even in a short window.
        let rows = ((f32::from(available - px(16.)) / f32::from(size)) as usize)
            .saturating_sub(1)
            .max(1);
        let columns = if room.height == px(0.) {
            1
        } else {
            TOOLS.len().div_ceil(rows)
        };
        let height = size * (TOOLS.len().div_ceil(columns) + 1) as f32 + px(16.);
        let top = ((room.height - height) / 2.)
            .min(available - height)
            .max(px(6.));
        Self {
            action,
            columns,
            top,
            width: size * columns as f32 + px(8.),
        }
    }
}

type Act = Rc<dyn Fn(Action, &mut Window, &mut App)>;

type ToolSpec = (Tool, &'static str, &'static str, IconName, &'static str);

fn tool_button(
    tools: &Tools,
    name: &str,
    &(item, id, label, ref icon, _): &ToolSpec,
    size: Pixels,
) -> Button {
    let selected = tools.tool == Some(item);
    let label = if item == Tool::Draw(Kind::Arrow) && tools.tool.is_none() {
        "Draw arrow"
    } else {
        label
    };
    let color = if selected {
        ACCENT_HOVER
    } else {
        TEXT_SECONDARY
    };
    button(format!("{name}-{id}"), label, size, selected)
        .child(svg().path(icon.path()).size(px(19.)).text_color(rgb(color)))
}

fn palette(tools: &Tools, name: &str, size: Pixels) -> Button {
    button(
        format!("{name}-ink"),
        "Ink color and thickness",
        size,
        tools.styles_open,
    )
    .aria_expanded(tools.styles_open)
    .child(swatch(tools.style().color))
}

/// Turns drawing on and off.
pub(in crate::ui) fn draw_button(id: &'static str, on: bool, size: Pixels) -> Button {
    let label = if on { "Stop drawing" } else { "Draw" };
    button(id, label, size, on).child(
        svg()
            .path(DRAW_ICON.path())
            .size(px(17.))
            .text_color(rgb(if on { ACCENT_HOVER } else { TEXT_SECONDARY })),
    )
}

/// The tools in one line, for a page that has a toolbar of its own. The
/// Canvas rail would lie over a page that cannot be panned from under it.
pub(in crate::ui) fn row(
    tools: &Tools,
    name: &str,
    action: Pixels,
    act: impl Fn(Action, &mut Window, &mut App) + 'static,
) -> Div {
    let act: Act = Rc::new(act);
    let on_click = |action: Action| {
        let act = act.clone();
        move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| act(action, window, cx)
    };
    div()
        .flex()
        .items_center()
        .children(TOOLS.iter().map(|spec| {
            tool_button(tools, name, spec, action).on_click(on_click(Action::Tool(spec.0)))
        }))
        .child(
            div()
                .relative()
                .child(palette(tools, name, action).on_click(on_click(Action::Palette)))
                .when(tools.styles_open, |palette| {
                    palette.child(
                        div().absolute().top_full().right_0().child(gpui::deferred(
                            gpui::anchored()
                                .snap_to_window_with_margin(px(8.))
                                .child(styles(tools.style(), action, on_click)),
                        )),
                    )
                }),
        )
}

/// The rail at the right edge of the page. `name` starts its buttons' IDs.
pub(in crate::ui) fn toolbar(
    tools: &Tools,
    name: &str,
    layout: ToolbarLayout,
    act: impl Fn(Action, &mut Window, &mut App) + 'static,
) -> Div {
    let act: Act = Rc::new(act);
    let ToolbarLayout {
        action,
        columns,
        top,
        width,
    } = layout;
    let size = action + px(8.);
    let on_click = |action: Action| {
        let act = act.clone();
        move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| act(action, window, cx)
    };
    let rail = panel()
        .w(width)
        .flex_none()
        .children(TOOLS.chunks(columns).map(|row| {
            div().flex().children(row.iter().map(|spec| {
                tool_button(tools, name, spec, size).on_click(on_click(Action::Tool(spec.0)))
            }))
        }))
        .child(div().mx(px(5.)).my(px(3.)).h(px(1.)).bg(rgb(LINE)))
        .child(
            div()
                .flex()
                .justify_center()
                .child(palette(tools, name, size).on_click(on_click(Action::Palette))),
        );
    div()
        .absolute()
        .right(px(14.))
        .top(top)
        .flex()
        .items_center()
        .gap(px(8.))
        .when(tools.styles_open, |bar| {
            bar.child(styles(tools.style(), action, on_click))
        })
        .child(rail)
}

fn styles<F>(style: &Style, size: Pixels, on_click: impl Fn(Action) -> F) -> Div
where
    F: Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
{
    panel()
        .children(COLORS.chunks(4).map(|row| {
            div().flex().children(row.iter().map(|&(label, color)| {
                button(label, label, size, style.color == color)
                    .child(swatch(color))
                    .on_click(on_click(Action::Color(color)))
            }))
        }))
        .child(div().mx(px(5.)).my(px(3.)).h(px(1.)).bg(rgb(LINE)))
        .child(
            div().flex().justify_between().children(
                ["Thin", "Medium", "Thick"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, label)| {
                        button(label, label, size, style.weight == i)
                            .w(size * (4. / 3.))
                            .child(
                                div()
                                    .w(px(23.))
                                    .h(px([2., 4., 8.][i]))
                                    .rounded_full()
                                    .bg(rgb(TEXT_SECONDARY)),
                            )
                            .on_click(on_click(Action::Weight(i)))
                    }),
            ),
        )
}

#[test]
fn draw_button_and_tools_have_artwork() {
    use crate::ui::icons::IconAssets;
    use gpui::{AssetSource, SvgRenderer};
    use std::sync::Arc;

    let renderer = SvgRenderer::new(Arc::new(IconAssets));
    let tools = TOOLS.iter().map(|(.., icon, _)| *icon);
    for icon in std::iter::once(DRAW_ICON).chain(tools) {
        let path = icon.path();
        let svg = IconAssets.load(&path).unwrap().unwrap();
        let image = renderer.render_single_frame(&svg, 1.).unwrap();
        let (pixels, _) = image.as_bytes(0).unwrap().as_chunks::<4>();
        assert!(pixels.iter().any(|pixel| pixel[3] != 0), "blank {path}");
    }
}
