//! Lines between cards run straight and turn square corners, like the gaps
//! between stones.

use std::ops::Range;

use super::{geometry::Rect, task_relations::EdgeRelation, viewport::CanvasViewport};
use castle_runtime::CanvasEdge;
use gpui::{PathBuilder, Pixels, Point, point, px};

/// How far a line goes on from a card before it turns back, in board units.
const STUB: f32 = 22.;
/// The largest radius of a corner.
const CORNER: f32 = 7.;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    pub(super) const ALL: [Self; 4] = [Self::Top, Self::Right, Self::Bottom, Self::Left];

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }
    fn parse(value: &str) -> Option<Self> {
        match value {
            "top" => Some(Self::Top),
            "right" => Some(Self::Right),
            "bottom" => Some(Self::Bottom),
            "left" => Some(Self::Left),
            _ => None,
        }
    }

    pub(super) fn pair(from: Rect, to: Rect) -> (Self, Self) {
        let dx = to.x + to.width / 2 - (from.x + from.width / 2);
        let dy = to.y + to.height / 2 - (from.y + from.height / 2);
        if dx.abs() >= dy.abs() {
            if dx >= 0 {
                (Self::Right, Self::Left)
            } else {
                (Self::Left, Self::Right)
            }
        } else if dy >= 0 {
            (Self::Bottom, Self::Top)
        } else {
            (Self::Top, Self::Bottom)
        }
    }

    /// Sides for an arrow from a parent to a card below or above it, which
    /// draws a tree and leaves the other sides to the order of the work.
    fn stacked(from: Rect, to: Rect) -> (Self, Self) {
        if to.y >= from.y + from.height {
            (Self::Bottom, Self::Top)
        } else if from.y >= to.y + to.height {
            (Self::Top, Self::Bottom)
        } else {
            Self::pair(from, to)
        }
    }

    pub(super) fn anchor(self, rect: Rect, viewport: CanvasViewport) -> Point<Pixels> {
        let (x, y) = match self {
            Self::Top => (rect.x + rect.width / 2, rect.y),
            Self::Right => (rect.x + rect.width, rect.y + rect.height / 2),
            Self::Bottom => (rect.x + rect.width / 2, rect.y + rect.height),
            Self::Left => (rect.x, rect.y + rect.height / 2),
        };
        viewport.position(x, y)
    }

    pub(super) fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
        }
    }

    fn sideways(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    /// The same side with right and down swapped.
    fn turned(self) -> Self {
        match self {
            Self::Top => Self::Left,
            Self::Left => Self::Top,
            Self::Bottom => Self::Right,
            Self::Right => Self::Bottom,
        }
    }

    /// Which way it faces: 1 for right and down, -1 for left and up.
    fn sign(self) -> f32 {
        match self {
            Self::Right | Self::Bottom => 1.,
            Self::Left | Self::Top => -1.,
        }
    }
    pub(super) fn direction(self, distance: Pixels) -> Point<Pixels> {
        match self {
            Self::Top => point(px(0.), -distance),
            Self::Right => point(distance, px(0.)),
            Self::Bottom => point(px(0.), distance),
            Self::Left => point(-distance, px(0.)),
        }
    }
}

/// A line from one card to another. Its pieces meet at right angles.
#[derive(Clone, Copy, Debug)]
pub(super) struct EdgePath {
    points: [Point<Pixels>; Self::MOST],
    count: usize,
}

/// The distance between two points on one level or above each other.
fn apart(a: Point<Pixels>, b: Point<Pixels>) -> f32 {
    let delta = b - a;
    f32::from(delta.x).abs() + f32::from(delta.y).abs()
}

fn turned(at: Point<Pixels>) -> Point<Pixels> {
    point(at.y, at.x)
}

impl EdgePath {
    const MOST: usize = 6;

