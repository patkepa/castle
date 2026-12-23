//! The arrows between cards: the colours they take from the tasks they
//! leave, how they are painted, and the marks and labels that sit on them.

use castle_runtime::CanvasEdge;
use gpui::{
    ClickEvent, Context, IntoElement, MouseButton, PathBuilder, Pixels, Point, SharedString,
    Window, div, prelude::*, px, rgb, rgba,
};

use super::{
    CanvasText, CastleApp, OpenCanvas,
    edge_path::{EdgeCurve, edge_arrow},
    task_relations::{EdgeRelation, plain_ink},
    view::CanvasTooltip,
    viewport::zoomed_font_size,
};
use crate::{theme::*, ui::icons::icon};

/// Below this zoom a mark is too small to read or aim at.
const MARK_ZOOM: f64 = 0.3;

/// An arrow as it is painted.
pub(super) struct Arrow {
    curve: EdgeCurve,
    /// Its colour where it starts and where it ends.
    inks: (u32, u32),
    /// Whether it is selected and still needs its own colour, which says how
    /// the task it leaves is doing. Light around the line marks it instead.
    halo: bool,
    /// Whether it is selected or joins the card under the pointer.
    raised: bool,
    from_arrow: bool,
    to_arrow: bool,
    dash: Option<f32>,
}

impl Arrow {
    /// The arrow for `edge`, with the colours its tasks give it, if any.
    pub(super) fn new(
        active: &OpenCanvas,
        edge: &CanvasEdge,
        curve: EdgeCurve,
        inks: Option<(u32, u32)>,
    ) -> Self {
        let end = |key| edge.properties.get(key).and_then(|value| value.as_str());
        let selected = active.selected_edge.as_deref() == Some(edge.id.as_str());
        let near = active
            .hovered
            .as_ref()
            .is_some_and(|node| *node == edge.from_node || *node == edge.to_node);
        let plain = if selected {
            ACCENT_HOVER
        } else {
            plain_ink(edge)
        };
        Self {
            curve,
            inks: inks.unwrap_or((plain, plain)),
            halo: selected && inks.is_some(),
            raised: selected || near,
            from_arrow: end("fromEnd") == Some("arrow"),
            to_arrow: end("toEnd") != Some("none"),
            dash: EdgeRelation::of(edge).and_then(EdgeRelation::dash),
        }
    }

    /// The wire being drawn from a card.
    pub(super) fn wire(curve: EdgeCurve) -> Self {
        Self {
            curve,
            inks: (ACCENT_HOVER, ACCENT_HOVER),
            halo: false,
            raised: true,
            from_arrow: false,
            to_arrow: true,
            dash: None,
        }
    }

    pub(super) fn paint(&self, origin: Point<Pixels>, zoom: f32, window: &mut Window) {
        let start = origin + self.curve.from;
        let end = origin + self.curve.to;
        let control_from = origin + self.curve.control_from;
        let control_to = origin + self.curve.control_to;
        let whole = |width: f32| {
            let mut path = PathBuilder::stroke(px(width * zoom));
            path.move_to(start);
            path.cubic_bezier_to(end, control_from, control_to);
            path
        };
        let mut paint = |path: PathBuilder, ink: gpui::Rgba| {
            if let Ok(path) = path.build() {
                window.paint_path(path, ink);
            }
        };
        if self.halo {
            paint(whole(10.), rgba(self.inks.0 << 8 | 0x40));
        }
        let width = if self.raised { 2.8 } else { 2. };
        match self.dash {
            None => paint(whole(width), rgb(self.inks.0)),
            Some(dash) => {
                // Each end of a relation without a direction shows its own
                // task's status.
                let halves = if self.inks.0 == self.inks.1 {
                    vec![(0., 1., self.inks.0)]
                } else {
                    vec![(0., 0.5, self.inks.0), (0.5, 1., self.inks.1)]
                };
                for (from, to, ink) in halves {
                    let mut path = PathBuilder::stroke(px(width * zoom));
                    dashed_curve(&mut path, self.curve, origin, dash * zoom, (from, to));
                    paint(path, rgb(ink));
                }
            }
        }
        for (shown, control, tip, ink) in [
            (self.from_arrow, control_from, start, self.inks.0),
            (self.to_arrow, control_to, end, self.inks.1),
        ] {
            if shown {
                let mut head = PathBuilder::fill();
                edge_arrow(&mut head, control, tip, zoom);
                paint(head, rgb(ink));
            }
        }
    }
}

/// How far along its curve the mark of `edge` sits. Two cards can be joined
/// more than once, so their marks share the curve out between them.
pub(super) fn mark_position(edges: &[CanvasEdge], edge: &CanvasEdge) -> f32 {
    let beside = edges.iter().filter(|other| {
        (other.from_node == edge.from_node && other.to_node == edge.to_node)
            || (other.from_node == edge.to_node && other.to_node == edge.from_node)
    });
    let (mut count, mut index) = (0, 0);
    for other in beside {
        if other.id == edge.id {
            index = count;
        }
        count += 1;
    }
    let along = (index + 1) as f32 / (count.max(1) + 1) as f32;
    // Arrows in opposite directions measure the same curve from either end.
    if edge.from_node <= edge.to_node {
        along
    } else {
        1. - along
    }
}

