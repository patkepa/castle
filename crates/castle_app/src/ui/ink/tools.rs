mod colors;
mod menu;
mod styles;
use super::{Edit, Lasers, Selection};
use serde::{Deserialize, Serialize};
pub(in crate::ui) use styles::Styles;
#[cfg(test)]
use styles::{ERASER_WIDTHS, HIGHLIGHTER_WIDTHS, PEN_WIDTHS};

use super::{Kind, Mark, Nib, Position};
use crate::{
    theme::*,
    ui::{
        CastleApp,
        brick::CORNER,
        controls::toolbar_button,
        icons::{glyph, icon},
        panel::afloat,
    },
};
use colors::Color;
use gpui::{
    App, Context, Div, HitboxBehavior, Pixels, SharedString, Size, TouchDragEvent, TouchPhase,
    Window, canvas, div, prelude::*, px, rgb,
};
use gpui_kit::component::{Selectable, button::Button};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum Tool {
    Draw(Kind),
    Erase,
    Shape(Shape),
    Stamp,
    Brush(Brush),
    Lasso,
    Move,
    Laser,
    Pick,
    Fill,
    Smart,
    Event,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::ui) enum Brush {
    Pencil,
    Fountain,
    Marker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum Shape {
    Line,
    Rectangle,
    Ellipse,
    Triangle,
    Diamond,
    Check,
    Star,
    Cross,
    Question,
}

const TOOLS: &[ToolSpec] = &[
    (Tool::Draw(Kind::Pen), "pen", "Pen (P)", "pen", "p"),
    (
        Tool::Draw(Kind::Highlighter),
        "highlighter",
        "Highlighter (H)",
        "highlighter",
        "h",
    ),
    (
        Tool::Shape(Shape::Rectangle),
        "shapes",
        "Shapes (S)",
        "shapes",
        "s",
    ),
    (
        Tool::Draw(Kind::Arrow),
        "arrow",
        "Draw arrow (A)",
        "arrow",
        "a",
    ),
    (Tool::Lasso, "lasso", "Lasso (Q)", "lasso", "q"),
    (Tool::Erase, "eraser", "Eraser options (E)", "eraser", "e"),
    (
        Tool::Laser,
        "more-ink",
        "More drawing tools",
        "ink-more",
        "z",
    ),
];

const SIZES: [&str; 5] = ["Extra thin", "Thin", "Medium", "Thick", "Extra thick"];

impl Tool {
    fn icon(self, filled: bool) -> &'static str {
        match self {
            Self::Draw(Kind::Pen) => "pen",
            Self::Draw(Kind::Highlighter) => "highlighter",
            Self::Draw(Kind::Arrow) => "arrow",
            Self::Erase => "eraser",
            Self::Brush(Brush::Pencil) => "ink-pencil",
            Self::Brush(Brush::Fountain) => "ink-fountain",
            Self::Brush(Brush::Marker) => "ink-marker",
            Self::Shape(shape) => match shape {
                Shape::Line => "ink-line",
                Shape::Rectangle => {
                    if filled {
                        "ink-rectangle-solid"
                    } else {
                        "ink-rectangle"
                    }
                }
                Shape::Ellipse => {
                    if filled {
                        "ink-ellipse-solid"
                    } else {
                        "ink-ellipse"
                    }
                }
                Shape::Triangle => {
                    if filled {
                        "ink-triangle-solid"
                    } else {
                        "ink-triangle"
                    }
                }
                Shape::Diamond => {
                    if filled {
                        "ink-diamond-solid"
                    } else {
                        "ink-diamond"
                    }
                }
                Shape::Check => "tick",
                Shape::Star => "ink-star",
                Shape::Cross => "cross",
                Shape::Question => "ink-question",
            },
            Self::Stamp => "ink-stamp",
            Self::Lasso => "lasso",
            Self::Move => "move",
            Self::Laser => "ink-laser",
            Self::Fill => "ink-fill",
            Self::Pick => "ink-picker",
            Self::Smart => "ink-smart",
            Self::Event => "calendar",
        }
    }

    pub(in crate::ui) fn shortcut(key: &str) -> Option<Self> {
        TOOLS
            .iter()
            .find(|(.., shortcut)| *shortcut == key)
            .map(|(tool, ..)| *tool)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum Panel {
    Colors,
    Wheel,
    Size,
    Eraser,
    Pens,
    Shapes,
    More,
    Stamps,
    Selection,
    Links(usize),
}

/// One sweep uses the same mode and radius until the pointer lifts.
#[derive(Clone, Copy)]
pub(in crate::ui) struct Eraser {
    pub(in crate::ui) radius: f64,
    pub(super) partial: bool,
}

/// Per-page tool and gesture state, with style choices shared across the project.
#[derive(Clone)]
pub(in crate::ui) struct Tools {
    pub(in crate::ui) tool: Option<Tool>,
    pub(super) panel: Option<Panel>,
    selection_actions: bool,
    saved_page: usize,
    pub(in crate::ui) selection: Selection,
    pub(super) filled: bool,
    pub(super) stamp: Option<Rc<Mark>>,
    pub(in crate::ui) lasers: Lasers,
    pub(in crate::ui) styles: Styles,
    preview_color: Option<Color>,
    menu_page: usize,
    previous: Tool,
    partial_eraser: bool,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            tool: None,
            panel: None,
            selection_actions: true,
            saved_page: 0,
            selection: Selection::default(),
            filled: false,
            stamp: None,
            lasers: Lasers::default(),
            menu_page: 0,
            styles: Styles::default(),
            preview_color: None,
            previous: Tool::Draw(Kind::Pen),
            partial_eraser: false,
        }
    }
}

