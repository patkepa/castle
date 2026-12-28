//! The lines between cards: how bright they are, how they are painted, and
//! the marks and labels that sit in them.

use std::ops::Range;

use castle_runtime::{CanvasEdge, Task};
use gpui::{
    ClickEvent, Context, FontWeight, IntoElement, MouseButton, PathBuilder, Pixels, Point,
    SharedString, TextRun, Window, div, prelude::*, px, rgb, rgba,
};

use super::{
    CanvasText, CastleApp, OpenCanvas,
    edge_path::EdgePath,
    edges::canvas_color,
    task_relations::{EdgeRelation, relation_ink},
    view::CanvasTooltip,
    viewport::zoomed_font_size,
};
use crate::{
    theme::*,
    ui::{brick, icons::icon},
};

/// Below this zoom a mark is too small to read or aim at.
const MARK_ZOOM: f64 = 0.3;
/// A line that joins the card at hand.
const NEAR: u32 = 0xa8a8a8;

// Board units.
const WIDTH: f32 = 1.5;
const HEAD: f32 = 8.;
/// How high a mark is, and the size of its words.
const MARK: f32 = 18.;
const LABEL: f32 = 12.;
const GLYPH: f32 = 12.;
/// Space between a mark and its line.
const AIR: f32 = 6.;

/// A line as it is painted.
pub(super) struct Arrow {
    path: EdgePath,
    ink: u32,
    from_arrow: bool,
    to_arrow: bool,
    dash: Option<f32>,
    /// The part of it that its mark takes, as distances from its start.
    gap: Option<Range<f32>>,
}

/// What sits in a line: the sign of its relation, its label, or both.
pub(super) struct Mark {
    relation: Option<EdgeRelation>,
    label: Option<SharedString>,
    center: Point<Pixels>,
    width: f32,
    gap: Range<f32>,
}

/// How bright the line of `edge` is. It leaves the task `from`, if any.
pub(super) fn ink(active: &OpenCanvas, edge: &CanvasEdge, from: Option<&Task>) -> u32 {
    if active.selected_edge.as_deref() == Some(edge.id.as_str()) {
        return ACCENT_HOVER;
    }
    let color = edge
        .properties
        .get("color")
        .and_then(|color| color.as_str());
    if color.is_some() && EdgeRelation::of(edge).is_none() {
        return canvas_color(color, NEAR);
    }
    let at_hand =
        |node: &String| active.selected.contains(node) || active.hovered.as_ref() == Some(node);
    if at_hand(&edge.from_node) || at_hand(&edge.to_node) {
        NEAR
    } else {
        relation_ink(edge, from)
    }
}

impl Mark {
    /// What sits in `path`, the line of `edge`, if anything does.
    pub(super) fn of(
        active: &OpenCanvas,
        edge: &CanvasEdge,
        path: &EdgePath,
        window: &Window,
    ) -> Option<Self> {
        let zoom = active.viewport.zoom;
        let relation = EdgeRelation::of(edge).filter(|_| zoom >= MARK_ZOOM);
        let label = edge
            .properties
            .get("label")
            .and_then(|label| label.as_str());
        let label = label.filter(|label| !label.is_empty());
        if relation.is_none() && label.is_none() {
            return None;
        }
        let label = label.map(|label| SharedString::from(label.replace('\n', " ")));
        let words = label.as_ref().map_or(0., |label| {
            let mut font = gpui::font(UI_FONT);
            font.weight = FontWeight::MEDIUM;
            let run = TextRun {
                len: label.len(),
                font,
                ..Default::default()
            };
            let line = window
                .text_system()
                .shape_line(label.clone(), px(LABEL), &[run], None);
            f32::from(line.width).ceil().min(240.)
        });
        let sign = if relation.is_some() { GLYPH } else { 0. };
        let between = if sign > 0. && words > 0. { 5. } else { 0. };
        let width = (words + sign + between).max(MARK);
        let scale = zoom as f32;
        let along = mark_position(&active.document.data.edges, edge) * path.length();
        let half = if path.sideways_at(along) {
            width / 2. + AIR
        } else {
            MARK / 2. + 2.
        } * scale;
        Some(Self {
            relation,
            label,
            center: path.at_distance(along),
            width: width * scale,
            gap: along - half..along + half,
        })
    }
}

impl Arrow {
    /// The line of `edge` along `path`, with room for its `mark`.
    pub(super) fn new(edge: &CanvasEdge, path: EdgePath, ink: u32, mark: Option<&Mark>) -> Self {
        let end = |key| edge.properties.get(key).and_then(|value| value.as_str());
        Self {
            path,
            ink,
            from_arrow: end("fromEnd") == Some("arrow"),
            to_arrow: end("toEnd") != Some("none"),
            dash: EdgeRelation::of(edge).and_then(EdgeRelation::dash),
            gap: mark.map(|mark| mark.gap.clone()),
        }
    }

