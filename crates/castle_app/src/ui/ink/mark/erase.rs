//! A partial eraser subtracts a swept disk from the actual ink. Keeping the
//! remaining contours together preserves the stroke's ID and opacity, even
//! for holes in broad highlights and disconnected pieces of an arrow.
use super::{Mark, Position, near_segment, nib};
use crate::ui::ink::Eraser;
use gpui::{point, px};
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::{relate::FloatRelate, single::SingleFloatOverlay},
    mesh::float::{
        stroke::offset::StrokeOffset,
        style::{LineCap, LineJoin, StrokeStyle},
    },
};
use lyon_path::{Event, iterator::PathIterator};
use std::{cell::RefCell, f64::consts::PI};

pub(in crate::ui) enum Erasure {
    Miss,
    All,
    Cut(Mark),
}

type Rings = Vec<Vec<[f64; 2]>>;

/// Two semicircles joined by the sides of the sweep. The same construction
/// works for a single tap and for motion between distant pointer events.
fn sweep(a: Position, b: Position, radius: f64) -> Vec<[f64; 2]> {
    let angle = (b.1 - a.1).atan2(b.0 - a.0) + PI / 2.;
    let mut ring = Vec::with_capacity(50);
    for (i, (x, y)) in [a, b].into_iter().enumerate() {
        for step in 0..=24 {
            let (sin, cos) = (angle + PI * (i as f64 + f64::from(step) / 24.)).sin_cos();
            ring.push([x + radius * cos, y + radius * sin]);
        }
    }
    ring
}

impl Mark {
    pub(super) fn is_cut(&self) -> bool {
        !self.contour_ends.is_empty()
    }

    pub(super) fn contours(&self) -> impl Iterator<Item = &[Position]> {
        let mut start = 0;
        self.contour_ends.iter().map(move |&end| {
            let ring = &self.points[start..end];
            start = end;
            ring
        })
    }

    pub(super) fn hit_contours(&self, from: Position, to: Position, radius: f64) -> bool {
        // An entire sweep may be inside the ink, or inside a previously
        // erased hole. Check parity as well as proximity to the edges.
        let mut inside = false;
        for ring in self.contours() {
            let mut a = *ring.last().unwrap();
            for &b in ring {
                if near_segment(a, b, from, to, radius) {
                    return true;
                }
                if (a.1 > from.1) != (b.1 > from.1)
                    && from.0 < (b.0 - a.0) * (from.1 - a.1) / (b.1 - a.1) + a.0
                {
                    inside = !inside;
                }
                a = b;
            }
        }
        inside
    }

    /// Merge the actual outlines so a stamp retains pressure, holes and
    /// disconnected ink. Store just geometry, centered in a 100-unit square.
    pub(in crate::ui::ink) fn stencil(marks: &[Mark]) -> Option<Mark> {
        use i_overlay::float::simplify::SimplifyShape;
        let rings: Rings = marks.iter().flat_map(Self::filled_rings).collect();
        let mut stamp = Self::new(super::Kind::Pen, 0, 1., (0., 0.));
        stamp.points.clear();
        for ring in rings
            .simplify_shape_as::<i64>(FillRule::NonZero)
            .into_iter()
            .flatten()
        {
            if ring.len() < 3 {
                continue;
            }
            stamp.points.extend(ring.into_iter().map(|[x, y]| (x, y)));
            stamp.contour_ends.push(stamp.points.len());
        }
        if stamp.points.is_empty() {
            return None;
        }
        let ((x, y), (r, b)) = stamp.extents();
        let scale = 100. / (r - x).max(b - y);
        Some(stamp.moved(|(u, v)| ((u - (r + x) / 2.) * scale, (v - (y + b) / 2.) * scale)))
    }

    pub(super) fn dot(&mut self, at: Position) {
        let mut rings = self.filled_rings();
        rings.push(sweep(at, at, self.width * 0.75));
        self.points.clear();
        self.contour_ends.clear();
        for ring in rings {
            self.points.extend(ring.into_iter().map(|[x, y]| (x, y)));
            self.contour_ends.push(self.points.len());
        }
    }

    fn filled_rings(&self) -> Rings {
        if self.is_cut() {
            return self
                .contours()
                .map(|ring| ring.iter().map(|&(x, y)| [x, y]).collect())
                .collect();
        }
        let origin = self.points[0];
        if self.points.len() == 1 && self.nibs.is_empty() {
            return vec![sweep(origin, origin, self.width * 0.5)];
        }
        // Reuse the same rounded centerline and pressure/tilt path that GPUI
        // paints. Work near zero to keep precision on distant parts of a board.
        let local = |(x, y): Position| point(px((x - origin.0) as f32), px((y - origin.1) as f32));
        let width = self.width as f32;
        let path = if self.nibs.is_empty() {
            self.uniform_path(width, local)
        } else {
            let samples = self.centerline().map(local).zip(self.nibs.iter().copied());
            nib::outline(self.nib_kind(), width, samples)
        };
        let mut paths = Vec::new();
        for event in path.build().iter().flattened(width * 0.005) {
            let p = match event {
                Event::Begin { at } => {
                    paths.push(Vec::new());
                    at
                }
                Event::Line { to, .. } => to,
                _ => continue,
            };
            paths
                .last_mut()
                .unwrap()
                .push([origin.0 + f64::from(p.x), origin.1 + f64::from(p.y)]);
        }
        if !self.nibs.is_empty() {
            return paths;
        }
        let style = StrokeStyle::new(self.width)
            .line_join(LineJoin::Round(0.13))
            .start_cap(LineCap::Round(0.13))
            .end_cap(LineCap::Round(0.13));
        paths
            .stroke_as::<i64>(style, false)
            .into_iter()
            .flatten()
            .collect()
    }