/// What was chosen in the toolbar.
#[derive(Clone)]
pub(in crate::ui) enum Action {
    Panel(Panel),
    Edit(Edit),
    MenuPage(usize),
    ShapeFill(bool),
    Stamp(Rc<Mark>),
    Tool(Tool),
    Eraser,
    Partial(bool),
    Palette,
    Size,
    Wheel,
    PreviewColor(Color),
    Color(Color),
    SavedPage(usize),
    Weight(usize),
}

impl Tools {
    pub(in crate::ui) fn with_move_only_lasso() -> Self {
        Self {
            selection_actions: false,
            ..Self::default()
        }
    }

    pub(super) fn selection_panel(&self) -> Option<Panel> {
        (self.selection_actions && !self.selection.keys.is_empty()).then_some(Panel::Selection)
    }

    pub(in crate::ui) fn eraser(&self, zoom: f64) -> Eraser {
        let diameter = if self.partial_eraser {
            self.styles.get(Tool::Erase).width()
        } else {
            16
        };
        Eraser {
            radius: f64::from(diameter) / (2. * zoom),
            partial: self.partial_eraser,
        }
    }

    pub(in crate::ui) fn close(&mut self) {
        if let Some(current) = self.tool.take() {
            self.previous = current;
        }
        self.deselect();
        self.dismiss_panel();
    }

    pub(in crate::ui) fn dismiss_panel(&mut self) {
        self.preview_color = None;
        self.menu_page = 0;
        self.panel = None;
        self.saved_page = 0;
    }

    pub(in crate::ui) fn choosing_tool(&self) -> bool {
        matches!(
            self.panel,
            Some(Panel::Pens | Panel::Shapes | Panel::More | Panel::Stamps)
        )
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
        let width = f64::from(style.width()) / zoom;
        Mark::new(kind, style.color.rgb(), width, start).with_nib(nib)
    }

    pub(in crate::ui) fn rgb(&self) -> u32 {
        self.style().color.rgb()
    }

    pub(in crate::ui) fn picked(&mut self, color: u32) {
        let tool = match self.previous {
            Tool::Erase | Tool::Move | Tool::Pick | Tool::Event => Tool::Draw(Kind::Pen),
            tool => tool,
        };
        self.apply(Action::Tool(tool));
        self.apply(Action::Color(color.into()));
    }

