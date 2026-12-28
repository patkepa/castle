mod colors;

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
        Tool::Draw(Kind::Arrow),
        "arrow",
        "Draw arrow (A)",
        "arrow",
        "a",
    ),
    (Tool::Erase, "eraser", "Eraser options (E)", "eraser", "e"),
];

const PEN_WIDTHS: [u8; 5] = [1, 2, 4, 8, 16];
const HIGHLIGHTER_WIDTHS: [u8; 5] = [6, 10, 18, 32, 40];
const ERASER_WIDTHS: [u8; 5] = [4, 8, 16, 32, 64];
const SIZES: [&str; 5] = ["Extra thin", "Thin", "Medium", "Thick", "Extra thick"];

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
    color: Color,
    weight: usize,
    widths: [u8; 5],
}

impl Style {
    fn width(&self) -> u8 {
        self.widths[self.weight]
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Panel {
    Colors,
    Wheel,
    Size,
    Eraser,
}

/// One sweep uses the same mode and radius until the pointer lifts.
#[derive(Clone, Copy)]
pub(in crate::ui) struct Eraser {
    pub(in crate::ui) radius: f64,
    pub(super) partial: bool,
}

/// The chosen tool, and how the pen and the highlighter are set.
#[derive(Clone)]
pub(in crate::ui) struct Tools {
    pub(in crate::ui) tool: Option<Tool>,
    pub(super) panel: Option<Panel>,
    saved_page: usize,
    previous: Tool,
    pen: Style,
    highlighter: Style,
    partial_eraser: bool,
    eraser_size: usize,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            tool: None,
            panel: None,
            saved_page: 0,
            previous: Tool::Draw(Kind::Pen),
            partial_eraser: false,
            eraser_size: 2,
            pen: Style {
                color: TEXT.into(),
                weight: 2,
                widths: PEN_WIDTHS,
            },
            highlighter: Style {
                color: 0xffda58.into(),
                weight: 2,
                widths: HIGHLIGHTER_WIDTHS,
            },
        }
    }
}

/// What was chosen in the toolbar.
#[derive(Clone, Copy)]
pub(in crate::ui) enum Action {
    Tool(Tool),
    Eraser,
    Partial(bool),
    Palette,
    Size,
    Wheel,
    Color(Color),
    SavedPage(usize),
    Weight(usize),
}

impl Tools {
    pub(in crate::ui) fn eraser(&self, zoom: f64) -> Eraser {
        let diameter = if self.partial_eraser {
            ERASER_WIDTHS[self.eraser_size]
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
        self.dismiss_panel();
    }

    pub(in crate::ui) fn dismiss_panel(&mut self) {
        self.panel = None;
        self.saved_page = 0;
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

    pub(in crate::ui) fn apply(&mut self, action: Action) {
        match action {
            Action::Tool(tool) => {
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
                if !matches!(self.tool, Some(Tool::Draw(_))) {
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
            Action::Color(color) => self.style_mut().color = color,
            Action::SavedPage(page) => self.saved_page = page,
            Action::Weight(weight) if self.tool == Some(Tool::Erase) => self.eraser_size = weight,
            Action::Weight(weight) => self.style_mut().weight = weight,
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
    let selected = tools.tool == Some(item);
    let label = if item == Tool::Draw(Kind::Arrow) && tools.tool.is_none() {
        "Draw arrow"
    } else {
        label
    };
    button(format!("{name}-{id}"), label, size, selected)
        .when(item == Tool::Erase, |button| {
            button.aria_expanded(tools.panel == Some(Panel::Eraser))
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
        activate(button, move |window, cx| act(action, window, cx))
    }

    fn tool(&self, spec: &ToolSpec, size: Pixels) -> Button {
        self.bind(
            tool_button(self.tools, self.name, spec, size),
            if spec.0 == Tool::Erase && self.tools.panel != Some(Panel::Eraser) {
                Action::Eraser
            } else {
                Action::Tool(spec.0)
            },
        )
    }

    fn style_buttons(&self, size: Pixels) -> [Button; 2] {
        let tools = self.tools;
        let style = tools.style();
        let eraser = tools.tool == Some(Tool::Erase);
        let (weight, width, label) = if eraser {
            (
                tools.eraser_size,
                ERASER_WIDTHS[tools.eraser_size],
                "Partial eraser size",
            )
        } else {
            (style.weight, style.width(), "Stroke size")
        };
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
                .child(size_preview(weight, width, sizes, eraser)),
                Action::Size,
            ),
        ]
    }

    pub(in crate::ui) fn stones(&self, app: &CastleApp) -> Div {
        let size = app.metrics().course;
        let tools = TOOLS.iter().map(|spec| self.tool(spec, size));
        div()
            .flex()
            .flex_none()
            .gap(px(crate::ui::brick::GAP))
            .children(
                tools
                    .chain(self.style_buttons(size))
                    .map(|button| app.on_stone(button)),
            )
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
        saved: &[u32],
        cx: &Context<CastleApp>,
    ) -> Option<Div> {
        match self.tools.panel? {
            Panel::Colors | Panel::Wheel => Some(self.colors(room, saved, cx)),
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
                                        div().text_size(px(12.)).text_color(rgb(color)).child(name),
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
                let (widths, weight) = if eraser {
                    (ERASER_WIDTHS, self.tools.eraser_size)
                } else {
                    (style.widths, style.weight)
                };
                Some(
                    picker.child(div().flex().children(SIZES.into_iter().enumerate().map(
                        |(i, label)| {
                            let width = widths[i];
                            let selected = weight == i;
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
    for shape in std::iter::once("draw").chain(tools) {
        let path = format!("shape/{shape}");
        let svg = IconAssets.load(&path).unwrap().unwrap();
        let image = renderer.render_single_frame(&svg, 1.).unwrap();
        let (pixels, _) = image.as_bytes(0).unwrap().as_chunks::<4>();
        assert!(pixels.iter().any(|pixel| pixel[3] != 0), "blank {path}");
    }
}

#[test]
fn the_five_widths_scale_with_zoom_and_arrows_use_the_pen_style() {
    let mut tools = Tools::default();
    for (weight, (&pen, &highlighter)) in PEN_WIDTHS.iter().zip(&HIGHLIGHTER_WIDTHS).enumerate() {
        tools.apply(Action::Tool(Tool::Draw(Kind::Pen)));
        tools.apply(Action::Weight(weight));
        tools.apply(Action::Tool(Tool::Draw(Kind::Highlighter)));
        tools.apply(Action::Weight(4 - weight));
        for kind in [Kind::Arrow, Kind::Pen] {
            tools.apply(Action::Tool(Tool::Draw(kind)));
            let mark = tools.mark(kind, 0.5, (0., 0.), None);
            assert_eq!(mark.preview("test").width, f64::from(pen) * 2.);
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