/// Traces the part of `curve` within `range` as dashes `dash` long with gaps
/// as long, for relation arrows that are not blockers.
fn dashed_curve(
    path: &mut PathBuilder,
    curve: EdgeCurve,
    origin: Point<Pixels>,
    dash: f32,
    (from, to): (f32, f32),
) {
    const STEPS: usize = 96;
    let dash = dash.max(1.);
    let mut previous = curve.at(from);
    let mut travelled = 0.;
    let mut drawing = true;
    path.move_to(origin + previous);
    for step in 1..=STEPS {
        let next = curve.at(from + (to - from) * step as f32 / STEPS as f32);
        let delta = next - previous;
        travelled += f32::from(delta.x).hypot(f32::from(delta.y));
        if drawing {
            path.line_to(origin + next);
        }
        if travelled >= dash {
            travelled = 0.;
            drawing = !drawing;
            if drawing {
                path.move_to(origin + next);
            }
        }
        previous = next;
    }
}

impl CastleApp {
    /// What sits on an arrow: the mark of its relation and its label. A click
    /// selects the arrow, and offers what it means when it joins two tasks.
    pub(super) fn render_arrow_mark(
        &self,
        active: &OpenCanvas,
        edge: &CanvasEdge,
        curve: EdgeCurve,
        ink: Option<u32>,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        const HEIGHT: f32 = 20.;
        let zoom = active.viewport.zoom;
        let relation = EdgeRelation::of(edge).filter(|_| zoom >= MARK_ZOOM);
        let label = edge
            .properties
            .get("label")
            .and_then(|value| value.as_str())
            .filter(|label| !label.is_empty());
        if relation.is_none() && label.is_none() {
            return None;
        }
        let id = edge.id.clone();
        let selector = format!("canvas-edge-{id}");
        let selected = active.selected_edge.as_deref() == Some(&id);
        let placing = active.tool.is_some();
        let ink = ink.unwrap_or(MUTED);
        let scale = zoom as f32;
        let text = label.map_or(0., |label| label.chars().count() as f32 * 6. + 16.);
        let glyph = if relation.is_some() { HEIGHT } else { 0. };
        let width = (text + glyph).clamp(HEIGHT, 250.) * scale;
        let center = curve.at(mark_position(&active.document.data.edges, edge));
        let described = relation
            .zip(self.edge_titles(active, edge))
            .map(|(relation, (from, to))| SharedString::from(relation.describe(&from, &to)));
        let spoken = described
            .clone()
            .or_else(|| label.map(|label| label.to_owned().into()))
            .unwrap_or_default();
        Some(
            div()
                .id(SharedString::from(selector.clone()))
                .debug_selector(move || selector)
                .role(gpui::Role::Button)
                .aria_label(spoken)
                .absolute()
                .left(center.x - px(width / 2.))
                .top(center.y - px(HEIGHT * scale / 2.))
                .w(px(width))
                .h(px(HEIGHT * scale))
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .text_size(zoomed_font_size(10., zoom))
                .line_height(px(14. * scale))
                .text_color(rgb(if selected { TEXT } else { TEXT_SECONDARY }))
                .bg(rgb(0x101010))
                .border(px(1.2 * scale))
                .rounded(px(HEIGHT * scale / 2.))
                .border_color(match (relation, selected) {
                    (Some(_), _) => rgb(ink),
                    (None, true) => rgb(ACCENT),
                    (None, false) => rgb(LINE),
                })
                .when(selected, |mark| mark.bg(rgb(0x232323)))
                .when_some(relation, |mark, relation| {
                    mark.child(icon(relation.glyph(), 12, ink).size(px(11. * scale)))
                })
                .when_some(label, |mark, label| {
                    mark.child(
                        div()
                            .min_w_0()
                            .truncate()
                            .when(relation.is_some(), |text| text.ml(px(5. * scale)))
                            .child(CanvasText::new(label.to_owned(), zoom)),
                    )
                })
                .when_some(described, |mark, described| {
                    mark.tooltip(move |_, cx| cx.new(|_| CanvasTooltip(described.clone())).into())
                })
                .when(placing, |mark| mark.cursor_crosshair())
                .when(!placing, |mark| {
                    mark.cursor_pointer()
                        .hover(|mark| mark.bg(rgb(0x2b2b2b)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            cx.stop_propagation();
                            this.press_canvas_edge(
                                &id,
                                event.position(),
                                event.click_count(),
                                window,
                                cx,
                            );
                        }))
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(id: &str, from: &str, to: &str) -> CanvasEdge {
        CanvasEdge {
            id: id.into(),
            from_node: from.into(),
            to_node: to.into(),
            properties: Default::default(),
        }
    }

    #[test]
    fn marks_of_arrows_between_the_same_cards_stay_apart() {
        let edges = [
            edge("one", "a", "b"),
            edge("two", "b", "a"),
            edge("other", "a", "c"),
        ];
        assert_eq!(mark_position(&edges, &edges[2]), 0.5);
        // `two` runs from b to a, so measure both from a.
        let one = mark_position(&edges, &edges[0]);
        let two = 1. - mark_position(&edges, &edges[1]);
        assert!((one - two).abs() > 0.3, "{one} and {two}");
    }
}