    pub(in crate::ui) fn apply(&mut self, action: Action) {
        self.preview_color = None;
        match action {
            Action::Edit(_) => {}
            Action::MenuPage(n) => self.menu_page = n,
            Action::Panel(panel) => {
                let show = self.panel != Some(panel);
                self.dismiss_panel();
                if show {
                    self.panel = Some(panel);
                }
            }
            Action::ShapeFill(filled) => self.filled = filled,
            Action::Stamp(stamp) => {
                self.stamp = Some(stamp);
                self.apply(Action::Tool(Tool::Stamp));
            }
            Action::Tool(tool) => {
                if tool != Tool::Lasso {
                    self.deselect();
                }
                if let Some(old) = self.tool.replace(tool)
                    && old != tool
                {
                    self.previous = old;
                }
                self.dismiss_panel();
            }
            Action::Eraser => {
                self.apply(Action::Tool(Tool::Erase));
                self.panel = Some(Panel::Eraser);
            }
            Action::Partial(partial) => self.partial_eraser = partial,
            Action::Size if self.tool == Some(Tool::Erase) => {
                let close = self.panel == Some(Panel::Eraser) && self.partial_eraser;
                self.partial_eraser = true;
                self.panel = (!close).then_some(Panel::Eraser);
            }
            Action::Palette | Action::Size => {
                if matches!(
                    self.tool,
                    None | Some(Tool::Erase | Tool::Pick | Tool::Event)
                ) {
                    self.apply(Action::Tool(Tool::Draw(Kind::Pen)));
                }
                self.saved_page = 0;
                self.panel = if matches!(action, Action::Size) {
                    (self.panel != Some(Panel::Size)).then_some(Panel::Size)
                } else {
                    (!self.colors_open()).then_some(Panel::Colors)
                };
            }
            Action::Wheel => {
                self.panel = Some(if self.panel == Some(Panel::Wheel) {
                    Panel::Colors
                } else {
                    Panel::Wheel
                });
            }
            Action::PreviewColor(color) => self.preview_color = Some(color),
            Action::Color(color) => self.change_style(|style| style.color = color),
            Action::SavedPage(page) => self.saved_page = page,
            Action::Weight(weight) => self.change_style(|style| style.weight = weight),
        }
    }

    fn colors_open(&self) -> bool {
        matches!(self.panel, Some(Panel::Colors | Panel::Wheel))
    }
}

fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    side: Pixels,
    selected: bool,
) -> Button {
    let id = id.into();
    let label = label.into();
    let selector = id.to_string();
    toolbar_button(id)
        .debug_selector(move || selector)
        .accessibility_label(label.clone())
        .tooltip(label)
        .size(side)
        .p_0()
        .selected(selected)
        .toggled(selected)
        .when(selected, |b| b.bg(rgb(BUTTON)))
}

/// Keep touches on the toolbar out of GPUI's pan recognizer. A finger can
/// move past the scroll threshold while still firmly inside a single button.
pub(in crate::ui) fn activate(
    button: Button,
    run: impl Fn(&mut Window, &mut App) + 'static,
) -> Button {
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
    afloat(div())
        .occlude()
        .flex_none()
        .flex()
        .flex_col()
        .p(px(4.))
}

/// A small block of a color. The dark ones need an edge to be seen.
pub(in crate::ui) fn swatch(color: u32) -> Div {
    let dark = color.to_be_bytes()[1..].iter().all(|part| *part < 0x40);
    div()
        .size(px(16.))
        .rounded(CORNER)
        .bg(rgb(color))
        .when(dark, |block| block.border_1().border_color(rgb(MUTED)))
}

type Act = Rc<dyn Fn(Action, &mut Window, &mut App)>;

type ToolSpec = (Tool, &'static str, &'static str, &'static str, &'static str);

