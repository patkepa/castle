use super::{Kind, Mark, Nib, Position};
use crate::{theme::*, ui::controls::toolbar_button};
use gpui::{
    App, Div, HitboxBehavior, Pixels, SharedString, Size, TouchDragEvent, TouchPhase, Window,
    canvas, div, prelude::*, px, rgb, svg,
};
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

#[derive(Clone)]
struct Style {
    color: u32,
    weight: usize,
}

/// The chosen tool, and how the pen and the highlighter are set.
#[derive(Clone)]
pub(in crate::ui) struct Tools {
    pub(in crate::ui) tool: Option<Tool>,
    pub(in crate::ui) styles_open: bool,
    previous: Tool,
    pen: Style,
    highlighter: Style,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            tool: None,
            styles_open: false,
            previous: Tool::Draw(Kind::Pen),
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
        if let Some(current) = self.tool.take() {
            self.previous = current;
        }
        self.styles_open = false;
    }

    #[cfg(any(target_os = "ios", test))]
    pub(super) fn switch(&self, eraser: bool) -> Option<Tool> {
        let current = self.tool?;
        Some(if eraser && current != Tool::Erase {
            Tool::Erase
        } else if current != self.previous {
            self.previous
        } else if current == Tool::Draw(Kind::Pen) {
            Tool::Erase
        } else {
            Tool::Draw(Kind::Pen)
        })
    }

    /// Starts a stroke that looks `zoom` times larger on the screen.
    pub(in crate::ui) fn mark(
        &self,
        kind: Kind,
        zoom: f64,
        start: Position,
        nib: Option<Nib>,
    ) -> Mark {
        let style = self.style();
        let widths = if kind == Kind::Highlighter {
            [10., 18., 32.]
        } else {
            [2., 4., 8.]
        };
        Mark::new(kind, style.color, widths[style.weight] / zoom, start).with_nib(nib)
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
                if let Some(old) = self.tool.replace(tool)
                    && old != tool
                {
                    self.previous = old;
                }
                self.styles_open = false;
            }
            Action::Palette => {
                if !matches!(self.tool, Some(Tool::Draw(_))) {
                    self.apply(Action::Tool(Tool::Draw(Kind::Pen)));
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

/// Keep touches on the toolbar out of GPUI's pan recognizer. A finger can
/// move past the scroll threshold while still firmly inside a single button.
pub(super) fn activate(button: Button, run: impl Fn(&mut Window, &mut App) + 'static) -> Button {
    let run = Rc::new(run);
    let touch = run.clone();
    button.on_click(move |_, window, cx| run(window, cx)).child(
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    // GPUI keeps the hit test at the drag's starting point.
                    if !phase.bubble() || !hitbox.is_hovered(window) {
                        return;
                    }
                    cx.stop_propagation();
                    match event.phase {
                        // Claim the gesture so a tap won't also fire on_click.
                        TouchPhase::Started => window.prevent_default(),
                        TouchPhase::Ended if hitbox.is_hovered_at(event.position, window) => {
                            touch(window, cx);
                        }
                        _ => {}
                    }
                });
            },
        )
        .absolute()
        .inset_0(),
    )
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

/// The pencil expands into the same tools as Canvas. A close button
/// takes its place so it is distinct from the pen in the open toolbar.
pub(super) fn draw_button(id: &'static str, on: bool, size: Pixels) -> Button {
    let label = if on { "Stop drawing" } else { "Draw" };
    let glyph = if on {
        crate::ui::icons::icon("cross", 16, TEXT_SECONDARY)
    } else {
        svg()
            .path(DRAW_ICON.path())
            .size(px(19.))
            .text_color(rgb(TEXT_SECONDARY))
    };
    let modifier = if cfg!(target_os = "macos") {
        "Option"
    } else {
        "Alt"
    };
    button(id, label, size, false)
        .toggled(on)
        .aria_expanded(on)
        .tooltip(format!("{label} · {modifier}-drag to move"))
        .child(glyph)
}