    /// Drops the points that a straight piece passes anyway.
    fn through(points: impl IntoIterator<Item = Point<Pixels>>) -> Self {
        let mut path = Self {
            points: Default::default(),
            count: 0,
        };
        for next in points {
            if path.count > 0 && apart(path.end(), next) < 0.01 {
                continue;
            }
            if path.count > 1 {
                let (a, b) = (path.points[path.count - 2], path.end());
                let straight = |a: Pixels, b: Pixels, c: Pixels| {
                    f32::from(b - a).abs() < 0.01 && f32::from(c - b).abs() < 0.01
                };
                if straight(a.x, b.x, next.x) || straight(a.y, b.y, next.y) {
                    path.points[path.count - 1] = next;
                    continue;
                }
            }
            path.points[path.count] = next;
            path.count += 1;
        }
        path
    }

    pub(super) fn new(from: Rect, to: Rect, edge: &CanvasEdge, viewport: CanvasViewport) -> Self {
        let (from_auto, to_auto) = match EdgeRelation::of(edge) {
            Some(EdgeRelation::Subtask) => Side::stacked(from, to),
            _ => Side::pair(from, to),
        };
        let side = |key, fallback| {
            edge.properties
                .get(key)
                .and_then(|value| value.as_str())
                .and_then(Side::parse)
                .unwrap_or(fallback)
        };
        let from_side = side("fromSide", from_auto);
        let to_side = side("toSide", to_auto);
        let from = from_side.anchor(from, viewport);
        let to = to_side.anchor(to, viewport);
        Self::between(from, to, from_side, to_side, viewport.zoom)
    }

    pub(super) fn between(
        from: Point<Pixels>,
        to: Point<Pixels>,
        from_side: Side,
        to_side: Side,
        zoom: f64,
    ) -> Self {
        if !from_side.sideways() {
            let mut path = Self::between(
                turned(from),
                turned(to),
                from_side.turned(),
                to_side.turned(),
                zoom,
            );
            path.points = path.points.map(turned);
            return path;
        }
        let stub = STUB * zoom as f32;
        let forth = from_side.sign();
        // Where it may turn after leaving the first card.
        let out = from.x + px(stub * forth);
        let ahead = f32::from(to.x - from.x) * forth;
        if to_side == from_side {
            let far = to.x + px(stub * forth);
            let turn = if forth > 0. {
                out.max(far)
            } else {
                out.min(far)
            };
            Self::through([from, point(turn, from.y), point(turn, to.y), to])
        } else if to_side.sideways() {
            if ahead >= 0. {
                let middle = (from.x + to.x) / 2.;
                Self::through([from, point(middle, from.y), point(middle, to.y), to])
            } else {
                // The cards face away from each other, so it goes around.
                let into = to.x - px(stub * forth);
                let middle = (from.y + to.y) / 2.;
                Self::through([
                    from,
                    point(out, from.y),
                    point(out, middle),
                    point(into, middle),
                    point(into, to.y),
                    to,
                ])
            }
        } else if ahead >= 0. && f32::from(from.y - to.y) * to_side.sign() >= 0. {
            Self::through([from, point(to.x, from.y), to])
        } else {
            let level = to.y + px(stub * to_side.sign());
            Self::through([
                from,
                point(out, from.y),
                point(out, level),
                point(to.x, level),
                to,
            ])
        }
    }

    pub(super) fn points(&self) -> &[Point<Pixels>] {
        &self.points[..self.count]
    }

    #[cfg(test)]
    pub(super) fn start(&self) -> Point<Pixels> {
        self.points[0]
    }

    pub(super) fn end(&self) -> Point<Pixels> {
        self.points[self.count.saturating_sub(1)]
    }

    pub(super) fn length(&self) -> f32 {
        let pieces = self.points().windows(2);
        pieces.map(|piece| apart(piece[0], piece[1])).sum()
    }