fn tool_button(
    tools: &Tools,
    name: &str,
    &(item, id, label, shape, _): &ToolSpec,
    size: Pixels,
) -> Button {
    let active = match item {
        Tool::Draw(Kind::Pen) => matches!(tools.tool, Some(Tool::Brush(_) | Tool::Draw(Kind::Pen))),
        Tool::Draw(Kind::Highlighter) => matches!(
            tools.tool,
            Some(Tool::Smart | Tool::Draw(Kind::Highlighter))
        ),
        Tool::Shape(_) => {
            matches!(tools.tool, Some(Tool::Shape(_) | Tool::Stamp))
        }
        Tool::Laser => {
            matches!(
                tools.tool,
                Some(Tool::Laser | Tool::Pick | Tool::Fill | Tool::Event)
            )
        }
        _ => tools.tool == Some(item),
    };
    let shape = tools
        .tool
        .filter(|_| active)
        .map_or(shape, |tool| tool.icon(tools.filled));
    let label = if item == Tool::Draw(Kind::Arrow) && tools.tool.is_none() {
        "Draw arrow"
    } else {
        label
    };
    let expanded = match item {
        Tool::Draw(Kind::Pen) => Some(Panel::Pens),
        Tool::Shape(_) => Some(Panel::Shapes),
        Tool::Laser => Some(Panel::More),
        Tool::Lasso => tools.selection_panel(),
        Tool::Erase => Some(Panel::Eraser),
        _ => None,
    };
    let selected = active || expanded.is_some_and(|p| tools.panel == Some(p));
    let label = match (item, tools.tool) {
        (Tool::Draw(Kind::Highlighter), Some(Tool::Smart)) => "Text highlight",
        (Tool::Shape(_), Some(Tool::Shape(shape))) => match shape {
            Shape::Rectangle => "Rectangle · Shapes",
            Shape::Ellipse => "Ellipse · Shapes",
            Shape::Triangle => "Triangle · Shapes",
            Shape::Diamond => "Diamond · Shapes",
            Shape::Line => "Line · Shapes",
            Shape::Star => "Star · Stamps",
            Shape::Question => "Question · Stamps",
            Shape::Check => "Check · Stamps",
            Shape::Cross => "Cross · Stamps",
        },
        (Tool::Shape(_), Some(Tool::Stamp)) => "Custom stamp · Shapes",
        (Tool::Draw(Kind::Pen), Some(Tool::Brush(brush))) => match brush {
            Brush::Pencil => "Pencil · Pen options",
            Brush::Marker => "Marker · Pen options",
            Brush::Fountain => "Fountain pen · Pen options",
        },
        (Tool::Laser, Some(Tool::Laser)) => "Laser pointer (Z) · More tools",
        (Tool::Laser, Some(Tool::Pick)) => "Eyedropper · More tools",
        (Tool::Laser, Some(Tool::Fill)) => "Fill · More tools",
        (Tool::Laser, Some(Tool::Event)) => "Event draft · More tools",
        _ => label,
    };
    button(format!("{name}-{id}"), label, size, selected)
        .when_some(expanded, |button, panel| {
            button.aria_expanded(tools.panel == Some(panel))
        })
        .child(glyph(shape, 15., if selected { TEXT } else { QUIET }))
}

fn size_preview(weight: usize, width: u8, selected: bool, eraser: bool) -> Div {
    let color = if selected {
        ACCENT_HOVER
    } else {
        TEXT_SECONDARY
    };
    div()
        .flex()
        .flex_col()
        .items_center()
        .text_size(px(11.))
        .line_height(px(14.))
        .text_color(rgb(color))
        .child(
            div().h(px(16.)).flex().items_center().child(
                div()
                    .when(eraser, |tip| tip.size(px([4., 7., 10., 13., 16.][weight])))
                    .when(!eraser, |tip| {
                        tip.w(px(21.)).h(px([1., 2., 4., 7., 11.][weight]))
                    })
                    .rounded_full()
                    .bg(rgb(color)),
            ),
        )
        .child(width.to_string())
}

