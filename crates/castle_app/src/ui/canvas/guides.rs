//! Alignment hints use the snapped drag preview and never change the drop point.
use super::{OpenCanvas, geometry::Rect};
use crate::theme::*;
use castle_runtime::CanvasNodeKind;
use gpui::{Div, div, prelude::*, px, rgb};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Segment {
    start: i64,
    end: i64,
    at: i64,
    gap: bool,
}

impl Rect {
    fn transpose(self) -> Self {
        Self {
            x: self.y,
            y: self.x,
            width: self.height,
            height: self.width,
        }
    }

    fn anchors(self) -> [i64; 3] {
        [self.y, self.y + self.height / 2, self.y + self.height]
    }
}

// Compare in one dimension. Transposing the inputs gives the vertical guides.
fn horizontal_guides(
    moving: Rect,
    others: impl Iterator<Item = Rect>,
    tolerance: i64,
) -> Vec<Segment> {
    let mut aligned = None;
    let mut best = (i64::MAX, i64::MAX);
    let mut left = None;
    let mut right = None;
    let end = moving.x + moving.width;
    for other in others {
        let other_end = other.x + other.width;
        let span = end.max(other_end) - moving.x.min(other.x);
        for (at, anchor) in moving.anchors().into_iter().zip(other.anchors()) {
            let distance = (at - anchor).abs();
            if distance <= tolerance && (distance, span) < best {
                best = (distance, span);
                aligned = Some(Segment {
                    start: moving.x.min(other.x),
                    end: end.max(other_end),
                    at,
                    gap: false,
                });
            }
        }
        // Only measure between neighbours that share a row.
        if other.y >= moving.y + moving.height || other.y + other.height <= moving.y {
            continue;
        }
        if other_end < moving.x {
            left = Some(other_end.max(left.unwrap_or(other_end)));
        }
        if other.x > end {
            right = Some(other.x.min(right.unwrap_or(other.x)));
        }
    }
    let mut guides = Vec::with_capacity(3);
    if let Some(line) = aligned {
        guides.push(line);
    }
    if let (Some(left), Some(right)) = (left, right)
        && moving.x - left == right - end
    {
        let at = moving.y + moving.height / 2;
        guides.push(Segment {
            start: left,
            end: moving.x,
            at,
            gap: true,
        });
        guides.push(Segment {
            start: end,
            end: right,
            at,
            gap: true,
        });
    }
    guides
}

impl OpenCanvas {
    pub(super) fn drag_guides(&self, candidates: &[usize]) -> Vec<Div> {
        let Some(ids) = self.drag.as_ref().and_then(|drag| drag.moving_ids()) else {
            return Vec::new();
        };
        let nodes = || candidates.iter().map(|&i| &self.document.data.nodes[i]);
        let Some(moving) = nodes()
            .filter(|n| ids.contains(&n.id))
            .map(|n| self.rect_for(n))
            .reduce(Rect::union)
        else {
            return Vec::new();
        };
        let others = nodes()
            .filter(|node| node.kind != CanvasNodeKind::Group && !ids.contains(&node.id))
            .map(Rect::from)
            .filter(|r| self.visible_rect(*r));
        let tolerance = (2. / self.viewport.zoom).floor() as i64;
        let mut elements = Vec::new();
        for vertical in [false, true] {
            let axis = |r: Rect| if vertical { r.transpose() } else { r };
            for line in horizontal_guides(axis(moving), others.clone().map(axis), tolerance) {
                let position = |a| {
                    if vertical {
                        self.viewport.position(line.at, a)
                    } else {
                        self.viewport.position(a, line.at)
                    }
                };
                let start = position(line.start);
                let end = position(line.end);
                let width = end.x - start.x;
                let height = end.y - start.y;
                let color = if line.gap { ACCENT_HOVER } else { ACCENT };
                elements.push(
                    div()
                        .absolute()
                        .left(start.x)
                        .top(start.y)
                        .w(width.max(px(1.)))
                        .h(height.max(px(1.)))
                        .bg(rgb(color)),
                );
                if line.gap {
                    for p in [start, end] {
                        elements.push(
                            div()
                                .absolute()
                                .bg(rgb(color))
                                .when(vertical, |el| {
                                    el.left(p.x - px(4.)).top(p.y).w(px(9.)).h(px(1.))
                                })
                                .when(!vertical, |el| {
                                    el.left(p.x).top(p.y - px(4.)).w(px(1.)).h(px(9.))
                                }),
                        );
                    }
                    if width.max(height) >= px(38.) {
                        elements.push(
                            div()
                                .absolute()
                                .left(start.x + width / 2. - px(18.))
                                .top(start.y + height / 2. - px(8.))
                                .w(px(36.))
                                .h(px(16.))
                                .text_center()
                                .figures()
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .bg(rgb(CANVAS))
                                .text_color(rgb(color))
                                .child((line.end - line.start).to_string()),
                        );
                    }
                }
            }
        }
        elements
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guides_use_nearest_neighbours_in_the_same_row() {
        let card = |x, y| Rect {
            x,
            y,
            width: 100,
            height: 50,
        };
        let moving = card(200, 0);
        let others = [card(0, 0), card(80, 0), card(90, 60), card(320, 0)];
        let lines = horizontal_guides(moving, others.into_iter(), 2);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].at, 0);
        assert_eq!(
            lines[1],
            Segment {
                start: 180,
                end: 200,
                at: 25,
                gap: true
            }
        );
        assert_eq!(
            lines[2],
            Segment {
                start: 300,
                end: 320,
                at: 25,
                gap: true
            }
        );
        assert_eq!(
            horizontal_guides(card(201, 1), others.into_iter(), 2).len(),
            1
        );
        assert!(horizontal_guides(card(201, 4), others.into_iter(), 2).is_empty());
    }
}
