//! Placement and drawing tools share four edge positions. Horizontal bars
//! take their space first, then side bars wrap clear of them and of zoom.
use super::{CastleApp, OpenCanvas, PlacementTool, elements::tools};
use crate::{
    theme::*,
    ui::{
        controls::toolbar_button,
        icons::glyph,
        ink::{self, Dock},
        panel::afloat,
    },
};
use castle_runtime::{DrawingEdge as Edge, UpdateViewPreference};
use gpui::{
    Bounds, Context, Div, Edges, Pixels, Size, Window, div, point, prelude::*, px, rgb, size,
};
use gpui_kit::component::{Selectable, button::Button};

fn quick_tools() -> impl Iterator<Item = (&'static str, &'static str, Option<PlacementTool>)> {
    std::iter::once(("select", "Select (V)", None)).chain(tools().filter_map(|s| {
        let label = match s.tool {
            PlacementTool::Map => "Pinned location",
            _ => s.shortcut?.1,
        };
        Some((s.icon, label, Some(s.tool)))
    }))
}

const MARGIN: Pixels = px(14.);
const PADDING: Pixels = px(4.);
// The compact zoom strip has the percentage, Fit button and right margin.
const ZOOM_WIDTH: Pixels = px(128.);

mod placement;
pub(super) use placement::Placement;

/// The order matches the project's edge and visibility preferences.
#[derive(Clone, Copy)]
pub(super) enum Palette {
    Elements,
    Drawing,
}

impl Palette {
    fn grip(
        self,
        side: Pixels,
        dock: &gpui::Entity<Dock>,
        edge: Edge,
        other: Option<(Edge, Bounds<Pixels>)>,
        app: &CastleApp,
        cx: &Context<CastleApp>,
    ) -> Button {
        let (id, name) = match self {
            Self::Elements => ("canvas-move-elements", "Move element tools"),
            Self::Drawing => ("canvas-move-drawing", "Move drawing tools"),
        };
        let gesture = if app.policy().hold_to_move_tools {
            "Hold and drag or tap for the next edge"
        } else {
            "Drag or click for the next edge"
        };
        let moving = dock.read(cx).dragging(edge);
        let grip = toolbar_button(id)
            .debug_selector(move || id.into())
            .size(side)
            .p_0()
            .accessibility_label(name)
            .tooltip(format!("{name} · {gesture}"))
            .child(if moving {
                glyph("move", 16., TEXT)
            } else {
                glyph("grip", 16., MUTED)
            })
            .child(Dock::grip(dock, edge, other));
        let app = cx.weak_entity();
        // Keyboard activation and short taps have no mouse drag to finish.
        ink::activate(grip, move |_, cx| {
            let _ = app.update(cx, |this, cx| {
                let mut edges = this.library_state.canvas_tool_edges();
                let i = self as usize;
                let next = ink::next_edge(edges[i]);
                if next == edges[1 - i] {
                    edges.swap(0, 1);
                } else {
                    edges[i] = next;
                }
                this.save_canvas_tool_edges(edges, cx);
            });
        })
    }

    fn close(self, side: Pixels, cx: &Context<CastleApp>) -> Button {
        let (id, name) = match self {
            Self::Elements => ("canvas-hide-elements", "Hide element tools"),
            Self::Drawing => ("canvas-hide-drawing", "Hide drawing tools"),
        };
        let close = toolbar_button(id)
            .debug_selector(move || id.into())
            .size(side)
            .p_0()
            .accessibility_label(name)
            .tooltip(name)
            .child(glyph("cross", 14., QUIET));
        let app = cx.weak_entity();
        ink::activate(close, move |window, cx| {
            let _ = app.update(cx, |this, cx| this.toggle_canvas_palette(self, window, cx));
        })
    }
}

pub(super) struct Layout {
    rails: [Option<Rail>; 2],
    pub(super) insets: Edges<Pixels>,
    pub(super) zoom_bottom: Option<Pixels>,
}

struct Rail {
    edge: Edge,
    bounds: Bounds<Pixels>,
    side: Pixels,
}