/// The pencil expands into the same tools as Canvas. A close button
/// takes its place so it is distinct from the pen in the open toolbar.
pub(super) fn draw_button(id: &'static str, on: bool, size: Pixels, hold: bool) -> Button {
    let label = if on { "Stop drawing" } else { "Draw" };
    let glyph = if on {
        icon("cross", 16, QUIET)
    } else {
        glyph("draw", 16., QUIET)
    };
    let gesture = if hold {
        "Hold and drag"
    } else if cfg!(target_os = "macos") {
        "Option-drag"
    } else {
        "Alt-drag"
    };
    button(id, label, size, false)
        .toggled(on)
        .aria_expanded(on)
        .tooltip(format!("{label} · {gesture} to move"))
        .child(glyph)
}

pub(in crate::ui) struct Toolbar<'a> {
    tools: &'a Tools,
    name: &'static str,
    action: Pixels,
    act: Act,
}

impl<'a> Toolbar<'a> {
    pub(in crate::ui) fn new(
        tools: &'a Tools,
        name: &'static str,
        action: Pixels,
        act: impl Fn(Action, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            tools,
            name,
            action,
            act: Rc::new(act),
        }
    }

    fn bind(&self, button: Button, action: Action) -> Button {
        let act = self.act.clone();
        activate(button, move |window, cx| act(action.clone(), window, cx))
    }

    fn tool(&self, spec: &ToolSpec, size: Pixels) -> Button {
        self.bind(
            tool_button(self.tools, self.name, spec, size),
            match spec.0 {
                Tool::Laser => Action::Panel(Panel::More),
                Tool::Shape(_) => Action::Panel(Panel::Shapes),
                Tool::Draw(Kind::Pen)
                    if matches!(
                        self.tools.tool,
                        Some(Tool::Draw(Kind::Pen) | Tool::Brush(_))
                    ) =>
                {
                    Action::Panel(Panel::Pens)
                }
                Tool::Lasso => self
                    .tools
                    .selection_panel()
                    .map_or(Action::Tool(Tool::Lasso), Action::Panel),
                Tool::Erase if self.tools.panel != Some(Panel::Eraser) => Action::Eraser,
                t => Action::Tool(t),
            },
        )
    }

    fn style_buttons(&self, size: Pixels) -> [Button; 2] {
        let tools = self.tools;
        let style = tools.style();
        let eraser = tools.tool == Some(Tool::Erase);
        let label = if eraser {
            "Partial eraser size"
        } else {
            "Stroke size"
        };
        let width = style.width();
        let colors = tools.colors_open();
        let sizes = tools.panel == Some(Panel::Size)
            || (tools.panel == Some(Panel::Eraser) && tools.partial_eraser);
        [
            self.bind(
                button(format!("{}-ink", self.name), "Ink color", size, colors)
                    .aria_expanded(colors)
                    .child(swatch(style.color.rgb())),
                Action::Palette,
            ),
            self.bind(
                button(
                    format!("{}-size", self.name),
                    format!("{label} · {width} px"),
                    size,
                    sizes,
                )
                .aria_expanded(sizes)
                .child(size_preview(style.weight, width, sizes, eraser)),
                Action::Size,
            ),
        ]
    }

    /// The tools followed by ink color and stroke size.
    pub(in crate::ui) const TOOL_COUNT: usize = TOOLS.len();
    pub(in crate::ui) const BUTTON_COUNT: usize = Self::TOOL_COUNT + 2;

