//! Placement and drawing tools share four edge positions. Horizontal bars
//! take their space first, then side bars wrap clear of them and of zoom.
use super::{CastleApp, OpenCanvas, PlacementTool, elements::tools};
use crate::{
    theme::*,
    ui::{
        icons::glyph,
        ink::{self, Dock},
    },
};
use castle_runtime::{DrawingEdge as Edge, UpdateViewPreference};
use gpui::{
    Bounds, Context, Div, Edges, Pixels, Size, Window, div, point, prelude::*, px, rgb, size,
};
use gpui_kit::component::{
    Selectable,
    button::{Button, ButtonVariants},
};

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
// Leave space for the desktop zoom strip, including Zoom to selection.
const ZOOM_WIDTH: Pixels = px(204.);

pub(super) struct Layout {
    placement: Rail,
    drawing: Rail,
    pub(super) insets: Edges<Pixels>,
    pub(super) zoom_bottom: Option<Pixels>,
}

struct Rail {
    edge: Edge,
    bounds: Bounds<Pixels>,
    columns: usize,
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
        [placement, drawing]: [Edge; 2],
    ) -> Self {
        let count = quick_tools().count() + 1;
        let compact = zoom
            && placement == Edge::Bottom
            && room.width < px(count as f32 * 48. + 12.) + ZOOM_WIDTH * 2.;
        // On compact desktops zoom sits one row above the bottom toolbar.
        let raised = zoom
            && (room.width < px(440.)
                || (placement == Edge::Bottom
                    && room.width < px(count as f32 * 36. + 14.) + ZOOM_WIDTH));
        let mut zoom_bottom = zoom.then_some(if raised { px(62.) } else { px(15.) });
        let mut insets = Edges::default();
        if zoom {
            insets.bottom = if raised { px(112.) } else { px(64.) };
        }
        let mut rail = |edge: Edge, ink: bool| {
            let across = horizontal(edge);
            let (total, before, after) = if across {
                let zoom_width = if zoom && !raised && edge == Edge::Bottom {
                    ZOOM_WIDTH
                } else {
                    px(0.)
                };
                (room.width, px(6.), zoom_width + px(6.))
            } else {
                (room.height, insets.top + px(6.), insets.bottom + px(4.))
            };
            let space = (total - before - after).max(px(0.));
            let (side, columns, length, thickness) = if ink {
                // Four tools, a divider, then the color and size buttons.
                let side = action + px(8.);
                let lines = if total == px(0.) || space >= side * 6. + px(15.) {
                    1
                } else if space >= side * 3. + px(15.) {
                    2
                } else {
                    4
                };
                let columns = if across { 4 / lines } else { lines };
                let length = side * (4 / lines + 2_usize.div_ceil(lines)) as f32 + px(15.);
                (side, columns, length, side * lines as f32 + px(8.))
            } else {
                let available = (space - px(2.)).max(px(0.));
                let capacity = ((available / px(36.)).floor() as usize).max(1);
                let lines = if total == px(0.) {
                    1
                } else {
                    count.div_ceil(capacity)
                };
                let along = count.div_ceil(lines);
                let columns = if across { along } else { lines };
                let max = if compact { px(36.) } else { px(48.) };
                let side = (available / along as f32).floor().clamp(px(32.), max);
                (
                    side,
                    columns,
                    side * along as f32 + px(2.),
                    side * lines as f32 + px(2.),
                )
            };
            let start = if compact && !ink {
                before
            } else {
                ((total - length) / 2.)
                    .min(total - after - length)
                    .max(before)
            };
            let inset = match edge {
                Edge::Left => &mut insets.left,
                Edge::Right => &mut insets.right,
                Edge::Top => &mut insets.top,
                Edge::Bottom => &mut insets.bottom,
            };
            *inset = (*inset).max(thickness + MARGIN + px(if across { 0. } else { 2. }));
            if raised && edge == Edge::Bottom {
                let offset = px(62.).max(thickness + px(22.));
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
                columns,
                side,
            }
        };
        let (placement, drawing) = if horizontal(drawing) {
            let ink = rail(drawing, true);
            (rail(placement, false), ink)
        } else {
            (rail(placement, false), rail(drawing, true))
        };
        Self {
            placement,
            drawing,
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
    pub(super) fn canvas_toolbars(
        &self,
        active: &OpenCanvas,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Layout, Vec<Div>, Div) {
        let dock = window.use_keyed_state("canvas-toolbars", cx, Dock::new);
        let saved = self.library_state.canvas_tool_edges();
        let edges = saved.map(|edge| dock.read(cx).edge(edge));
        let room = active.scroll.bounds().size;
        let fit = active.fit();
        // Keep the default tools above a wide board. A custom placement or
        // a touch hold uses the board edges, including during drag previews.
        let above = edges == [Edge::Bottom, Edge::Right] && !self.policy().hold_to_move_tools;
        let cards = above && fit.cards;
        let pens = above && fit.pens;
        let mut layout = Layout::new(
            room,
            self.metrics().canvas_action,
            !fit.cards && self.policy().show_canvas_zoom_controls,
            edges,
        );
        let mut header = Vec::new();
        let mut layer = div().absolute().inset_0();
        let placement = if cards {
            layout.insets.bottom = px(0.);
            let stones = self.card_tools(active, fit.map, px(42.), cx);
            div()
                .debug_selector(|| "canvas-tools".into())
                .flex()
                .flex_none()
                .gap(px(crate::ui::brick::GAP))
                .children(
                    stones
                        .into_iter()
                        .map(|(button, on)| self.on_choice(button, on)),
                )
        } else {
            self.placement_tools(active, &layout.placement, cx)
        };
        let placement = Dock::rail(
            &dock,
            placement,
            saved[0],
            (!pens).then_some((layout.drawing.edge, layout.drawing.bounds)),
            self,
            cx,
        );
        if cards {
            header.push(placement);
        } else {
            layer = layer.child(layout.placement.container().child(placement));
        }

        let app = cx.weak_entity();
        let ink = ink::Toolbar::new(
            &active.drawing,
            "canvas",
            self.metrics().canvas_action,
            move |action, window, cx| {
                let _ = app.update(cx, |this, cx| this.use_drawing_tools(action, window, cx));
            },
        );
        let drawing = &layout.drawing;
        let rail = if pens {
            layout.insets.right = px(0.);
            ink.stones(self)
        } else {
            ink.rail(drawing.columns, horizontal(drawing.edge), None)
        };
        let rail = Dock::rail(
            &dock,
            rail.debug_selector(|| "canvas-drawing-tools".into()),
            saved[1],
            (!cards).then_some((layout.placement.edge, layout.placement.bounds)),
            self,
            cx,
        );
        let saved_colors = &self.library_state.preferences().saved_drawing_colors;
        if pens {
            let palette = ink.settings(room, saved_colors, cx);
            header.push(rail.relative().children(palette.map(|settings| {
                super::course::below("canvas-ink-in", gpui::Anchor::TopRight, settings)
            })));
        } else {
            layer = layer.child(drawing.container().child(rail).children(ink.settings(
                drawing.settings_room(room, &layout.insets),
                saved_colors,
                cx,
            )));
        }
        let layer = layer.child(Dock::region(dock, cx, move |app, drag, cx| {
            let edges = saved.map(|edge| drag.destination(edge));
            if app.update_preference(UpdateViewPreference::CanvasToolEdges(edges), cx) {
                app.library_state.move_canvas_tools(edges);
                cx.notify();
            }
        }));
        (layout, header, layer)
    }

    fn placement_tools(&self, active: &OpenCanvas, layout: &Rail, cx: &Context<Self>) -> Div {
        let side = layout.side;
        let across = horizontal(layout.edge);
        let button = |id, label| {
            Button::new(id)
                .ghost()
                .size(side)
                .flex_none()
                .rounded_none()
                .p_0()
                .accessibility_label(label)
                .tooltip(label)
        };
        let rail = div()
            .debug_selector(|| "canvas-tools".into())
            .flex()
            .flex_wrap()
            .flex_none()
            .w(layout.bounds.size.width)
            .h(layout.bounds.size.height)
            .bg(rgb(0x101010))
            .border_1()
            .border_color(rgb(LINE))
            .occlude()
            .children(quick_tools().map(|(name, label, tool)| {
                let selected = active.tool == tool && active.drawing.tool.is_none();
                let control = button(name, label)
                    .debug_selector(move || format!("canvas-tool-{name}"))
                    .selected(selected)
                    .toggled(selected)
                    .when(across, |b| b.border_r_1())
                    .when(!across, |b| b.border_b_1())
                    .when(selected, |b| {
                        b.bg(rgb(0x18232f))
                            .when(across, |b| b.border_t_2())
                            .when(!across, |b| b.border_l_2())
                    })
                    .border_color(rgb(if selected { ACCENT } else { LINE }))
                    .child(glyph(
                        if name == "select" { "pointer" } else { name },
                        15.,
                        if selected { TEXT } else { QUIET },
                    ));
                let app = cx.weak_entity();
                ink::activate(control, move |window, cx| {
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
                })
            }));
        let add = button("canvas-add-element", "Add element")
            .debug_selector(|| "canvas-add-element".into())
            .when(active.drawing.tool.is_none(), |b| {
                b.tooltip("Add element (A)")
            })
            .child(glyph("plus", 15., TEXT_SECONDARY));
        let app = cx.weak_entity();
        rail.child(ink::activate(add, move |window, cx| {
            let _ = app.update(cx, |this, cx| this.open_element_picker(None, window, cx));
        }))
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
                    let action = px(if zoom { 32. } else { 36. });
                    let layout = Layout::new(room, action, zoom, [placement, drawing]);
                    let tools = layout.placement.bounds;
                    let ink = layout.drawing.bounds;
                    assert!(!tools.intersects(&ink), "{room:?} {tools:?} {ink:?}");
                    for bar in [tools, ink] {
                        assert!(bar.left() >= px(0.) && bar.top() >= px(0.));
                        assert!(bar.bottom() <= room.height && bar.right() <= room.width);
                        if let Some(bottom) = layout.zoom_bottom {
                            let strip = Bounds::new(
                                point(room.width - ZOOM_WIDTH, room.height - bottom - px(36.)),
                                size(ZOOM_WIDTH, px(36.)),
                            );
                            assert!(!bar.intersects(&strip), "{room:?} {bar:?} {strip:?}");
                        }
                    }
                }
            }
        }
    }
}