fn horizontal(edge: Edge) -> bool {
    matches!(edge, Edge::Top | Edge::Bottom)
}

impl Layout {
    pub(super) fn new(
        room: Size<Pixels>,
        action: Pixels,
        zoom: bool,
        [placement, drawing]: [Option<Edge>; 2],
    ) -> Self {
        // Each palette has a grip and a close button. The element picker
        // follows the quick tools.
        let elements = quick_tools().count() + 3;
        let pens = ink::Toolbar::BUTTON_COUNT + 2;
        let mut zoom_bottom = zoom.then_some(px(15.));
        let mut insets = Edges::default();
        if zoom {
            insets.bottom = px(64.);
        }
        let mut rail = |edge: Edge, count: usize| {
            let across = horizontal(edge);
            let bottom = zoom && edge == Edge::Bottom;
            let raised = bottom && room.width < action * count as f32 + px(20.) + ZOOM_WIDTH;
            let (total, before, after) = if across {
                let zoom_width = if bottom && !raised {
                    ZOOM_WIDTH
                } else {
                    px(0.)
                };
                (room.width, px(6.), zoom_width + px(6.))
            } else {
                (room.height, insets.top + px(6.), insets.bottom + px(4.))
            };
            let space = (total - before - after - PADDING * 2.).max(px(0.));
            let capacity = ((space / action).floor() as usize).max(1);
            let lines = if total == px(0.) {
                1
            } else {
                count.div_ceil(capacity)
            };
            let along = count.div_ceil(lines);
            let side = (space / along as f32)
                .floor()
                .clamp(action, action.max(px(40.)));
            let length = side * along as f32 + PADDING * 2.;
            let thickness = side * lines as f32 + PADDING * 2.;
            let start = ((total - length) / 2.)
                .min(total - after - length)
                .max(before);
            let inset = match edge {
                Edge::Left => &mut insets.left,
                Edge::Right => &mut insets.right,
                Edge::Top => &mut insets.top,
                Edge::Bottom => &mut insets.bottom,
            };
            *inset = (*inset).max(thickness + MARGIN + px(2.));
            if raised {
                let offset = thickness + MARGIN + px(8.);
                zoom_bottom = Some(offset);
                *inset = offset + px(50.);
            }
            let origin = match edge {
                Edge::Left => point(MARGIN, start),
                Edge::Right => point(room.width - MARGIN - thickness, start),
                Edge::Top => point(start, MARGIN),
                Edge::Bottom => point(start, room.height - MARGIN - thickness),
            };
            let dimensions = if across {
                size(length, thickness)
            } else {
                size(thickness, length)
            };
            Rail {
                edge,
                bounds: Bounds::new(origin, dimensions),
                side,
            }
        };
        let rails = if drawing.is_some_and(horizontal) {
            let ink = drawing.map(|edge| rail(edge, pens));
            [placement.map(|edge| rail(edge, elements)), ink]
        } else {
            [
                placement.map(|edge| rail(edge, elements)),
                drawing.map(|edge| rail(edge, pens)),
            ]
        };
        Self {
            rails,
            insets,
            zoom_bottom,
        }
    }
}

impl Rail {
    /// Keep the toolbar fixed when the palette opens towards the board.
    fn container(&self) -> Div {
        let bar = div().absolute().flex().gap(px(8.)).items_center();
        let bounds = self.bounds;
        match self.edge {
            Edge::Left => bar.left(MARGIN).top(bounds.top()).h(bounds.size.height),
            Edge::Right => bar
                .right(MARGIN)
                .top(bounds.top())
                .h(bounds.size.height)
                .flex_row_reverse(),
            Edge::Top => bar
                .top(MARGIN)
                .left(bounds.left())
                .w(bounds.size.width)
                .flex_col(),
            Edge::Bottom => bar
                .bottom(MARGIN)
                .left(bounds.left())
                .w(bounds.size.width)
                .flex_col_reverse(),
        }
    }

