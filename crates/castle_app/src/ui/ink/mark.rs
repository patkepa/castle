//! Stroke geometry in board or content coordinates. Paint and hit testing
//! use the same projection back into board space.
use crate::ui::canvas::{
    geometry::{Rect, SAFE_INTEGER, display},
    viewport::CanvasViewport,
};
use gpui::{
    Bounds, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Point, StrokeOptions, Window, fill,
    point, px, rgba, size,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{cell::RefCell, fmt::Write};

pub(in crate::ui) type Position = (f64, f64);

fn sample((x, y): Position) -> Position {
    let limit = SAFE_INTEGER as f64;
    // Adding zero turns -0 into 0.
    let round = |value: f64| ((value * 100.).round() / 100.).clamp(-limit, limit) + 0.;
    (round(x), round(y))
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(in crate::ui) enum Kind {
    Pen,
    Highlighter,
    Arrow,
}

#[derive(Clone)]
pub(in crate::ui) struct Mark {
    kind: Kind,
    color: u32,
    width: f64,
    points: Vec<Position>,
    // While the pen moves, already finished strokes keep their outlines.
    outline: RefCell<Option<(CanvasViewport, Point<Pixels>, gpui::Path)>>,
}

impl Mark {
    pub(in crate::ui) fn new(kind: Kind, color: u32, width: f64, start: Position) -> Self {
        Self {
            kind,
            color,
            width,
            points: vec![sample(start)],
            outline: RefCell::default(),
        }
    }

    pub(in crate::ui) fn extend(&mut self, to: Position, zoom: f64, last: bool) {
        self.extend_scaled(to, (zoom, zoom), last);
    }

    /// Adds a point, unless it is too close on the screen to tell apart.
    /// A unit is `scale` pixels wide and high.
    pub(in crate::ui) fn extend_scaled(&mut self, to: Position, scale: (f64, f64), last: bool) {
        let to = sample(to);
        let from = *self.points.last().unwrap();
        if from == to {
            return;
        }
        if self.kind == Kind::Arrow {
            self.points.truncate(1);
        } else if !last && ((to.0 - from.0) * scale.0).hypot((to.1 - from.1) * scale.1) < 1.5 {
            return;
        }
        self.points.push(to);
        self.outline.get_mut().take();
    }

    pub(in crate::ui) fn endpoints(&self) -> (Position, Position) {
        (self.points[0], *self.points.last().unwrap())
    }

    /// Transform the geometry while keeping line weight in board units.
    pub(in crate::ui) fn mapped(&self, transform: impl Fn(Position) -> Position) -> Self {
        Self {
            points: self.points.iter().copied().map(transform).collect(),
            outline: RefCell::default(),
            kind: self.kind,
            color: self.color,
            width: self.width,
        }
    }

    /// Like `mapped`, for a place that the stroke then stays in.
    pub(in crate::ui) fn moved(&self, transform: impl Fn(Position) -> Position) -> Self {
        self.mapped(|point| sample(transform(point)))
    }

    pub(in crate::ui) fn complete(&self) -> bool {
        self.kind != Kind::Arrow || (self.points.len() == 2 && self.points[0] != self.points[1])
    }

    // SVG-style point pairs keep long strokes compact even in pretty-printed
    // JSON and avoid allocating two JSON values per sample in every undo step.
    pub(in crate::ui) fn write(&self, id: &str) -> Value {
        let mut points = String::new();
        for &(x, y) in &self.points {
            if !points.is_empty() {
                points.push(' ');
            }
            write!(points, "{x},{y}").unwrap();
        }
        json!({
            "id": id, "kind": self.kind, "version": 1,
            "color": format!("#{:06x}", self.color), "width": self.width, "points": points
        })
    }

    pub(in crate::ui) fn read(value: &Value) -> Option<Self> {
        if value["version"] != 1 {
            return None;
        }
        let kind = Kind::deserialize(&value["kind"]).ok()?;
        let color = value["color"].as_str()?.strip_prefix('#')?;
        let width = value["width"].as_f64()?;
        if color.len() != 6
            || !color.bytes().all(|c| c.is_ascii_hexdigit())
            || !(0.1..=4_000_000.).contains(&width)
        {
            return None;
        }
        let coordinate = |s: &str| {
            s.parse::<f64>()
                .ok()
                .filter(|v| v.abs() <= SAFE_INTEGER as f64)
        };
        let points = value["points"]
            .as_str()?
            .split_ascii_whitespace()
            .map(|pair| {
                let (x, y) = pair.split_once(',')?;
                Some((coordinate(x)?, coordinate(y)?))
            })
            .collect::<Option<Vec<_>>>()?;
        let mark = Self {
            kind,
            color: u32::from_str_radix(color, 16).ok()?,
            width,
            points,
            outline: RefCell::default(),
        };
        (!mark.points.is_empty() && mark.complete()).then_some(mark)
    }

    fn arrowhead(&self) -> Option<[Position; 3]> {
        if self.kind != Kind::Arrow || !self.complete() {
            return None;
        }
        let (x, y) = self.points[1];
        let (dx, dy) = (x - self.points[0].0, y - self.points[0].1);
        let length = dx.hypot(dy);
        let scale = (self.width * 4.5 / length).min(0.45);
        let (dx, dy) = (dx * scale, dy * scale);
        Some([
            (x - dx - dy * 0.55, y - dy + dx * 0.55),
            (x, y),
            (x - dx + dy * 0.55, y - dy - dx * 0.55),
        ])
    }

    #[cfg(target_os = "macos")]
    pub(in crate::ui) fn web_path(&self) -> Value {
        json!({
            "color": self.color, "alpha": if self.kind==Kind::Highlighter {0.4} else {1.},
            "width": self.width, "points": self.points, "head": self.arrowhead()
        })
    }

    // Maximum distance from a sample to any part of the rendered stroke,
    // including the arrowhead and rounded cap.
    pub(in crate::ui) fn reach(&self) -> f64 {
        self.width * if self.kind == Kind::Arrow { 6. } else { 0.5 }
    }

    pub(in crate::ui) fn bounds(&self) -> Rect {
        let radius = self.width / 2.;
        self.points
            .iter()
            .copied()
            .chain(self.arrowhead().into_iter().flatten())
            .map(|point| Rect::around(point, radius))
            .reduce(Rect::union)
            .unwrap()
    }

    pub(in crate::ui) fn hit(&self, from: Position, to: Position, radius: f64) -> bool {
        let reach = radius + self.width / 2.;
        let crosses = |pair: &[Position]| near_segment(from, to, pair[0], pair[1], reach);
        if self.points.len() == 1 {
            return distance_to(self.points[0], from, to) <= reach;
        }
        self.points.windows(2).any(crosses)
            || self
                .arrowhead()
                .is_some_and(|head| head.windows(2).any(crosses))
    }

    // A stroke circling a live page should leave that page interactive.
    // A continuous path that overlaps the card either starts inside it or
    // touches one of its four sides.
    #[cfg(any(test, target_os = "macos", target_os = "linux", target_os = "windows"))]
    pub(in crate::ui) fn overlaps(&self, rect: Rect) -> bool {
        let (left, top) = (rect.x as f64, rect.y as f64);
        let (right, bottom) = (left + rect.width as f64, top + rect.height as f64);
        let (x, y) = self.points[0];
        ((left..=right).contains(&x) && (top..=bottom).contains(&y))
            || self.hit((left, top), (right, top), 0.)
            || self.hit((right, top), (right, bottom), 0.)
            || self.hit((right, bottom), (left, bottom), 0.)
            || self.hit((left, bottom), (left, top), 0.)
    }

    pub(in crate::ui) fn paint(
        &self,
        view: CanvasViewport,
        origin: Point<Pixels>,
        window: &mut Window,
    ) {
        let screen = |(x, y): Position| {
            origin
                + point(
                    px(display((x - view.x) * view.zoom)),
                    px(display((y - view.y) * view.zoom)),
                )
        };
        let width = (self.width * view.zoom) as f32;
        let alpha = if self.kind == Kind::Highlighter {
            0x66
        } else {
            0xff
        };
        let ink = rgba(self.color << 8 | alpha);
        let start = screen(self.points[0]);
        if self.points.len() == 1 {
            let radius = px(width / 2.);
            let bounds = Bounds::new(start - point(radius, radius), size(px(width), px(width)));
            window.paint_quad(fill(bounds, ink).corner_radii(radius));
            return;
        }
        if let Some((previous, offset, path)) = &*self.outline.borrow()
            && *previous == view
            && *offset == origin
        {
            window.paint_path(path.clone(), ink);
            return;
        }
        let mut path = PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
            line_width: width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        }));
        path.move_to(start);
        // Round the joins between adjacent samples. Limit the rounding at
        // sparse samples so a sharp corner stays under the pen and eraser.
        for triple in self.points.windows(3) {
            let center = screen(triple[1]);
            let toward = |p| {
                let delta = screen(p) - center;
                center + delta * (width / delta.magnitude() as f32).min(0.5)
            };
            path.line_to(toward(triple[0]));
            path.curve_to(toward(triple[2]), center);
        }
        path.line_to(screen(*self.points.last().unwrap()));
        if let Some([left, tip, right]) = self.arrowhead() {
            path.move_to(screen(left));
            path.line_to(screen(tip));
            path.line_to(screen(right));
        }
        if let Ok(path) = path.build() {
            self.outline.replace(Some((view, origin, path.clone())));
            window.paint_path(path, ink);
        }
    }
}