    pub(super) fn visible_in(&self, room: gpui::Size<Pixels>, zoom: f32, labeled: bool) -> bool {
        if room.width <= px(0.) || room.height <= px(0.) {
            return true;
        }
        // Include arrowheads, the click tolerance and the largest possible
        // centered label.
        let margin = px((16. * zoom).max(8.));
        let horizontal = if labeled {
            margin.max(px(125. * zoom))
        } else {
            margin
        };
        let points = self.points();
        !(points.iter().all(|p| p.x < -horizontal)
            || points.iter().all(|p| p.x > room.width + horizontal)
            || points.iter().all(|p| p.y < -margin)
            || points.iter().all(|p| p.y > room.height + margin))
    }

    /// The first part of the same line, from 0 to 1.
    pub(super) fn prefix(&self, t: f32) -> Self {
        if t >= 1. {
            *self
        } else {
            self.part(0.0..self.length() * t.max(0.))
        }
    }

    /// The part of it between two distances from its start.
    pub(super) fn part(&self, range: Range<f32>) -> Self {
        let mut passed = 0.;
        let mut inside = Vec::with_capacity(Self::MOST);
        inside.push(self.at_distance(range.start));
        for piece in self.points().windows(2) {
            passed += apart(piece[0], piece[1]);
            if passed > range.start && passed < range.end {
                inside.push(piece[1]);
            }
        }
        inside.push(self.at_distance(range.end));
        Self::through(inside)
    }

    pub(super) fn at_distance(&self, distance: f32) -> Point<Pixels> {
        let mut left = distance.max(0.);
        for piece in self.points().windows(2) {
            let length = apart(piece[0], piece[1]);
            if left <= length && length > 0. {
                return piece[0] + (piece[1] - piece[0]) * (left / length);
            }
            left -= length;
        }
        self.end()
    }

    #[cfg(test)]
    pub(super) fn at(&self, t: f32) -> Point<Pixels> {
        self.at_distance(self.length() * t)
    }

    /// Whether it runs sideways at this distance from its start.
    pub(super) fn sideways_at(&self, distance: f32) -> bool {
        let mut left = distance;
        for piece in self.points().windows(2) {
            let length = apart(piece[0], piece[1]);
            if left <= length {
                return piece[0].y == piece[1].y;
            }
            left -= length;
        }
        true
    }

    pub(super) fn distance_to(&self, point: Point<Pixels>) -> f32 {
        let pieces = self.points().windows(2).map(|piece| {
            let nearest = |a: Pixels, b: Pixels, at: Pixels| at.max(a.min(b)).min(a.max(b));
            let x = nearest(piece[0].x, piece[1].x, point.x) - point.x;
            let y = nearest(piece[0].y, piece[1].y, point.y) - point.y;
            f32::from(x).hypot(f32::from(y))
        });
        pieces.fold(f32::INFINITY, f32::min)
    }

    /// Adds it to `path`, moved by `origin`, with its corners rounded.
    pub(super) fn trace(&self, path: &mut PathBuilder, origin: Point<Pixels>, zoom: f32) {
        let points = self.points();
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            return;
        };
        path.move_to(origin + *first);
        for corner in points.windows(3) {
            let [before, at, after] = [corner[0], corner[1], corner[2]];
            let (into, out) = (apart(before, at), apart(at, after));
            let radius = (CORNER * zoom).min(into / 2.).min(out / 2.);
            path.line_to(origin + at + (before - at) * (radius / into));
            path.curve_to(origin + at + (after - at) * (radius / out), origin + at);
        }
        path.line_to(origin + *last);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn between(from: (f32, f32), to: (f32, f32), sides: (Side, Side)) -> Vec<(f32, f32)> {
        let at = |(x, y)| point(px(x), px(y));
        let path = EdgePath::between(at(from), at(to), sides.0, sides.1, 1.);
        let points = path.points().iter();
        points.map(|p| (f32::from(p.x), f32::from(p.y))).collect()
    }

