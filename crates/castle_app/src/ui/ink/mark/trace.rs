//! Input in board or screen coordinates. A lasso and a laser use
//! the same pointer stream as a pen but never become saved strokes.
use super::{Kind, Mark, Nib, Position, distance_to};
use crate::ui::ink::{Brush, Shape, Tool};
use std::{
    f64::consts::TAU,
    ops::Deref,
    time::{Duration, Instant},
};

#[derive(Clone)]
pub(in crate::ui) struct Trace {
    pub(in crate::ui) tool: Tool,
    pub(in crate::ui) mark: Mark,
    pub(in crate::ui) start: Position,
    pub(in crate::ui) tip: Position,
    pub(in crate::ui::ink) zoom: f64,
    pub(in crate::ui::ink) stamp: Option<std::rc::Rc<Mark>>,
    pub(in crate::ui::ink) filled: bool,
    moved: Instant,
    last_motion: Position,
}

impl Deref for Trace {
    type Target = Mark;
    fn deref(&self) -> &Mark {
        &self.mark
    }
}

impl Trace {
    pub(in crate::ui) fn new(tool: Tool, mut mark: Mark, zoom: f64) -> Self {
        let start = mark.points[0];
        match tool {
            Tool::Brush(brush) => {
                mark.brush = Some(brush);
                if mark.nibs.is_empty() {
                    mark.nibs.push(brush.nib());
                }
            }
            Tool::Lasso | Tool::Event => {
                mark.color = crate::theme::TEXT;
                mark.width = 1.5 / zoom;
            }
            _ => {}
        }
        Self {
            tool,
            mark,
            start,
            tip: start,
            zoom,
            stamp: None,
            filled: false,
            moved: Instant::now(),
            last_motion: start,
        }
    }

    pub(in crate::ui) fn extend(&mut self, to: Position, last: bool, nib: Option<Nib>) {
        self.tip = to;
        let distance = |p: Position| (p.0 - to.0).hypot(p.1 - to.1) * self.zoom;
        if distance(self.last_motion) > 3. {
            self.last_motion = to;
            self.moved = Instant::now();
        }
        if let Some(stamp) = &self.stamp
            && self.tool == Tool::Stamp
        {
            let color = self.mark.color;
            let (x, y) = self.start;
            let scale = distance(self.start).max(36.) / self.zoom / 100.;
            self.mark = stamp.moved(|(u, v)| (x + u * scale, y + v * scale));
            self.mark.color = color;
            return;
        }
        if let Tool::Shape(shape) = self.tool {
            self.mark.points = shape.points(self.start, to, self.zoom);
            self.mark.outline.get_mut().take();
            self.mark.contour_ends.clear();
            if shape == Shape::Question {
                let (x, y) = self.start;
                let side = (to.0 - x).abs().max((to.1 - y).abs()).max(24. / self.zoom);
                self.mark.dot((x, y + side * 0.47));
            } else if self.filled && shape.closed() && self.mark.points.len() > 2 {
                self.mark.fill();
            }
            return;
        }
        let nib = match self.tool {
            Tool::Brush(brush) => {
                let n = nib.unwrap_or_else(|| brush.nib());
                Some(if brush == Brush::Fountain {
                    n.fountain(self.mark.endpoints().1, to)
                } else {
                    n
                })
            }
            _ => nib,
        };
        self.mark
            .extend_scaled(to, (self.zoom, self.zoom), last, nib);
        if last
            && self.tool == Tool::Draw(Kind::Pen)
            && self.moved.elapsed() >= Duration::from_millis(450)
        {
            self.snap();
        }
    }

    // Only straighten a line if every sample is close to the chord. For
    // closed outlines compare normalized distance to a box and an ellipse.
    fn snap(&mut self) {
        let points = &self.mark.points;
        let (start, end) = self.mark.endpoints();
        let length = (start.0 - end.0).hypot(start.1 - end.1);
        let tolerance = (length * 0.06).max(4. / self.zoom);
        let shape = if length * self.zoom > 14.
            && points
                .iter()
                .all(|&p| distance_to(p, start, end) <= tolerance)
        {
            vec![start, end]
        } else {
            if points.len() < 5 {
                return;
            }
            let ((x, y), (r, b)) = self.mark.extents();
            let (w, h) = (r - x, b - y);
            if w.min(h) * self.zoom < 10. || length > w.min(h) * 0.4 {
                return;
            }
            let mut rectangle = 0.;
            let mut oval = 0.;
            let mut quarters = 0u8;
            for &(a, c) in points {
                let (u, v) = ((a - x) * 2. / w - 1., (c - y) * 2. / h - 1.);
                quarters |= 1 << (u8::from(u > 0.) + 2 * u8::from(v > 0.));
                rectangle += 1. - u.abs().max(v.abs());
                oval += (u.hypot(v) - 1.).abs();
            }
            if quarters != 15 || rectangle.min(oval) > points.len() as f64 * 0.12 {
                return;
            }
            let shape = if rectangle < oval {
                Shape::Rectangle
            } else {
                Shape::Ellipse
            };
            shape.points((x, y), (r, b), self.zoom)
        };
        self.mark.points = shape;
        self.mark.nibs.clear();
        self.mark.outline.get_mut().take();
    }
}

