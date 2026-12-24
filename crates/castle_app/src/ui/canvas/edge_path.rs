use super::{geometry::Rect, task_relations::EdgeRelation, viewport::CanvasViewport};
use castle_runtime::CanvasEdge;
use gpui::{PathBuilder, Pixels, Point, point, px};
pub(super) fn edge_arrow(
    path: &mut PathBuilder,
    from: Point<Pixels>,
    to: Point<Pixels>,
    zoom: f32,
) {
    let delta = to - from;
    let length = f32::from(delta.x).hypot(f32::from(delta.y));
    if length <= f32::EPSILON {
        return;
    }
    let x = f32::from(delta.x) / length;
    let y = f32::from(delta.y) / length;
    let back = to - point(px(x * 14. * zoom), px(y * 14. * zoom));
    let normal = point(px(-y * 7. * zoom), px(x * 7. * zoom));
    path.move_to(back + normal);
    path.line_to(to);
    path.line_to(back - normal);
    path.close();
}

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
    pub(super) fn direction(self, distance: Pixels) -> Point<Pixels> {
        match self {
            Self::Top => point(px(0.), -distance),
            Self::Right => point(distance, px(0.)),
            Self::Bottom => point(px(0.), distance),
            Self::Left => point(-distance, px(0.)),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct EdgeCurve {
    pub(super) from: Point<Pixels>,
    pub(super) to: Point<Pixels>,
    pub(super) control_from: Point<Pixels>,
    pub(super) control_to: Point<Pixels>,
}

impl EdgeCurve {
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
        let delta = to - from;
        let length = f32::from(delta.x).hypot(f32::from(delta.y));
        let scale = zoom as f32;
        let distance = px((length * 0.42).clamp(48. * scale, 180. * scale));
        Self {
            from,
            to,
            control_from: from + from_side.direction(distance),
            control_to: to + to_side.direction(distance),
        }
    }

    pub(super) fn visible_in(self, room: gpui::Size<Pixels>, zoom: f32, labeled: bool) -> bool {
        if room.width <= px(0.) || room.height <= px(0.) {
            return true;
        }
        // A cubic lies inside the bounds of its control points. Include arrowheads,
        // the click tolerance and the largest possible centered label.
        let margin = px((16. * zoom).max(8.));
        let horizontal = if labeled {
            margin.max(px(125. * zoom))
        } else {
            margin
        };
        let points = [self.from, self.control_from, self.control_to, self.to];
        !(points.iter().all(|p| p.x < -horizontal)
            || points.iter().all(|p| p.x > room.width + horizontal)
            || points.iter().all(|p| p.y < -margin)
            || points.iter().all(|p| p.y > room.height + margin))
    }

    /// The first part of the same cubic, with its tangent at the moving tip.
    pub(super) fn prefix(self, t: f32) -> Self {
        if t >= 1. {
            return self;
        }
        let control_from = self.from + (self.control_from - self.from) * t;
        let middle = self.control_from + (self.control_to - self.control_from) * t;
        Self {
            from: self.from,
            control_from,
            control_to: control_from + (middle - control_from) * t,
            to: self.at(t),
        }
    }

    pub(super) fn at(self, t: f32) -> Point<Pixels> {
        let u = 1. - t;
        self.from * u.powi(3)
            + self.control_from * (3. * u * u * t)
            + self.control_to * (3. * u * t * t)
            + self.to * t.powi(3)
    }

    pub(super) fn distance_to(self, point: Point<Pixels>) -> f32 {
        let mut previous = self.from;
        let mut best = f32::INFINITY;
        for index in 1..=16 {
            let next = self.at(index as f32 / 16.);
            let segment = next - previous;
            let delta = point - previous;
            let (dx, dy) = (f32::from(segment.x), f32::from(segment.y));
            let (px, py) = (f32::from(delta.x), f32::from(delta.y));
            let fraction =
                ((px * dx + py * dy) / (dx * dx + dy * dy).max(f32::EPSILON)).clamp(0., 1.);
            best = best.min((px - fraction * dx).hypot(py - fraction * dy));
            previous = next;
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connector_draws_along_the_original_curve() {
        let curve = EdgeCurve::between(
            gpui::point(px(10.), px(20.)),
            gpui::point(px(220.), px(200.)),
            Side::Bottom,
            Side::Left,
            1.,
        );
        for t in [0., 0.25, 0.5, 0.75, 1.] {
            let prefix = curve.prefix(t);
            assert_eq!(prefix.from, curve.from);
            assert_eq!(prefix.to, curve.at(t));
            let delta = prefix.at(0.5) - curve.at(t * 0.5);
            assert!(delta.x.abs() < px(0.001) && delta.y.abs() < px(0.001));
        }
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