    pub(in crate::ui) fn buttons(&self, size: Pixels) -> impl Iterator<Item = Button> + '_ {
        TOOLS
            .iter()
            .map(move |spec| self.tool(spec, size))
            .chain(self.style_buttons(size))
    }

    /// Notes and Calendar add a toggle to the same set of drawing tools.
    pub(in crate::ui) fn rail(
        &self,
        columns: usize,
        horizontal: bool,
        toggle: Option<Button>,
    ) -> Div {
        let rail = panel()
            .items_center()
            .when(horizontal, |rail| rail.flex_row());
        let tools = self.tools;
        if tools.tool.is_none() && toggle.is_some() {
            return rail.children(toggle);
        }
        let size = self.action + px(8.);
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
                div()
                    .flex()
                    .children(row.iter().map(|spec| self.tool(spec, size)))
            }));
        // When the tools wrap, the two settings share one row or column too.
        let stack = if horizontal {
            columns < TOOLS.len()
        } else {
            columns == 1
        };
        let settings = div()
            .flex()
            .when(stack, |row| row.flex_col())
            .children(self.style_buttons(size));
        rail.child(buttons)
            .child(divider())
            .child(settings)
            .when_some(toggle, |rail, toggle| rail.child(divider()).child(toggle))
    }

    pub(in crate::ui) fn settings(
        &self,
        room: Size<Pixels>,
        app: &CastleApp,
        cx: &Context<CastleApp>,
    ) -> Option<Div> {
        match self.tools.panel? {
            Panel::Colors | Panel::Wheel => Some(self.colors(
                room,
                &app.library_state.preferences().saved_drawing_colors,
                cx,
            )),
            Panel::Size | Panel::Eraser => {
                let eraser = self.tools.panel == Some(Panel::Eraser);
                let style = self.tools.style();
                let side = self.action.min((room.width - px(8.)) / 5.).max(px(26.));
                let mut picker = panel();
                if eraser {
                    let modes = [
                        ("ink-erase-object", "Object", "Erase whole strokes", false),
                        (
                            "ink-erase-partial",
                            "Partial",
                            "Erase only under the tip",
                            true,
                        ),
                    ];
                    picker = picker.child(div().flex().children(modes.map(
                        |(id, name, label, partial)| {
                            let selected = self.tools.partial_eraser == partial;
                            let color = if selected {
                                ACCENT_HOVER
                            } else {
                                TEXT_SECONDARY
                            };
                            self.bind(
                                button(id, label, self.action, selected)
                                    .w(side * 2.5)
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(5.))
                                            .items_center()
                                            .text_size(px(12.))
                                            .text_color(rgb(color))
                                            .when(side >= px(30.), |row| {
                                                row.child(glyph(
                                                    if partial { "ink-partial" } else { "eraser" },
                                                    14.,
                                                    color,
                                                ))
                                            })
                                            .child(name),
                                    ),
                                Action::Partial(partial),
                            )
                        },
                    )));
                    if !self.tools.partial_eraser {
                        return Some(picker);
                    }
                    picker = picker.child(colors::divider());
                }
                Some(
                    picker.child(div().flex().children(SIZES.into_iter().enumerate().map(
                        |(i, label)| {
                            let width = style.widths[i];
                            let selected = style.weight == i;
                            let name = if eraser { "Eraser diameter" } else { label };
                            self.bind(
                                button(label, format!("{name} · {width} px"), side, selected)
                                    .h(self.action + px(8.))
                                    .child(size_preview(i, width, selected, eraser)),
                                Action::Weight(i),
                            )
                        },
                    ))),
                )
            }
            panel => Some(self.menu(panel, room, app, cx)),
        }
    }
}

