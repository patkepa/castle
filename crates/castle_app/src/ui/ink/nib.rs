//! A Pencil pen has a round pressure-sensitive tip. The highlighter has a
//! chisel tip whose long axis follows the azimuth plus barrel roll.
use super::{
    Kind,
    mark::{InkPath, rounded_line},
};
use gpui::{Pixels, Point, point, px};
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) struct Nib {
    // Percentage of the selected width and orientation modulo half a turn.
    pub(super) size: u8,
    pub(super) degrees: u8,
    // Only meaningful while UIKit can still correct this sample.
    pub(super) index: Option<usize>,
}

impl Nib {
    #[cfg(any(target_os = "ios", test))]
    pub(super) fn new(
        kind: Kind,
        force: Option<f32>,
        angle: f32,
        altitude: f32,
        index: Option<usize>,
    ) -> Self {
        let (size, degrees) = match kind {
            Kind::Highlighter => (100. + 25. * altitude.cos().abs(), angle.to_degrees()),
            Kind::Pen => (
                force.map_or(100., |p| 45. + 115. * p.clamp(0., 1.).sqrt()),
                0.,
            ),
            Kind::Arrow => (100., 0.),
        };
        Self {
            size: (size.round() as u8).clamp(45, 160),
            degrees: degrees.round().rem_euclid(180.) as u8,
            index,
        }
    }

    pub(super) fn scale(self) -> f64 {
        f64::from(self.size) / 100.
    }

    pub(super) fn encode(nibs: &[Self]) -> String {
        let mut data = String::with_capacity(nibs.len() * 4);
        for nib in nibs {
            write!(data, "{:02x}{:02x}", nib.size, nib.degrees).unwrap();
        }
        data
    }

    pub(super) fn decode(data: &str, count: usize) -> Option<Vec<Self>> {
        if data.len() != count.checked_mul(4)? || !data.is_ascii() {
            return None;
        }
        (0..data.len())
            .step_by(4)
            .map(|i| {
                let size = u8::from_str_radix(&data[i..i + 2], 16).ok()?;
                let degrees = u8::from_str_radix(&data[i + 2..i + 4], 16).ok()?;
                ((45..=160).contains(&size) && degrees < 180).then_some(Self {
                    size,
                    degrees,
                    index: None,
                })
            })
            .collect()
    }
}

// Fill both edges and the tips with the same winding in one path so
// overlapping parts of a highlighter stroke stay translucent.
pub(super) fn outline(
    kind: Kind,
    width: f32,
    samples: impl Iterator<Item = (Point<Pixels>, Nib)>,
) -> InkPath {
    let mut path = lyon_path::Path::builder().with_svg();
    let mut samples = samples
        .map(|(center, nib)| (center, Tip::new(kind, width, nib)))
        .peekable();
    let mut incoming: Option<Segment> = None;
    let mut edges = Vec::new();
    while let Some((center, tip)) = samples.next() {
        let outgoing = samples
            .peek()
            .and_then(|(next, other)| Segment::new(*next - center, &tip, other));
        if let (Some(a), Some(b)) = (&incoming, &outgoing)
            && a.smooth_join(b)
        {
            // Bisect the turn independently of the speed on either side.
            let edge = tip.edge(a.normal + b.normal);
            edges.push((center - edge, center + edge));
        } else {
            // End the strip at sharp turns instead of folding it over
            // itself. One tip rounds the join and also handles single taps.
            if let Some(a) = incoming {
                edges.push((center - a.end, center + a.end));
                path.move_to(edges[0].0.into());
                rounded_line(&mut path, edges.iter().map(|e| e.0), width);
                path.line_to((center + a.end).into());
                rounded_line(&mut path, edges.iter().rev().map(|e| e.1), width);
                path.close();
                edges.clear();
            }
            tip.stamp(&mut path, center);
            if let Some(b) = &outgoing {
                edges.push((center - b.start, center + b.start));
            }
        }
        incoming = outgoing;
    }
    path
}

fn dot(a: Point<Pixels>, b: Point<Pixels>) -> f32 {
    f32::from(a.x) * f32::from(b.x) + f32::from(a.y) * f32::from(b.y)
}

