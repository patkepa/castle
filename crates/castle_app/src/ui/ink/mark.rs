//! Stroke geometry in board or content coordinates. Paint and hit testing
//! use the same projection back into board space.
mod edit;
mod erase;
mod laser;
mod trace;
use super::{Brush, Link};
pub(in crate::ui) use erase::Erasure;
pub(in crate::ui) use laser::{LASER_TIME, Lasers};
pub(in crate::ui) use trace::Trace;

use super::{Nib, nib};
use crate::ui::canvas::{
    geometry::{Rect, SAFE_INTEGER, display},
    viewport::CanvasViewport,
};
use castle_runtime::LiveStroke;
use gpui::{
    Bounds, FillOptions, FillRule, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Point,
    StrokeOptions, Window, fill, point, px, rgba, size,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{cell::RefCell, fmt::Write, sync::Arc};

pub(in crate::ui) type Position = (f64, f64);
pub(super) type InkPath = lyon_path::builder::WithSvg<lyon_path::BuilderImpl>;

fn sample((x, y): Position) -> Position {
    let limit = SAFE_INTEGER as f64;
    // Adding zero turns -0 into 0.
    let round = |value: f64| ((value * 100.).round() / 100.).clamp(-limit, limit) + 0.;
    (round(x), round(y))
}

pub(in crate::ui) use castle_runtime::InkKind as Kind;

#[derive(Clone)]
pub(in crate::ui) struct Mark {
    kind: Kind,
    color: u32,
    brush: Option<Brush>,
    link: Option<Link>,
    // Display previously revealed covers without restoring the retired tool.
    legacy_revealed: bool,
    width: f64,
    points: Vec<Position>,
    /// Empty for a centerline. After a partial erase, the points instead
    /// describe closed contours, with an exclusive end index for each one.
    contour_ends: Vec<usize>,
    /// Empty for ordinary fixed-width strokes, otherwise one per point.
    nibs: Vec<Nib>,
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
            contour_ends: Vec::new(),
            nibs: Vec::new(),
            brush: None,
            link: None,
            legacy_revealed: false,
            outline: Default::default(),
        }
    }

    pub(super) fn with_nib(mut self, nib: Option<Nib>) -> Self {
        if self.kind != Kind::Arrow {
            self.nibs.extend(nib);
        }
        self
    }

    #[cfg(any(target_os = "ios", test))]
    pub(in crate::ui) fn correct(&mut self, nib: Nib) {
        if nib.index.is_some()
            && let Some(i) = self.nibs.iter().rposition(|old| old.index == nib.index)
        {
            self.nibs[i] = if self.brush == Some(Brush::Fountain) && i > 0 {
                nib.fountain(self.points[i - 1], self.points[i])
            } else {
                nib
            };
            self.outline.get_mut().take();
        }
    }

    #[cfg(test)]
    pub(in crate::ui) fn extend(&mut self, to: Position, zoom: f64, last: bool) {
        self.extend_scaled(to, (zoom, zoom), last, None);
    }

    /// Adds a point, unless it is too close on the screen to tell apart.
    /// A unit is `scale` pixels wide and high.
    pub(in crate::ui) fn extend_scaled(
        &mut self,
        to: Position,
        scale: (f64, f64),
        last: bool,
        nib: Option<Nib>,
    ) {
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
        if let Some(mut previous) = self.nibs.last().copied() {
            // At lift-off UIKit reports zero force. Keep the last contact width.
            previous.index = None;
            self.nibs.push(nib.unwrap_or(previous));
        }
        self.outline.get_mut().take();
    }

    pub(in crate::ui) fn endpoints(&self) -> (Position, Position) {
        (self.points[0], *self.points.last().unwrap())
    }

    /// Transform the geometry while keeping line weight in board units.
    pub(in crate::ui) fn mapped(&self, transform: impl Fn(Position) -> Position) -> Self {
        Self {
            points: self.points.iter().copied().map(transform).collect(),
            contour_ends: self.contour_ends.clone(),
            nibs: self.nibs.clone(),
            brush: self.brush,
            link: self.link.clone(),
            legacy_revealed: self.legacy_revealed,
            outline: Default::default(),
            kind: self.kind,
            color: self.color,
            width: self.width,
        }
    }

    /// Like `mapped`, for a place that the stroke then stays in.
    pub(in crate::ui) fn moved(&self, transform: impl Fn(Position) -> Position) -> Self {
        // Cut edges can be much closer together than pen samples. The
        // contour encoder takes care of rounding them when writing.
        if self.is_cut() {
            let limit = SAFE_INTEGER as f64;
            return self.mapped(|point| {
                let (x, y) = transform(point);
                (x.clamp(-limit, limit), y.clamp(-limit, limit))
            });
        }
        self.mapped(|point| sample(transform(point)))
    }

    pub(in crate::ui) fn complete(&self) -> bool {
        self.is_cut()
            || self.kind != Kind::Arrow
            || (self.points.len() == 2 && self.points[0] != self.points[1])
    }

    /// Keep the sampled prefix stable as the stroke grows. Only a change
    /// in stride resamples the whole preview. Always include the live tip.
    pub(in crate::ui) fn preview(&self, id: &str) -> Arc<LiveStroke> {
        let last = self.points.len() - 1;
        let stride = last
            .div_ceil(LiveStroke::MAX_POINTS - 1)
            .next_power_of_two();
        let indices = (0..last).step_by(stride).chain(std::iter::once(last));
        Arc::new(LiveStroke {
            id: id.into(),
            kind: self.kind,
            color: self.color,
            width: self.width,
            points: indices.clone().map(|i| self.points[i]).collect(),
            nibs: if self.nibs.is_empty() {
                Vec::new()
            } else {
                indices
                    .map(|i| [self.nibs[i].size, self.nibs[i].degrees])
                    .collect()
            },
        })
    }

    pub(in crate::ui) fn from_preview(stroke: &LiveStroke) -> Self {
        Self {
            kind: stroke.kind,
            color: stroke.color,
            width: stroke.width,
            points: stroke.points.clone(),
            contour_ends: Vec::new(),
            nibs: stroke
                .nibs
                .iter()
                .map(|&[size, degrees]| Nib {
                    size,
                    degrees,
                    index: None,
                })
                .collect(),
            brush: None,
            link: None,
            legacy_revealed: false,
            outline: Default::default(),
        }
    }

    // SVG-style point pairs keep long strokes compact even in pretty-printed
    // JSON and avoid allocating two JSON values per sample in every undo step.
    fn encode(samples: impl Iterator<Item = Position>) -> String {
        let mut points = String::new();
        for (x, y) in samples {
            if !points.is_empty() {
                points.push(' ');
            }
            write!(points, "{x},{y}").unwrap();
        }
        points
    }

    fn encode_contour(ring: &[Position]) -> String {
        // The clipped vertices come from floating-point intersections.
        // Retain subpixel precision even in a pin's normalized coordinates.
        let round = |v: f64| (v * 1_000_000.).round() / 1_000_000. + 0.;
        Self::encode(ring.iter().map(|&(x, y)| (round(x), round(y))))
    }

    pub(in crate::ui) fn write(&self, id: &str) -> Value {
        let mut value = json!({
            "id": id, "kind": self.kind,
            "color": format!("#{:06x}", self.color), "width": self.width
        });
        if let Some(brush) = self.brush {
            value["brush"] = json!(brush);
        }
        if let Some(link) = &self.link {
            value["inkLink"] = json!(link);
        }
        if self.is_cut() {
            self.write_cut(&mut value);
            return value;
        }
        value["version"] = json!(1);
        value["points"] = Value::String(Self::encode(self.points.iter().copied()));
        if !self.nibs.is_empty() {
            value["nibs"] = Value::String(Nib::encode(&self.nibs));
        }
        value
    }

    /// Retain the stroke ID, anchor and any metadata from other readers.
    /// Older readers leave version two intact instead of filling the gap.
    pub(in crate::ui) fn write_cut(&self, value: &mut Value) {
        let fields = value.as_object_mut().unwrap();
        fields.remove("points");
        fields.remove("nibs");
        fields.insert("version".into(), json!(2));
        fields.insert(
            "contours".into(),
            Value::Array(
                self.contours()
                    .map(|ring| Value::String(Self::encode_contour(ring)))
                    .collect(),
            ),
        );
    }

    pub(in crate::ui) fn read(value: &Value) -> Option<Self> {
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
        let mut points = Vec::new();
        let mut contour_ends = Vec::new();
        let mut append = |path: &Value| {
            let start = points.len();
            for pair in path.as_str()?.split_ascii_whitespace() {
                let (x, y) = pair.split_once(',')?;
                points.push((coordinate(x)?, coordinate(y)?));
            }
            Some((start, points.len()))
        };
        match value["version"].as_u64()? {
            1 => {
                append(&value["points"])?;
            }
            2 => {
                for path in value["contours"].as_array()? {
                    let (start, end) = append(path)?;
                    if end - start < 3 {
                        return None;
                    }
                    contour_ends.push(end);
                }
            }
            _ => return None,
        }
        // Version-one readers still have a complete centerline and width.
        // A bad optional profile should not make otherwise valid ink vanish.
        let nibs = value["nibs"]
            .as_str()
            .filter(|_| kind != Kind::Arrow && contour_ends.is_empty())
            .and_then(|data| Nib::decode(data, points.len()))
            .unwrap_or_default();
        let mark = Self {
            kind,
            color: u32::from_str_radix(color, 16).ok()?,
            width,
            points,
            contour_ends,
            nibs,
            brush: Brush::deserialize(&value["brush"]).ok(),
            link: Link::deserialize(&value["inkLink"]).ok(),
            legacy_revealed: value["tapeRevealed"] == true,
            outline: Default::default(),
        };
        (!mark.points.is_empty() && mark.complete()).then_some(mark)
    }

    fn nib_kind(&self) -> Kind {
        if self.brush == Some(Brush::Marker) {
            Kind::Highlighter
        } else {
            self.kind
        }
    }

    fn opacity(&self) -> u32 {
        if self.legacy_revealed {
            0x1a
        } else if self.kind == Kind::Highlighter {
            0x66
        } else if self.brush == Some(Brush::Pencil) {
            0x84
        } else {
            0xff
        }
    }

    fn arrowhead(&self) -> Option<[Position; 3]> {
        if self.is_cut() || self.kind != Kind::Arrow || !self.complete() {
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

    /// Smooth small steps in the input before zoom magnifies them. Keep one
    /// position per sample so pressure and rotation stay with the pen.
    fn centerline(&self) -> impl Iterator<Item = Position> + '_ {
        let points = &self.points;
        points.iter().enumerate().map(|(i, &p)| {
            if i == 0 || i + 1 == points.len() {
                return p;
            }
            let (a, b) = (points[i - 1], points[i + 1]);
            if (p.0 - a.0) * (b.0 - p.0) + (p.1 - a.1) * (b.1 - p.1) <= 0. {
                return p;
            }
            // A seven-point binomial filter, applied only across the stroke.
            // Uneven pointer speed shouldn't slide samples along a line.
            let (mut dx, mut dy) = (0., 0.);
            for (step, weight) in [(1, 15. / 32.), (2, 6. / 32.), (3, 1. / 32.)] {
                if i < step || i + step >= points.len() {
                    break;
                }
                let (x, y) = offset_from(p, points[i - step], points[i + step]);
                dx += x * weight;
                dy += y * weight;
            }
            // Fade out at larger bends. Bound the shift to a fifth of the
            // local width, regardless of spacing or the current zoom.
            let limit = (self.radius(i) * 0.4).powi(2);
            let weight = limit / (dx * dx + dy * dy).max(limit);
            (p.0 - dx * weight, p.1 - dy * weight)
        })
    }

    /// A diagram needs only the validated stroke, without edit metadata.
    pub(in crate::ui) fn write_svg(&self, out: &mut String) {
        let opacity = f64::from(self.opacity()) / 255.;
        let color = self.color;
        if self.is_cut() {
            write!(
                out,
                r##"<path fill="#{color:06x}" fill-rule="evenodd" opacity="{opacity}" d=""##
            )
            .unwrap();
            for ring in self.contours() {
                write!(out, "M{}Z", Self::encode_contour(ring)).unwrap();
            }
            out.push_str("\"/>");
            return;
        }
        let width = self.width;
        let (x, y) = self.points[0];
        write!(out, r##"<path stroke="#{color:06x}" stroke-width="{width}" opacity="{opacity}" stroke-linecap="round" stroke-linejoin="round" fill="none" d="M{x},{y} L{x},{y}"##).unwrap();
        for (x, y) in self.centerline().skip(1) {
            write!(out, " {x},{y}").unwrap();
        }
        if let Some([(a, b), (c, d), (e, f)]) = self.arrowhead() {
            write!(out, " M{a},{b} L{c},{d} {e},{f}").unwrap();
        }
        out.push_str("\"/>");
    }

    #[cfg(target_os = "macos")]
    pub(in crate::ui) fn web_path(&self) -> Value {
        let alpha = f64::from(self.opacity()) / 255.;
        if self.is_cut() {
            return json!({"color": self.color, "alpha": alpha, "contours": self.contours().collect::<Vec<_>>()});
        }
        json!({
            "color": self.color, "alpha": alpha,
            "width": self.width, "points": self.centerline().collect::<Vec<_>>(), "head": self.arrowhead()
        })
    }

    // Maximum distance from a sample to any part of the rendered stroke,
    // including the arrowhead and rounded cap.
    pub(in crate::ui) fn reach(&self) -> f64 {
        if self.is_cut() {
            0.
        } else if self.kind == Kind::Arrow {
            self.width * 6.
        } else {
            self.width
                * 0.5
                * self
                    .nibs
                    .iter()
                    .map(|n| n.scale())
                    .reduce(f64::max)
                    .unwrap_or(1.)
        }
    }

    fn radius(&self, index: usize) -> f64 {
        self.width * 0.5 * self.nibs.get(index).map_or(1., |n| n.scale())
    }

    pub(in crate::ui) fn bounds(&self) -> Rect {
        if self.is_cut() {
            return self
                .points
                .iter()
                .map(|&p| Rect::around(p, 0.))
                .reduce(Rect::union)
                .unwrap();
        }
        let bounds = self
            .points
            .iter()
            .copied()
            .chain(self.arrowhead().into_iter().flatten())
            .enumerate()
            .map(|(i, point)| Rect::around(point, self.radius(i)))
            .reduce(Rect::union)
            .unwrap();
        // A wide Pencil sample can move towards a narrower neighbor. Keep
        // both the original samples and the full rendered tip in the bounds.
        if self.nibs.is_empty() {
            return bounds;
        }
        self.centerline()
            .enumerate()
            .fold(bounds, |bounds, (i, p)| {
                bounds.union(Rect::around(p, self.radius(i)))
            })
    }

    pub(in crate::ui) fn hit(&self, from: Position, to: Position, radius: f64) -> bool {
        if self.is_cut() {
            return self.hit_contours(from, to, radius);
        }
        if self.points.len() == 1 {
            return distance_to(self.points[0], from, to) <= radius + self.radius(0);
        }
        let mut previous = self.points[0];
        self.centerline().skip(1).enumerate().any(|(i, point)| {
            let reach = radius + self.radius(i).max(self.radius(i + 1));
            let hit = near_segment(from, to, previous, point, reach);
            previous = point;
            hit
        }) || self.arrowhead().is_some_and(|head| {
            head.windows(2)
                .any(|p| near_segment(from, to, p[0], p[1], radius + self.width / 2.))
        })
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
        self.paint_ink(
            view,
            origin,
            window,
            (self.width * view.zoom) as f32,
            self.opacity(),
        );
    }

    fn paint_ink(
        &self,
        view: CanvasViewport,
        origin: Point<Pixels>,
        window: &mut Window,
        width: f32,
        alpha: u32,
    ) {
        let screen = |(x, y): Position| {
            origin
                + point(
                    px(display((x - view.x) * view.zoom)),
                    px(display((y - view.y) * view.zoom)),
                )
        };
        if self.brush == Some(Brush::Pencil) && !self.is_cut() {
            self.grain(width, screen, window);
        }
        let ink = rgba(self.color << 8 | alpha);
        let start = screen(self.points[0]);
        if self.points.len() == 1 && self.nibs.is_empty() {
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
        let path = if self.is_cut() {
            let mut path = PathBuilder::fill();
            for ring in self.contours() {
                path.move_to(screen(ring[0]));
                for &p in &ring[1..] {
                    path.line_to(screen(p));
                }
                path.close();
            }
            path
        } else if self.nibs.is_empty() {
            PathBuilder::from(self.uniform_path(width, screen)).with_style(PathStyle::Stroke(
                StrokeOptions {
                    line_width: width,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Default::default()
                },
            ))
        } else {
            let samples = self.centerline().map(screen).zip(self.nibs.iter().copied());
            PathBuilder::from(nib::outline(self.nib_kind(), width, samples)).with_style(
                PathStyle::Fill(FillOptions {
                    fill_rule: FillRule::NonZero,
                }),
            )
        };
        if let Ok(path) = path.build() {
            self.outline.replace(Some((view, origin, path.clone())));
            window.paint_path(path, ink);
        }
    }

    fn uniform_path(&self, width: f32, screen: impl Fn(Position) -> Point<Pixels>) -> InkPath {
        let mut path = lyon_path::Path::builder().with_svg();
        path.move_to(screen(self.points[0]).into());
        rounded_line(&mut path, self.centerline().map(&screen), width);
        if let Some([left, tip, right]) = self.arrowhead() {
            path.move_to(screen(left).into());
            path.line_to(screen(tip).into());
            path.line_to(screen(right).into());
        }
        path
    }
}

/// Join samples with tangent-continuous quadratics. On sparse corners
/// limit the rounding so the stroke stays under the pen and eraser.
pub(super) fn rounded_line(
    path: &mut InkPath,
    mut points: impl Iterator<Item = Point<Pixels>>,
    width: f32,
) {
    let (Some(mut previous), Some(mut center)) = (points.next(), points.next()) else {
        return;
    };
    for next in points {
        let toward = |p: Point<Pixels>| {
            let delta = p - center;
            center + delta * (width / delta.magnitude() as f32).min(0.5)
        };
        path.line_to(toward(previous).into());
        path.quadratic_bezier_to(center.into(), toward(next).into());
        previous = center;
        center = next;
    }
    path.line_to(center.into());
}

fn offset_from(p: Position, a: Position, b: Position) -> Position {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (x, y) = (p.0 - a.0, p.1 - a.1);
    let t = ((x * dx + y * dy) / (dx * dx + dy * dy).max(f64::EPSILON)).clamp(0., 1.);
    (x - t * dx, y - t * dy)
}

fn distance_to(p: Position, a: Position, b: Position) -> f64 {
    let (x, y) = offset_from(p, a, b);
    x.hypot(y)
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
    fn zooming_a_pixel_stepped_diagonal_smooths_the_line_without_changing_saved_samples() {
        // A two-pixel pen at 25% zoom. At 200%, each input pixel spans eight pixels.
        let mut pen = Mark::new(Kind::Pen, 0, 8., (0., 0.));
        for i in 1..=16 {
            pen.extend((8. * i as f64, 4. * f64::from((i + 1) / 2)), 0.25, false);
        }
        let saved = pen.write("line");
        let restored = Mark::read(&saved).unwrap();
        let line: Vec<_> = restored.centerline().collect();
        assert_eq!(line.len(), pen.points.len());
        assert_eq!((line[0], line[16]), pen.endpoints());
        let steps = |points: &[Position]| {
            points
                .windows(3)
                .map(|p| distance_to(p[1], p[0], p[2]))
                .sum::<f64>()
        };
        assert!(steps(&line) < steps(&pen.points) * 0.15);
        assert_eq!(restored.write("line"), saved);
        assert_eq!(restored.preview("line").points, pen.points);
    }

    #[test]
    fn smoothing_preserves_corners_reversals_and_unevenly_spaced_straight_lines() {
        let mut pen = Mark::new(Kind::Pen, 0, 4., (0., 0.));
        for p in [(2., 0.), (30., 0.), (34., 0.), (50., 0.)] {
            pen.extend(p, 1., true);
        }
        assert!(pen.centerline().eq(pen.points.iter().copied()));
        for p in [(50., 20.), (50., 10.)] {
            pen.extend(p, 1., true);
        }
        assert_eq!(pen.centerline().nth(4), Some((50., 0.)));
        assert_eq!(pen.centerline().nth(5), Some((50., 20.)));
        assert!(pen.hit((50., 20.), (50., 20.), 0.));
    }

    #[test]
    fn long_previews_keep_their_prefix_tip_and_pressure_without_changing_saved_ink() {
        let nib = Nib::new(Kind::Pen, Some(0.5), 0., 0., None);
        let mut mark = Mark::new(Kind::Pen, 0x55bbff, 2.5, (0., 0.)).with_nib(Some(nib));
        for i in 1..=600 {
            mark.extend((i as f64, 0.), 1., true);
        }
        let first = mark.preview("p");
        let tip = Nib::new(Kind::Pen, Some(1.), 0., 0., None);
        mark.extend_scaled((601., 0.), (1., 1.), true, Some(tip));
        let next = mark.preview("p");
        assert!(next.points.len() <= LiveStroke::MAX_POINTS);
        assert!(next.points.starts_with(&first.points));
        assert!(next.nibs.starts_with(&first.nibs));
        assert_eq!(next.points.len(), next.nibs.len());
        let shown = Mark::from_preview(&next);
        assert_eq!(shown.endpoints(), mark.endpoints());
        assert_eq!(shown.nibs.last(), Some(&tip));
        assert_eq!(Mark::read(&shown.write("p")).unwrap().preview("p"), next);
        assert_eq!(Mark::read(&mark.write("p")).unwrap().points.len(), 602);
    }

    #[test]
    fn pencil_pressure_survives_projection_and_bad_profiles_fall_back_to_plain_ink() {
        let nib = |p| Nib::new(Kind::Pen, Some(p), 0., 0., None);
        let mut pen = Mark::new(Kind::Pen, 0, 10., (0., 0.)).with_nib(Some(nib(0.)));
        assert!(!pen.hit((0., 4.), (0., 4.), 0.));
        pen.extend_scaled((20., 0.), (1., 1.), false, Some(nib(1.)));
        pen.extend((30., 0.), 1., true);
        assert!(pen.hit((30., 7.), (30., 7.), 0.));
        assert_eq!(pen.nibs[1], pen.nibs[2]);
        let mut value = pen.moved(|(x, y)| (x + 5., y)).write("p");
        let restored = Mark::read(&value).unwrap();
        assert_eq!(restored.nibs, pen.nibs);
        assert_eq!(restored.endpoints().0, (5., 0.));
        assert_eq!(restored.reach(), 8.);
        for invalid in ["", "ffff", "000000000000", "ff00ff00ff00", "💡💡💡"] {
            value["nibs"] = json!(invalid);
            assert!(Mark::read(&value).unwrap().nibs.is_empty());
        }
        assert!(
            Mark::new(Kind::Pen, 0, 2., (0., 0.))
                .write("p")
                .get("nibs")
                .is_none()
        );
    }

    #[test]
    fn pencil_roll_rotates_the_marker_without_affecting_arrows() {
        let nib = |angle| {
            Nib::new(
                Kind::Highlighter,
                None,
                angle,
                std::f32::consts::FRAC_PI_2,
                None,
            )
        };
        let mut highlighter =
            Mark::new(Kind::Highlighter, 0, 18., (0., 0.)).with_nib(Some(nib(0.)));
        highlighter.extend_scaled(
            (20., 0.),
            (1., 1.),
            false,
            Some(nib(-std::f32::consts::FRAC_PI_2)),
        );
        let value = highlighter.write("h");
        assert_eq!(value["nibs"], "6400645a");
        assert_eq!(Mark::read(&value).unwrap().nibs, highlighter.nibs);
        let mut arrow = Mark::new(Kind::Arrow, 0, 2., (0., 0.)).with_nib(Some(nib(0.)));
        arrow.extend((30., 30.), 1., true);
        assert!(arrow.write("a").get("nibs").is_none());
    }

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