    fn settings_room(&self, room: Size<Pixels>, insets: &Edges<Pixels>) -> Size<Pixels> {
        if horizontal(self.edge) {
            size(
                room.width - px(28.),
                room.height - insets.top - insets.bottom - px(12.),
            )
        } else {
            let center = self.bounds.center().y;
            let above = center - insets.top - px(6.);
            let below = room.height - insets.bottom - center - px(4.);
            size(
                room.width - insets.left - insets.right - px(20.),
                above.min(below) * 2.,
            )
        }
    }
}

impl CastleApp {
    pub(super) fn toggle_canvas_palette(
        &mut self,
        palette: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut visible = self.library_state.canvas_tools_visible();
        let index = palette as usize;
        visible[index] = !visible[index];
        if !self.update_preference(UpdateViewPreference::CanvasToolsVisible(visible), cx) {
            return;
        }
        self.library_state.set_canvas_tools_visible(visible);
        if let Some(active) = &mut self.canvas.active {
            if !visible[index] {
                match palette {
                    Palette::Elements => active.tool = None,
                    Palette::Drawing => active.drawing.close(),
                }
            }
            active.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn save_canvas_tool_edges(&mut self, edges: [Edge; 2], cx: &mut Context<Self>) {
        if self.update_preference(UpdateViewPreference::CanvasToolEdges(edges), cx) {
            self.library_state.move_canvas_tools(edges);
            cx.notify();
        }
    }

    pub(super) fn canvas_toolbars(
        &self,
        active: &OpenCanvas,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Layout, Div) {
        let dock = window.use_keyed_state("canvas-toolbars", cx, Dock::new);
        let saved = self.library_state.canvas_tool_edges();
        let visible = self.library_state.canvas_tools_visible();
        let edges = std::array::from_fn(|i| visible[i].then(|| dock.read(cx).edge(saved[i])));
        let room = active.scroll.bounds().size;
        let layout = Layout::new(
            room,
            self.metrics().canvas_action,
            active.compact_toolbar() && self.policy().show_canvas_zoom_controls,
            edges,
        );
        let mut layer = div().absolute().inset_0().when(visible[0], |layer| {
            layer.child(Placement::touch_target(dock.clone(), saved[0], cx))
        });
        let app = cx.weak_entity();
        let ink = ink::Toolbar::new(
            &active.drawing,
            "canvas",
            self.metrics().canvas_action,
            move |action, window, cx| {
                let _ = app.update(cx, |this, cx| this.use_drawing_tools(action, window, cx));
            },
        );
        for palette in [Palette::Elements, Palette::Drawing] {
            let i = palette as usize;
            let Some(rail) = &layout.rails[i] else {
                continue;
            };
            let other = layout.rails[1 - i].as_ref().map(|r| (r.edge, r.bounds));
            let side = rail.side;
            let grip = palette.grip(side, &dock, saved[i], other, self, cx);
            let close = palette.close(side, cx);
            let (id, name) = match palette {
                Palette::Elements => ("canvas-tools", "Element tools"),
                Palette::Drawing => ("canvas-drawing-tools", "Drawing tools"),
            };
            let bar = afloat(div())
                .debug_selector(move || id.into())
                .occlude()
                .flex()
                .flex_none()
                .flex_wrap()
                .w(rail.bounds.size.width)
                .h(rail.bounds.size.height)
                .p(PADDING)
                .child(grip);
            let (bar, settings) = match palette {
                Palette::Elements => (bar.children(self.placement_tools(active, side, cx)), None),
                Palette::Drawing => (
                    bar.children(ink.buttons(side)),
                    ink.settings(rail.settings_room(room, &layout.insets), self, cx),
                ),
            };
            let bar = Dock::rail(&dock, bar.child(close), saved[i], other, self, cx)
                .id(id)
                .role(gpui::Role::Toolbar)
                .aria_label(name);
            layer = layer.child(rail.container().child(bar).children(settings));
        }
        let layer = layer.child(Dock::region(dock, cx, move |app, drag, cx| {
            app.save_canvas_tool_edges(saved.map(|edge| drag.destination(edge)), cx);
        }));
        (layout, layer)
    }

    fn placement_tools(
        &self,
        active: &OpenCanvas,
        side: Pixels,
        cx: &Context<Self>,
    ) -> impl Iterator<Item = Button> {
        let button = move |id, label| {
            toolbar_button(id)
                .size(side)
                .p_0()
                .accessibility_label(label)
                .tooltip(label)
        };
        let tools = quick_tools().map(move |(name, label, tool)| {
            let selected = active.tool == tool && active.drawing.tool.is_none();
            let control = button(name, label)
                .debug_selector(move || format!("canvas-tool-{name}"))
                .selected(selected)
                .toggled(selected)
                .when(selected, |b| b.bg(rgb(BUTTON)))
                .child(glyph(
                    if name == "select" { "pointer" } else { name },
                    15.,
                    if selected { TEXT } else { QUIET },
                ));
            let app = cx.weak_entity();
            let activate = move |window: &mut Window, cx: &mut gpui::App| {
                let _ = app.update(cx, |this, cx| {
                    if let Some(tool) = tool {
                        this.select_element_tool(tool, cx);
                    } else {
                        this.choose_canvas_tool(None, cx);
                    }
                    if let Some(active) = &this.canvas.active {
                        active.focus.focus(window, cx);
                    }
                });
            };
            if let Some(tool) = tool {
                control
                    .child(Placement::source(tool, cx))
                    .on_click(move |_, window, cx| activate(window, cx))
            } else {
                ink::activate(control, activate)
            }
        });
        let add = button("canvas-add-element", "Add element")
            .debug_selector(|| "canvas-add-element".into())
            .when(active.drawing.tool.is_none(), |b| {
                b.tooltip("Add element (A)")
            })
            .child(glyph("plus", 15., TEXT_SECONDARY));
        let app = cx.weak_entity();
        tools.chain(std::iter::once(ink::activate(add, move |window, cx| {
            let _ = app.update(cx, |this, cx| this.open_element_picker(None, window, cx));
        })))
    }
}

#[test]
fn every_pair_of_edges_fits_in_a_split_view_and_landscape() {
    use Edge::*;
    let edges = [Top, Right, Bottom, Left];
    for (width, height) in [(380., 660.), (620., 300.), (840., 620.), (1180., 810.)] {
        let room = size(px(width), px(height));
        for placement in edges {
            for drawing in edges {
                if placement == drawing {
                    continue;
                }
                for zoom in [false, true] {
                    let action = px(if zoom { 32. } else { 44. });
                    let layout = Layout::new(room, action, zoom, [Some(placement), Some(drawing)]);
                    let tools = layout.rails[0].as_ref().unwrap().bounds;
                    let ink = layout.rails[1].as_ref().unwrap().bounds;
                    assert!(!tools.intersects(&ink), "{room:?} {tools:?} {ink:?}");
                    for bar in [tools, ink] {
                        assert!(bar.left() >= px(0.) && bar.top() >= px(0.));
                        assert!(bar.bottom() <= room.height && bar.right() <= room.width);
                        if let Some(bottom) = layout.zoom_bottom {
                            let strip = Bounds::new(
                                point(room.width - ZOOM_WIDTH, room.height - bottom - px(42.)),
                                size(ZOOM_WIDTH, px(42.)),
                            );
                            assert!(!bar.intersects(&strip), "{room:?} {bar:?} {strip:?}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn hidden_palettes_leave_room_for_the_board_and_lower_the_zoom_strip() {
    let room = size(px(400.), px(520.));
    let drawing = Layout::new(room, px(32.), true, [None, Some(Edge::Right)]);
    assert!(drawing.rails[0].is_none());
    assert_eq!(drawing.zoom_bottom, Some(px(15.)));
    assert_eq!(drawing.insets.bottom, px(64.));
    let elements = Layout::new(room, px(32.), false, [Some(Edge::Top), None]);
    assert!(elements.rails[1].is_none());
    assert_eq!(elements.insets.right, px(0.));
    assert!(elements.insets.top > px(0.));
    let empty = Layout::new(room, px(32.), false, [None, None]);
    assert_eq!(empty.insets, Edges::default());
}