#[test]
fn draw_button_and_tools_have_artwork() {
    use crate::ui::icons::IconAssets;
    use gpui::{AssetSource, SvgRenderer};
    use std::sync::Arc;

    let renderer = SvgRenderer::new(Arc::new(IconAssets));
    let tools = TOOLS.iter().map(|(.., shape, _)| *shape);
    let menus = [
        "draw",
        "ink-box",
        "ink-box-solid",
        "ink-partial",
        "ink-unlink",
        "ink-pencil",
        "ink-fountain",
        "ink-marker",
        "ink-fill",
        "ink-picker",
        "ink-stamp",
        "ink-star",
        "ink-question",
        "ink-smart",
        "ink-line",
        "ink-laser",
    ];
    let shapes = [
        Shape::Rectangle,
        Shape::Ellipse,
        Shape::Triangle,
        Shape::Diamond,
    ]
    .into_iter()
    .flat_map(|shape| [false, true].map(|filled| Tool::Shape(shape).icon(filled)));
    for shape in menus.into_iter().chain(tools).chain(shapes) {
        let path = format!("shape/{shape}");
        let svg = IconAssets.load(&path).unwrap().unwrap();
        let image = renderer.render_single_frame(&svg, 1.).unwrap();
        let (pixels, _) = image.as_bytes(0).unwrap().as_chunks::<4>();
        assert!(pixels.iter().any(|pixel| pixel[3] != 0), "blank {path}");
    }
}

#[test]
fn the_five_widths_scale_with_zoom_and_keep_arrows_independent_of_the_pen() {
    let mut tools = Tools::default();
    for (weight, (&pen, &highlighter)) in PEN_WIDTHS.iter().zip(&HIGHLIGHTER_WIDTHS).enumerate() {
        tools.apply(Action::Tool(Tool::Draw(Kind::Pen)));
        tools.apply(Action::Weight(weight));
        tools.apply(Action::Tool(Tool::Draw(Kind::Highlighter)));
        tools.apply(Action::Weight(4 - weight));
        tools.apply(Action::Tool(Tool::Draw(Kind::Arrow)));
        tools.apply(Action::Weight(4 - weight));
        for (kind, width) in [(Kind::Pen, pen), (Kind::Arrow, PEN_WIDTHS[4 - weight])] {
            tools.apply(Action::Tool(Tool::Draw(kind)));
            let mark = tools.mark(kind, 0.5, (0., 0.), None);
            assert_eq!(mark.preview("test").width, f64::from(width) * 2.);
        }
        tools.apply(Action::Tool(Tool::Draw(Kind::Highlighter)));
        assert_eq!(tools.style().weight, 4 - weight);
        tools.apply(Action::Weight(weight));
        let mark = tools.mark(Kind::Highlighter, 2., (0., 0.), None);
        assert_eq!(mark.preview("test").width, f64::from(highlighter) / 2.);
    }
}

#[test]
fn eraser_modes_keep_their_own_size_independent_of_ink_and_zoom() {
    let mut tools = Tools::default();
    tools.apply(Action::Tool(Tool::Draw(Kind::Pen)));
    tools.apply(Action::Weight(1));
    tools.apply(Action::Eraser);
    assert!(!tools.eraser(1.).partial);
    assert_eq!(tools.eraser(1.).radius, 8.);
    tools.apply(Action::Partial(true));
    for (i, width) in ERASER_WIDTHS.into_iter().enumerate() {
        tools.apply(Action::Weight(i));
        let eraser = tools.eraser(0.5);
        assert!(eraser.partial);
        assert_eq!(eraser.radius, f64::from(width));
    }
    tools.apply(Action::Partial(false));
    assert_eq!(tools.eraser(1.).radius, 8.);
    tools.apply(Action::Tool(Tool::Draw(Kind::Pen)));
    assert_eq!(tools.style().width(), 2);
    tools.apply(Action::Eraser);
    tools.apply(Action::Size);
    assert!(tools.eraser(1.).partial);
    assert_eq!(tools.eraser(1.).radius, 32.);
}

#[test]
fn pencil_switches_back_to_the_previous_tool_with_its_own_style() {
    let mut tools = Tools::default();
    let pen = Tool::Draw(Kind::Pen);
    let highlighter = Tool::Draw(Kind::Highlighter);
    assert!(tools.switch(true).is_none());
    tools.apply(Action::Tool(pen));
    tools.apply(Action::Tool(highlighter));
    tools.apply(Action::Color(0x123456.into()));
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
    assert_eq!(tools.style().color.rgb(), 0x123456);
    tools.close();
    assert!(tools.switch(false).is_none());
}