fn distance_to(p: Position, a: Position, b: Position) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (x, y) = (p.0 - a.0, p.1 - a.1);
    let t = ((x * dx + y * dy) / (dx * dx + dy * dy).max(f64::EPSILON)).clamp(0., 1.);
    (x - t * dx).hypot(y - t * dy)
}

// Test the entire eraser sweep, including crossings between sparse events.
fn near_segment(a: Position, b: Position, c: Position, d: Position, reach: f64) -> bool {
    let side = |p: Position, q: Position, r: Position| {
        (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)
    };
    (side(a, b, c) * side(a, b, d) < 0. && side(c, d, a) * side(c, d, b) < 0.)
        || distance_to(a, c, d) <= reach
        || distance_to(b, c, d) <= reach
        || distance_to(c, a, b) <= reach
        || distance_to(d, a, b) <= reach
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erasing_follows_the_path_including_arrowheads_and_dots() {
        let mut arrow = Mark::new(Kind::Arrow, 0x55ff66, 6., (0., 0.));
        assert!(!arrow.complete());
        arrow.extend((100., 0.), 1., true);
        let arrow = Mark::read(&arrow.write("test")).unwrap();
        assert!(arrow.hit((74., 14.), (74., 14.), 1.));
        assert!(!arrow.hit((25., 14.), (25., 14.), 1.));
        assert!(arrow.hit((50., -200.), (50., 200.), 1.));
        let dot = Mark::new(Kind::Pen, 0, 4., (0., 0.));
        assert!(dot.hit((-10., 3.), (20., 3.), 1.));
        assert!(!dot.hit((10., 0.), (20., 0.), 1.));
    }

    #[test]
    fn a_stroke_around_a_live_page_keeps_the_page_interactive() {
        let page = Rect {
            x: 20,
            y: 20,
            width: 60,
            height: 60,
        };
        let mut pen = Mark::new(Kind::Pen, 0, 4., (0., 0.));
        for point in [(0., 100.), (100., 100.), (100., 0.), (0., 0.)] {
            pen.extend(point, 1., false);
        }
        assert!(pen.bounds().intersects(page));
        assert!(!pen.overlaps(page));
        pen.extend((100., 100.), 1., true);
        assert!(pen.overlaps(page));
        assert!(Mark::new(Kind::Pen, 0, 4., (50., 50.)).overlaps(page));
    }

    #[test]
    fn unsupported_or_invalid_items_are_not_painted() {
        let pen = Mark::new(Kind::Pen, 0, 4., (0., 0.)).write("test");
        for (field, invalid) in [
            ("version", json!(2)),
            ("kind", json!("stencil")),
            ("width", json!(-10)),
            ("points", json!("")),
            ("points", json!("4,NaN")),
            ("points", json!("1e90,0")),
            ("color", json!("#33zz22")),
        ] {
            let mut item = pen.clone();
            item[field] = invalid;
            assert!(Mark::read(&item).is_none());
        }
    }
}