impl Nib {
    /// Keep a diagonal pen angle while letting pressure vary the width.
    pub(super) fn fountain(mut self, from: Position, to: Position) -> Self {
        let angle = (to.1 - from.1).atan2(to.0 - from.0);
        let scale = 0.55 + 0.95 * (angle - 0.7).sin().abs();
        self.size = (f64::from(self.size) * scale).round().clamp(45., 160.) as u8;
        self
    }
}

impl Brush {
    fn nib(self) -> Nib {
        Nib {
            size: 100,
            degrees: if self == Self::Marker { 75 } else { 0 },
            index: None,
        }
    }
}

impl Shape {
    pub(in crate::ui::ink) fn closed(self) -> bool {
        matches!(
            self,
            Self::Rectangle | Self::Ellipse | Self::Triangle | Self::Diamond
        )
    }

    pub(in crate::ui) fn points(
        self,
        (x, y): Position,
        (r, b): Position,
        zoom: f64,
    ) -> Vec<Position> {
        let (w, mut h) = (r - x, b - y);
        // A nearly square drag makes a true circle with either input device.
        if self == Self::Ellipse && (w.abs() - h.abs()).abs() <= w.abs() * 0.08 {
            h = w.abs().copysign(h);
        }
        let (cx, cy) = (x + w * 0.5, y + h * 0.5);
        if self == Self::Line {
            return vec![(x, y), (r, b)];
        }
        if matches!(
            self,
            Self::Check | Self::Cross | Self::Star | Self::Question
        ) {
            let side = w.abs().max(h.abs()).max(24. / zoom);
            let unit = |(u, v): Position| (x + u * side, y + v * side);
            return match self {
                Self::Check => vec![(-0.5, 0.), (-0.15, 0.35), (0.5, -0.4)],
                Self::Cross => vec![(-0.4, -0.4), (0.4, 0.4), (0., 0.), (0.4, -0.4), (-0.4, 0.4)],
                Self::Star => (0..=10)
                    .map(|i| {
                        let angle = TAU * f64::from(i) / 10.;
                        let radius = if i % 2 == 0 { 0.5 } else { 0.22 };
                        (angle.sin() * radius, -angle.cos() * radius)
                    })
                    .collect(),
                _ => vec![
                    (-0.27, -0.27),
                    (-0.19, -0.45),
                    (0.15, -0.45),
                    (0.28, -0.29),
                    (0.21, -0.1),
                    (0., 0.06),
                    (0., 0.23),
                ],
            }
            .into_iter()
            .map(unit)
            .collect();
        }
        if w.abs().min(h.abs()) * zoom < 1. {
            return vec![(x, y)];
        }
        match self {
            Self::Rectangle => vec![(x, y), (r, y), (r, b), (x, b), (x, y)],
            Self::Triangle => vec![(cx, y), (r, b), (x, b), (cx, y)],
            Self::Diamond => vec![(cx, y), (r, cy), (cx, b), (x, cy), (cx, y)],
            Self::Ellipse => (0..=64)
                .map(|i| {
                    let a = TAU * f64::from(i % 64) / 64.;
                    (cx + a.cos() * w / 2., cy + a.sin() * h / 2.)
                })
                .collect(),
            _ => unreachable!(),
        }
    }
}

impl Mark {
    /// Deterministic grains stay put when the viewport pans. Build one path
    /// per density band rather than one draw call per fleck.
    pub(super) fn grain(
        &self,
        width: f32,
        screen: impl Fn(Position) -> gpui::Point<gpui::Pixels>,
        window: &mut gpui::Window,
    ) {
        use gpui::{PathBuilder, point, px, rgba};
        let mut seed = 41_u32;
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed as f32 / u32::MAX as f32
        };
        let mut path = PathBuilder::fill();
        let mut previous = screen(self.points[0]);
        for (i, p) in self.centerline().enumerate() {
            let at = screen(p);
            let scale = self.nibs.get(i).map_or(1., |n| n.scale() as f32);
            let count = ((at - previous).magnitude() as f32 * scale * 1.8).clamp(2., 24.) as usize;
            let radius = width * scale * 0.55;
            for _ in 0..count {
                let t = random();
                let a = random() * std::f32::consts::TAU;
                let r = random().sqrt() * radius;
                let center =
                    previous + (at - previous) * t + point(px(a.cos() * r), px(a.sin() * r));
                let size = px((width * 0.08).clamp(0.45, 1.5));
                path.move_to(center - point(size, size));
                path.line_to(center + point(size, -size));
                path.line_to(center + point(px(0.), size));
                path.close();
            }
            previous = at;
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, rgba(self.color << 8 | 0x85));
        }
    }
}

