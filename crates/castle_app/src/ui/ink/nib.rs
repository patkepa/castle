//! A Pencil pen has a round pressure-sensitive tip. The highlighter has a
//! chisel tip whose long axis follows the azimuth plus barrel roll.
use super::Kind;
use gpui::{FillOptions, FillRule, PathBuilder, PathStyle, Pixels, Point, point, px};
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

// Fill all ellipses and the strips joining them with the same winding in
// one path so overlapping parts of a highlighter stroke stay translucent.
pub(super) fn outline(
    kind: Kind,
    width: f32,
    samples: impl Iterator<Item = (Point<Pixels>, Nib)>,
) -> PathBuilder {
    let mut path = PathBuilder::default().with_style(PathStyle::Fill(FillOptions {
        fill_rule: FillRule::NonZero,
    }));
    let mut previous: Option<(Point<Pixels>, Tip)> = None;
    for (center, nib) in samples {
        let radius = width * nib.scale() as f32 * 0.5;
        let (sin, cos) = f32::from(nib.degrees).to_radians().sin_cos();
        let minor = if kind == Kind::Highlighter {
            radius * 0.32
        } else {
            radius
        };
        let a = point(px(radius * cos), px(radius * sin));
        let b = point(px(-minor * sin), px(minor * cos));
        let tip = Tip(a, b);
        // Four quarter ellipses.
        path.move_to(center + a);
        let (opposite_a, opposite_b) = (a * -1., b * -1.);
        for (u, v) in [
            (a, b),
            (b, opposite_a),
            (opposite_a, opposite_b),
            (opposite_b, a),
        ] {
            path.cubic_bezier_to(
                center + v,
                center + u + v * 0.5522848,
                center + v + u * 0.5522848,
            );
        }
        path.close();
        if let Some((start, old)) = previous {
            let delta = center - start;
            if delta != Point::default() {
                let normal = point(-delta.y, delta.x);
                let from = old.edge(normal);
                let to = tip.edge(normal);
                path.move_to(start - from);
                path.line_to(center - to);
                path.line_to(center + to);
                path.line_to(start + from);
                path.close();
            }
        }
        previous = Some((center, tip));
    }
    path
}

struct Tip(Point<Pixels>, Point<Pixels>);

impl Tip {
    /// Point on the rotated ellipse furthest along the segment normal.
    fn edge(&self, normal: Point<Pixels>) -> Point<Pixels> {
        let dot = |v: Point<Pixels>| {
            f32::from(normal.x) * f32::from(v.x) + f32::from(normal.y) * f32::from(v.y)
        };
        let (x, y) = (dot(self.0), dot(self.1));
        let length = x.hypot(y).max(f32::EPSILON);
        self.0 * (x / length) + self.1 * (y / length)
    }
}