    pub(in crate::ui) fn erase(&self, from: Position, to: Position, eraser: Eraser) -> Erasure {
        if !self.hit(from, to, eraser.radius) {
            return Erasure::Miss;
        }
        if !eraser.partial {
            return Erasure::All;
        }
        let ink = self.filled_rings();
        let tip = sweep(from, to, eraser.radius);
        if !ink.interiors_intersect_as::<i64>(&tip) {
            return Erasure::Miss;
        }
        let pieces = ink.overlay_as::<i64>(&tip, OverlayRule::Difference, FillRule::NonZero);
        let mut points = Vec::new();
        let mut contour_ends = Vec::new();
        for ring in pieces.into_iter().flatten() {
            points.extend(ring.into_iter().map(|[x, y]| (x, y)));
            contour_ends.push(points.len());
        }
        if points.is_empty() {
            return Erasure::All;
        }
        Erasure::Cut(Self {
            kind: self.kind,
            brush: self.brush,
            link: self.link.clone(),
            legacy_revealed: self.legacy_revealed,
            color: self.color,
            width: self.width,
            points,
            contour_ends,
            nibs: Vec::new(),
            outline: RefCell::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::ink::{Kind, Nib};

    fn tip(radius: f64) -> Eraser {
        Eraser {
            radius,
            partial: true,
        }
    }

    fn cut(original: &Mark, from: Position, to: Position, radius: f64) -> Mark {
        let Erasure::Cut(mark) = original.erase(from, to, tip(radius)) else {
            panic!("expected some ink to remain");
        };
        let stored = mark.write("original");
        let read = Mark::read(&stored).unwrap();
        assert_eq!(read.write("original"), stored);
        assert_eq!(read.kind, original.kind);
        assert_eq!(read.color, original.color);
        assert_eq!(read.width, original.width);
        read
    }

    fn touches(mark: &Mark, at: Position) -> bool {
        mark.hit(at, at, 0.)
    }

    #[test]
    fn erasing_between_distant_samples_leaves_a_gap_the_size_of_the_tip() {
        let mut line = Mark::new(Kind::Pen, 0x112233, 4., (-100., 0.));
        line.extend((100., 0.), 1., true);
        let split = cut(&line, (0., -50.), (0., 50.), 8.);
        assert_eq!(split.contours().count(), 2);
        for side in [-1., 1.] {
            assert!(!touches(&split, (side * 7.9, 0.)));
            assert!(touches(&split, (side * 8.1, 0.)));
            assert!(touches(&split, (side * 100., 0.)));
        }
        let again = cut(&split, (40., 0.), (40., 0.), 4.);
        assert!(!touches(&again, (0., 0.)));
        assert!(!touches(&again, (40., 0.)));
        assert!(touches(&again, (25., 0.)));
        assert!(matches!(
            again.erase((-110., 0.), (110., 0.), tip(5.)),
            Erasure::All
        ));
    }

    #[test]
    fn a_small_eraser_punches_a_hole_in_a_wide_highlight_and_a_dot() {
        let dot = Mark::new(Kind::Highlighter, 0xffaa11, 40., (0., 0.));
        let mut highlight = dot.clone();
        highlight.extend((80., 0.), 1., true);
        for original in [dot, highlight] {
            let mark = cut(&original, (0., 0.), (0., 0.), 4.);
            assert!(!touches(&mark, (0., 0.)));
            assert!(touches(&mark, (0., 6.)));
            assert!(touches(&mark, (0., -15.)));
            assert!(matches!(
                mark.erase((0., 0.), (0., 0.), tip(2.)),
                Erasure::Miss
            ));
            let mut svg = String::new();
            mark.write_svg(&mut svg);
            assert!(svg.contains("fill-rule=\"evenodd\""));
            assert!(svg.contains("opacity=\"0.4\""));
        }
    }

    #[test]
    fn a_partial_erase_preserves_arrowheads_and_pencil_tip_shapes() {
        let mut arrow = Mark::new(Kind::Arrow, 0, 6., (0., 0.));
        arrow.extend((100., 0.), 1., true);
        let cut_arrow = cut(&arrow, (50., -10.), (50., 10.), 5.);
        assert!(!touches(&cut_arrow, (50., 0.)));
        assert!(touches(&cut_arrow, (74., 14.)));
        assert!(!touches(&cut_arrow, (20., 14.)));
        let nib = Nib::new(
            Kind::Highlighter,
            None,
            0.,
            std::f32::consts::FRAC_PI_2,
            None,
        );
        let stroke = Mark::new(Kind::Highlighter, 0, 40., (0., 0.)).with_nib(Some(nib));
        let trimmed = cut(&stroke, (0., 0.), (0., 0.), 3.);
        assert!(touches(&trimmed, (12., 0.)));
        assert!(!touches(&trimmed, (0., 12.)));
        assert!(!touches(&trimmed, (0., 0.)));
    }
}