    #[test]
    fn lines_turn_square_corners_halfway_between_cards() {
        let facing = (Side::Right, Side::Left);
        assert_eq!(
            between((0., 0.), (100., 40.), facing),
            [(0., 0.), (50., 0.), (50., 40.), (100., 40.)]
        );
        assert_eq!(
            between((0., 0.), (100., 0.), facing),
            [(0., 0.), (100., 0.)]
        );
        let stacked = (Side::Bottom, Side::Top);
        assert_eq!(
            between((0., 0.), (40., 100.), stacked),
            [(0., 0.), (0., 50.), (40., 50.), (40., 100.)]
        );
        assert_eq!(
            between((0., 0.), (100., 80.), (Side::Right, Side::Top)),
            [(0., 0.), (100., 0.), (100., 80.)]
        );
    }

    #[test]
    fn lines_leave_and_reach_cards_from_outside() {
        for from_side in Side::ALL {
            for to_side in Side::ALL {
                for to in [(200., 150.), (-200., 150.), (-200., -150.), (200., -150.)] {
                    let points = between((0., 0.), to, (from_side, to_side));
                    let step = |a: (f32, f32), b: (f32, f32)| {
                        point(px((b.0 - a.0).signum()), px((b.1 - a.1).signum()))
                    };
                    let along = |step: Point<Pixels>, side: Side| {
                        let out = side.direction(px(1.));
                        f32::from(step.x) * f32::from(out.x) + f32::from(step.y) * f32::from(out.y)
                    };
                    let count = points.len();
                    let leaves = along(step(points[0], points[1]), from_side);
                    let arrives = along(step(points[count - 1], points[count - 2]), to_side);
                    assert!(
                        leaves > 0. && arrives > 0.,
                        "{from_side:?} to {to_side:?} at {to:?}: {points:?}"
                    );
                    for piece in points.windows(2) {
                        assert!(piece[0].0 == piece[1].0 || piece[0].1 == piece[1].1);
                    }
                }
            }
        }
    }

    #[test]
    fn a_new_line_draws_along_the_whole_one() {
        let path = EdgePath::between(
            point(px(10.), px(20.)),
            point(px(220.), px(200.)),
            Side::Bottom,
            Side::Left,
            1.,
        );
        for t in [0., 0.25, 0.5, 0.75, 1.] {
            let prefix = path.prefix(t);
            assert_eq!(prefix.start(), path.start());
            assert!(apart(prefix.end(), path.at(t)) < 0.01);
            assert!((prefix.length() - path.length() * t).abs() < 0.01);
            assert!(path.distance_to(prefix.at(0.5)) < 0.01);
        }
    }

    #[test]
    fn a_label_takes_a_part_out_of_its_line() {
        let path = EdgePath::between(
            point(px(0.), px(0.)),
            point(px(100.), px(40.)),
            Side::Right,
            Side::Left,
            1.,
        );
        let middle = path.length() / 2.;
        assert!(!path.sideways_at(middle));
        assert_eq!(path.at(0.5), point(px(50.), px(20.)));
        let before = path.part(0.0..middle - 9.);
        let after = path.part(middle + 9.0..path.length());
        assert_eq!(before.end(), point(px(50.), px(11.)));
        assert_eq!(after.start(), point(px(50.), px(29.)));
        assert_eq!(after.end(), path.end());
    }

    #[test]
    fn parent_arrows_run_down_to_sub_tasks_below() {
        let card = |x, y| Rect {
            x,
            y,
            width: 300,
            height: 170,
        };
        let parent = card(0, 0);
        assert_eq!(
            Side::stacked(parent, card(800, 280)),
            (Side::Bottom, Side::Top)
        );
        assert_eq!(
            Side::stacked(parent, card(-800, -280)),
            (Side::Top, Side::Bottom)
        );
        assert_eq!(
            Side::stacked(parent, card(500, 40)),
            (Side::Right, Side::Left)
        );
    }
}