struct Segment {
    normal: Point<Pixels>,
    max_shift: f64,
    start: Point<Pixels>,
    end: Point<Pixels>,
}

impl Segment {
    fn new(delta: Point<Pixels>, from: &Tip, to: &Tip) -> Option<Self> {
        let length = delta.magnitude();
        if length == 0. {
            return None;
        }
        let normal = point(-delta.y, delta.x) * (1. / length as f32);
        let mut segment = Self {
            normal,
            max_shift: length,
            start: from.edge(normal),
            end: to.edge(normal),
        };
        // A sudden change in pressure or roll can cross the two edges.
        // Stamp both tips and bridge only their inscribed circles.
        if (segment.end - segment.start).magnitude() >= length {
            segment.max_shift = 0.;
            segment.start = normal * from.1.magnitude() as f32;
            segment.end = normal * to.1.magnitude() as f32;
        }
        Some(segment)
    }

    fn smooth_join(&self, next: &Self) -> bool {
        // A tight bend can make the inside edge double back on itself.
        dot(self.normal, next.normal) > 0.5
            && (next.start - self.end).magnitude() < self.max_shift.min(next.max_shift)
    }
}

struct Tip(Point<Pixels>, Point<Pixels>);

impl Tip {
    fn new(kind: Kind, width: f32, nib: Nib) -> Self {
        let radius = width * nib.scale() as f32 * 0.5;
        let (sin, cos) = f32::from(nib.degrees).to_radians().sin_cos();
        let minor = if kind == Kind::Highlighter {
            radius * 0.32
        } else {
            radius
        };
        let a = point(px(radius * cos), px(radius * sin));
        let b = point(px(-minor * sin), px(minor * cos));
        Self(a, b)
    }

    fn stamp(&self, path: &mut InkPath, center: Point<Pixels>) {
        let Self(a, b) = *self;
        // Four quarter ellipses.
        path.move_to((center + a).into());
        let (opposite_a, opposite_b) = (a * -1., b * -1.);
        for (u, v) in [
            (a, b),
            (b, opposite_a),
            (opposite_a, opposite_b),
            (opposite_b, a),
        ] {
            path.cubic_bezier_to(
                (center + u + v * 0.5522848).into(),
                (center + v + u * 0.5522848).into(),
                (center + v).into(),
            );
        }
        path.close();
    }

    /// Point on the rotated ellipse furthest along the segment normal.
    fn edge(&self, normal: Point<Pixels>) -> Point<Pixels> {
        let (x, y) = (dot(normal, self.0), dot(normal, self.1));
        let length = x.hypot(y).max(f32::EPSILON);
        self.0 * (x / length) + self.1 * (y / length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pencil_smooths_gentle_bends_but_caps_reversals_and_sudden_pressure_changes() {
        let tip = |force| {
            Tip::new(
                Kind::Pen,
                20.,
                Nib::new(Kind::Pen, Some(force), 0., 0., None),
            )
        };
        let light = tip(0.);
        let segment = |x, y, end: &Tip| Segment::new(point(px(x), px(y)), &light, end).unwrap();
        let incoming = segment(8., 0., &light);
        assert!(incoming.smooth_join(&segment(10., 4., &light)));
        assert!(!incoming.smooth_join(&segment(-8., 0., &light)));
        assert!(!incoming.smooth_join(&segment(3., 0., &tip(1.))));
        assert!(Segment::new(Point::default(), &light, &light).is_none());
    }

    #[test]
    fn rolling_a_chisel_in_place_keeps_the_join_inside_both_tips() {
        let chisel = |angle| {
            Tip::new(
                Kind::Highlighter,
                40.,
                Nib::new(Kind::Highlighter, None, angle, 0., None),
            )
        };
        let a = chisel(0.);
        let b = chisel(1.);
        let join = Segment::new(point(px(2.), px(0.)), &a, &b).unwrap();
        assert_eq!(join.start.x, px(0.));
        assert_eq!(join.end.x, px(0.));
        assert!(join.start.y > px(0.) && join.end.y > px(0.));
        assert!(!join.smooth_join(&join));
    }
}