impl Trace {
    pub(in crate::ui) fn usable_shape(&self) -> bool {
        self.points.len() > 1 && self.points.iter().any(|&p| p != self.points[0])
    }
    pub(in crate::ui) fn share(&self) -> bool {
        !self.is_cut()
            && matches!(
                self.tool,
                Tool::Draw(_) | Tool::Brush(_) | Tool::Laser | Tool::Shape(_)
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::ink::{Action, Edit, Link, Tools};

    fn trace(tool: Tool) -> Trace {
        let mut tools = Tools::default();
        tools.apply(Action::Tool(tool));
        tools.trace((0., 0.), 1., None)
    }

    #[test]
    fn near_square_ellipses_snap_to_circles_in_both_directions() {
        for tip in [(50., 52.), (-50., 48.), (-50., -51.)] {
            let mut circle = trace(Tool::Shape(Shape::Ellipse));
            circle.extend(tip, true, None);
            let ((x, y), (r, b)) = circle.extents();
            assert_eq!(r - x, b - y);
        }
        let mut oval = trace(Tool::Shape(Shape::Ellipse));
        oval.extend((100., 50.), true, None);
        assert_eq!(oval.extents(), ((0., 0.), (100., 50.)));
    }

    #[test]
    fn fountain_width_uses_direction_and_corrected_pressure() {
        let mut pen = trace(Tool::Brush(Brush::Fountain));
        let mut nib = Brush::Fountain.nib();
        nib.index = Some(42);
        pen.extend((50., 50.), false, Some(nib));
        pen.extend((100., 0.), false, Some(Brush::Fountain.nib()));
        assert!(pen.nibs[1].size < pen.nibs[2].size);
        let before = pen.nibs[1].size;
        nib.size = 140;
        pen.mark.correct(nib);
        assert!(pen.nibs[1].size > before);
        assert!(pen.nibs[1].size < pen.nibs[2].size);
    }

    #[test]
    fn held_lines_and_closed_shapes_snap_but_open_handwriting_does_not() {
        let mut line = trace(Tool::Draw(Kind::Pen));
        line.extend((35., 1.), false, None);
        line.extend((76., 0.), false, None);
        line.moved -= Duration::from_secs(1);
        line.extend((76., 0.), true, None);
        assert_eq!(line.points, [(0., 0.), (76., 0.)]);
        let mut outline = trace(Tool::Draw(Kind::Pen));
        for p in [(40., 2.), (70., 0.), (70., 40.), (0., 40.), (0., 1.)] {
            outline.extend(p, false, None);
        }
        outline.moved -= Duration::from_secs(1);
        outline.extend((0., 1.), true, None);
        assert_eq!(
            outline.points,
            [(0., 0.), (70., 0.), (70., 40.), (0., 40.), (0., 0.)]
        );
        let mut letter = trace(Tool::Draw(Kind::Pen));
        for p in [(10., 20.), (22., 0.), (30., 22.), (40., 0.)] {
            letter.extend(p, false, None);
        }
        letter.moved -= Duration::from_secs(1);
        letter.extend((40., 0.), true, None);
        assert_eq!(letter.points.len(), 5);
    }

    #[test]
    fn brush_profiles_and_links_survive_reload_and_replacement() {
        for brush in [Brush::Pencil, Brush::Marker, Brush::Fountain] {
            let mut ink = trace(Tool::Brush(brush));
            ink.extend((25., 13.), false, None);
            ink.extend((32., 48.), true, None);
            let link = Link::Note("notes/walk".into());
            let mark = ink.edited(&Edit::Link(Some(link.clone())), (0., 0.), 1.);
            let mut value = mark.write("ink");
            value["unknown"] = serde_json::json!([1, 2]);
            let read = Mark::read(&value).unwrap();
            assert_eq!(read.brush, Some(brush));
            assert_eq!(read.nibs.len(), read.points.len());
            assert_eq!(read.link(), Some(&link));
            read.edited(&Edit::Link(None), (0., 0.), 1.)
                .replace(&mut value, "ink");
            assert!(value.get("inkLink").is_none());
            assert_eq!(value["unknown"], serde_json::json!([1, 2]));
        }
    }

    #[test]
    fn stamp_preserves_disconnected_shapes_and_removes_source_links() {
        let mut ink = trace(Tool::Brush(Brush::Marker));
        ink.extend((75., 0.), true, None);
        let link = Edit::Link(Some(Link::Task("private title".into())));
        let linked = ink.edited(&link, (0., 0.), 1.);
        let second = linked.moved(|(x, y)| (x, y + 40.));
        let stamp = Mark::stencil(&[linked, second]).unwrap();
        let data = stamp.write("stamp").to_string();
        assert!(!data.contains("private title"));
        let read = Mark::read_stamp(&data).unwrap();
        assert!(read.contour_ends.len() >= 2);
        let mut tools = Tools::default();
        tools.apply(Action::Stamp(std::rc::Rc::new(read)));
        let mut placed = tools.trace((100., 100.), 1., None);
        placed.extend((200., 100.), true, None);
        assert!(placed.is_cut());
        assert!(!placed.hit((100., 100.), (100., 100.), 1.));
        let mut question = trace(Tool::Shape(Shape::Question));
        question.extend((0., 0.), true, None);
        assert!(question.contour_ends.len() >= 2);
    }
}
