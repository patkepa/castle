//! Visual conventions shared with Electron's relationshipGraphPresentation.
use super::{Edge, Kind, RelationshipEdge, RelationshipNode, parse_color};
use gpui::{
    Bounds, Div, FontWeight, PathBuilder, Pixels, Point, canvas, div, fill, img, point, prelude::*,
    px, rgb, rgba, size,
};
use std::path::PathBuf;

pub(super) const BACKGROUND: u32 = 0x171717;

pub(super) fn grid() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |bounds, (), window, _| {
            let mut y = px(1.);
            while y < bounds.size.height {
                let mut x = px(1.);
                while x < bounds.size.width {
                    window.paint_quad(fill(
                        Bounds::new(bounds.origin + point(x, y), size(px(1.3), px(1.3))),
                        rgba(0x6b72804d),
                    ));
                    x += px(20.);
                }
                y += px(20.);
            }
        },
    )
    .absolute()
    .size_full()
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct EdgeStyle {
    focused: bool,
    pub color: u32,
    pub width: u8,
    pub dashed: bool,
}

pub(super) fn edge_style(
    edge: &RelationshipEdge,
    focused: bool,
    has_focus: bool,
    searched: bool,
) -> EdgeStyle {
    let (base, width) = match edge.kind {
        Edge::PersonRelation => (0xb2bcc96b, 130),
        Edge::NoteLink => (0xb2bcc957, 75),
        Edge::Category => (0xc8d2de52, 110),
        Edge::Company => (0xc8d2de40, 95),
        Edge::Department => (0xc8d2de36, 85),
        Edge::Person => (0xc8d2de2e, 75),
    };
    let color = if focused {
        if edge.kind == Edge::PersonRelation {
            0xb2bcc9d1
        } else if edge.color.is_empty() {
            0x60a5fad6
        } else {
            (parse_color(&edge.color) << 8) | 255
        }
    } else if searched {
        if edge.kind == Edge::PersonRelation {
            0xb2bcc99e
        } else {
            0x3b82f694
        }
    } else if has_focus {
        (base & 0xffffff00) | 16
    } else {
        base
    };
    EdgeStyle {
        focused,
        color,
        width: if focused { 155 } else { width },
        dashed: matches!(edge.kind, Edge::PersonRelation | Edge::NoteLink),
    }
}

pub(super) fn line(
    path: &mut PathBuilder,
    origin: Point<Pixels>,
    (x, y): (f32, f32),
    (end_x, end_y): (f32, f32),
    dashed: bool,
) {
    let start = origin + point(px(x), px(y));
    let delta = point(px(end_x - x), px(end_y - y));
    if dashed {
        let length = (end_x - x).hypot(end_y - y);
        let mut distance = 0.;
        while distance < length {
            path.move_to(start + delta * (distance / length));
            path.line_to(start + delta * ((distance + 4.).min(length) / length));
            distance += 9.;
        }
    } else {
        path.move_to(start);
        path.line_to(start + delta);
    }
}

pub(super) fn label_threshold(kind: Kind) -> f32 {
    match kind {
        Kind::Root => 0.,
        Kind::Person => 0.68,
        _ => 0.4,
    }
}

pub(super) fn marker(
    node: &RelationshipNode,
    radius: f32,
    focused: bool,
    searched: bool,
    faded: bool,
    avatar: Option<&PathBuf>,
) -> Div {
    let color = parse_color(&node.color);
    let mix = match node.kind {
        Kind::Category => 0.14,
        Kind::Company => 0.24,
        Kind::Department => 0.38,
        Kind::Person => 0.62,
        Kind::Root => 0.,
    };
    let channel = |shift: u32| {
        ((((color >> shift) & 255) as f32 * mix + 23. * (1. - mix)).round() as u32) << shift
    };
    let (fill, stroke) = if node.kind == Kind::Root {
        (0, 0x3b82f6)
    } else {
        (channel(16) | channel(8) | channel(0), color)
    };
    let round = node.kind == Kind::Person;
    div()
        .relative()
        .size(px(radius * 2.))
        .flex_none()
        .when(focused || searched, |dot| {
            let gap = px(if focused { 4. } else { 3. });
            dot.child(
                div()
                    .absolute()
                    .left(-gap)
                    .top(-gap)
                    .size(px(radius * 2.) + gap * 2.)
                    .border_1()
                    .border_color(rgb(0x60a5fa))
                    .when(round, |ring| ring.rounded_full()),
            )
        })
        .child(
            div()
                .size_full()
                .overflow_hidden()
                .bg(rgb(fill))
                .border_1()
                .border_color(rgb(stroke))
                .when(round, |dot| dot.rounded_full())
                .when_some(avatar, |dot, path| {
                    dot.child(
                        img(path.clone())
                            .size_full()
                            .object_fit(gpui::ObjectFit::Cover)
                            .when(round, |image| image.rounded_full()),
                    )
                }),
        )
        .opacity(if faded { 0.2 } else { 1. })
}

pub(super) fn label(node: &RelationshipNode, radius: f32, faded: bool, emphasized: bool) -> Div {
    let font: f32 = match node.kind {
        Kind::Root => 14.,
        Kind::Category => 11.5,
        Kind::Company => 10.5,
        Kind::Department => 10.,
        Kind::Person => 10.5,
    };
    let font = if emphasized { font.max(12.) } else { font };
    div()
        .absolute()
        .top(px(radius.max(8.) + radius + 6.))
        .left(px(radius.max(8.) - 120.))
        .w(px(240.))
        .text_center()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_size(px(font))
        .line_height(px(font + 3.))
        .font_weight(if node.kind == Kind::Person {
            FontWeight::MEDIUM
        } else {
            FontWeight::SEMIBOLD
        })
        .text_color(rgb(if node.kind == Kind::Root {
            0xffffff
        } else {
            0xe7eaee
        }))
        .opacity(if faded {
            0.12
        } else if emphasized {
            1.
        } else {
            0.72
        })
        .child(node.label.clone())
}