    /// The wire being drawn from a card.
    pub(super) fn wire(path: EdgePath) -> Self {
        Self {
            path,
            ink: ACCENT_HOVER,
            from_arrow: false,
            to_arrow: true,
            dash: None,
            gap: None,
        }
    }

    pub(super) fn paint(&self, origin: Point<Pixels>, zoom: f32, window: &mut Window) {
        let ink = rgb(self.ink);
        let length = self.path.length();
        // The gap around each card covers the ends of its lines.
        let joint = brick::GAP * zoom;
        let head = HEAD * zoom;
        let reach = |arrow: bool| joint + if arrow { head } else { 0. };
        let (start, end) = (reach(self.from_arrow), length - reach(self.to_arrow));
        let pieces = match &self.gap {
            Some(gap) => vec![start..gap.start.min(end), gap.end.max(start)..end],
            None => vec![start..end],
        };
        // Any thinner, it would break up on the screen.
        let width = px((WIDTH * zoom).max(1.));
        for piece in pieces
            .into_iter()
            .filter(|piece| piece.end - piece.start > 0.5)
        {
            let mut stroke = PathBuilder::stroke(width);
            if let Some(dash) = self.dash {
                let dash = px((dash * zoom).max(1.));
                stroke = stroke.dash_array(&[dash, dash]);
            }
            self.path.part(piece).trace(&mut stroke, origin, zoom);
            if let Ok(path) = stroke.build() {
                window.paint_path(path, ink);
            }
        }
        for (shown, tip, from) in [
            (self.from_arrow, joint, joint + head),
            (self.to_arrow, length - joint, length - joint - head),
        ] {
            if !shown || length < joint + head {
                continue;
            }
            let tip = self.path.at_distance(tip);
            let back = self.path.at_distance(from);
            let side = (tip - back) * 0.45;
            let side = gpui::point(-side.y, side.x);
            let mut path = PathBuilder::fill();
            path.move_to(origin + back + side);
            path.line_to(origin + tip);
            path.line_to(origin + back - side);
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, ink);
            }
        }
    }
}

/// How far along its line the mark of `edge` sits. Two cards can be joined
/// more than once, so their marks share the line out between them.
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
    // Arrows in opposite directions measure the same line from either end.
    if edge.from_node <= edge.to_node {
        along
    } else {
        1. - along
    }
}

impl CastleApp {
    /// The mark of a line. A click selects the line, and offers what it means
    /// when it joins two tasks.
    pub(super) fn render_arrow_mark(
        &self,
        active: &OpenCanvas,
        edge: &CanvasEdge,
        mark: Mark,
        ink: u32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let zoom = active.viewport.zoom;
        let scale = zoom as f32;
        let id = edge.id.clone();
        let selector = format!("canvas-edge-{id}");
        let selected = active.selected_edge.as_deref() == Some(&id);
        let placing = active.tool.is_some();
        let words = if selected {
            TEXT
        } else if ink == NEAR {
            0xcfcfcf
        } else {
            0x7a7a7a
        };
        let described = mark
            .relation
            .zip(self.edge_titles(active, edge))
            .map(|(relation, (from, to))| SharedString::from(relation.describe(&from, &to)));
        let spoken = described
            .clone()
            .or_else(|| mark.label.clone())
            .unwrap_or_default();
        let height = px(MARK * scale);
        // Easier to hit than the words alone.
        let width = px(mark.width + 2. * AIR * scale);
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector)
            .role(gpui::Role::Button)
            .aria_label(spoken)
            .absolute()
            .left(mark.center.x - width / 2.)
            .top(mark.center.y - height / 2.)
            .w(width)
            .h(height)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(5. * scale))
            .overflow_hidden()
            .whitespace_nowrap()
            .rounded(px(4. * scale))
            .text_size(zoomed_font_size(LABEL.into(), zoom))
            .line_height(height)
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(words))
            .when(selected, |mark| mark.bg(rgb(ACTIVE)))
            .when_some(mark.relation, |row, relation| {
                let glyph = icon(relation.glyph(), 12, ink.max(0x6a6a6a));
                row.child(glyph.size(px(GLYPH * scale)))
            })
            .when_some(mark.label, |row, label| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(CanvasText::new(label, zoom)),
                )
            })
            .when_some(described, |mark, described| {
                mark.tooltip(move |_, cx| cx.new(|_| CanvasTooltip(described.clone())).into())
            })
            .when(placing, |mark| mark.cursor_crosshair())
            .when(!placing, |mark| {
                mark.cursor_pointer()
                    .hover(|mark| mark.bg(rgba(0xffffff1a)))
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
            })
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