/// The Canvas rail, with space below it for the board controls.
pub(in crate::ui) fn toolbar(
    tools: &Tools,
    name: &str,
    layout: ToolbarLayout,
    act: impl Fn(Action, &mut Window, &mut App) + 'static,
) -> Div {
    let (rail, palette) = panels(tools, name, layout.action, layout.columns, false, None, act);
    div()
        .absolute()
        .right(px(14.))
        .top(layout.top)
        .flex()
        .items_center()
        .gap(px(8.))
        .children(palette)
        .child(rail.w(layout.width))
}

/// Canvas always shows the tools. Calendar and Notes add a toggle and
/// turn the rail sideways when attached to a horizontal edge.
pub(super) fn panels(
    tools: &Tools,
    name: &str,
    action: Pixels,
    columns: usize,
    horizontal: bool,
    toggle: Option<Button>,
    act: impl Fn(Action, &mut Window, &mut App) + 'static,
) -> (Div, Option<Div>) {
    let rail = panel()
        .flex_none()
        .items_center()
        .when(horizontal, |rail| rail.flex_row());
    if tools.tool.is_none() && toggle.is_some() {
        return (rail.children(toggle), None);
    }
    let act: Act = Rc::new(act);
    let size = action + px(8.);
    let bind = |button, action| {
        let act = act.clone();
        activate(button, move |window, cx| act(action, window, cx))
    };
    let divider = || {
        let line = div().bg(rgb(LINE));
        if horizontal {
            line.mx(px(3.)).w(px(1.)).h(size - px(10.))
        } else {
            line.my(px(3.)).h(px(1.)).w(size * columns as f32 - px(10.))
        }
    };
    let buttons = div()
        .flex()
        .flex_col()
        .children(TOOLS.chunks(columns).map(|row| {
            div().flex().children(
                row.iter()
                    .map(|spec| bind(tool_button(tools, name, spec, size), Action::Tool(spec.0))),
            )
        }));
    let rail = rail
        .child(buttons)
        .child(divider())
        .child(bind(palette(tools, name, size), Action::Palette))
        .when_some(toggle, |rail, toggle| rail.child(divider()).child(toggle));
    let styles = tools
        .styles_open
        .then(|| styles(tools.style(), action, bind));
    (rail, styles)
}

fn styles(style: &Style, size: Pixels, bind: impl Fn(Button, Action) -> Button) -> Div {
    panel()
        .children(COLORS.chunks(4).map(|row| {
            div().flex().children(row.iter().map(|&(label, color)| {
                bind(
                    button(label, label, size, style.color == color).child(swatch(color)),
                    Action::Color(color),
                )
            }))
        }))
        .child(div().mx(px(5.)).my(px(3.)).h(px(1.)).bg(rgb(LINE)))
        .child(
            div().flex().justify_between().children(
                ["Thin", "Medium", "Thick"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, label)| {
                        bind(
                            button(label, label, size, style.weight == i)
                                .w(size * (4. / 3.))
                                .child(
                                    div()
                                        .w(px(23.))
                                        .h(px([2., 4., 8.][i]))
                                        .rounded_full()
                                        .bg(rgb(TEXT_SECONDARY)),
                                ),
                            Action::Weight(i),
                        )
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

#[test]
fn pencil_switches_back_to_the_previous_tool_with_its_own_style() {
    let mut tools = Tools::default();
    let pen = Tool::Draw(Kind::Pen);
    let highlighter = Tool::Draw(Kind::Highlighter);
    assert!(tools.switch(true).is_none());
    tools.apply(Action::Tool(pen));
    tools.apply(Action::Tool(highlighter));
    tools.apply(Action::Color(0x123456));
    for (eraser, expected) in [
        (false, pen),
        (false, highlighter),
        (true, Tool::Erase),
        (true, highlighter),
    ] {
        let next = tools.switch(eraser).unwrap();
        assert!(next == expected);
        tools.apply(Action::Tool(next));
    }
    assert_eq!(tools.style().color, 0x123456);
    tools.close();
    assert!(tools.switch(false).is_none());
}
