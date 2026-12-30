use super::{Kind, Mark, Position};
use crate::ui::ink::{Edit, Link};
use serde_json::Value;

pub(super) fn contains(points: &[Position], (x, y): Position) -> bool {
    let mut inside = false;
    let mut a = *points.last().unwrap();
    for &b in points {
        if (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        a = b;
    }
    inside
}

impl Mark {
    pub(in crate::ui::ink) fn same_stamp(&self, other: &Self) -> bool {
        self.points == other.points && self.contour_ends == other.contour_ends
    }

    pub(in crate::ui::ink) fn read_stamp(stored: &str) -> Option<Mark> {
        let mut mark = Self::read(&serde_json::from_str(stored).ok()?)?;
        if !mark.is_cut()
            || mark
                .points
                .iter()
                .any(|(x, y)| x.abs() > 51. || y.abs() > 51.)
        {
            return None;
        }
        mark.brush = None;
        mark.link = None;
        mark.legacy_revealed = false;
        mark.kind = Kind::Pen;
        Some(mark)
    }

    pub(in crate::ui) fn extents(&self) -> (Position, Position) {
        let p = self.points[0];
        self.points
            .iter()
            .fold((p, p), |((x, y), (r, b)), &(u, v)| {
                ((x.min(u), y.min(v)), (r.max(u), b.max(v)))
            })
    }

    pub(in crate::ui) fn color(&self) -> u32 {
        self.color
    }
    pub(in crate::ui) fn link(&self) -> Option<&Link> {
        self.link.as_ref()
    }
    pub(in crate::ui) fn enclosed_by(&self, path: &Self) -> bool {
        // A distant loop should not select a long stroke crossing through
        // it. Test samples along the ink, including the two endpoints.
        let stride = (self.points.len() / 64).max(1);
        self.points
            .iter()
            .step_by(stride)
            .chain(self.points.last())
            .all(|&p| contains(&path.points, p))
    }

    pub(in crate::ui::ink) fn closed_outline(&self) -> bool {
        let (a, b) = self.endpoints();
        !self.is_cut() && self.points.len() >= 4 && (a.0 - b.0).hypot(a.1 - b.1) <= self.width * 2.
    }

    pub(in crate::ui) fn can_fill(&self, at: Position) -> bool {
        self.closed_outline() && contains(&self.points, at)
    }

    // Filled shapes repeat the first vertex. Eraser fragments and stencils
    // have implicit contour closure and must retain their individual rings.
    pub(in crate::ui::ink) fn filled_shape(&self) -> bool {
        self.contour_ends.len() == 1
            && self.points.len() >= 4
            && self.points.first() == self.points.last()
    }

    pub(super) fn fill(&mut self) {
        let start = self.points[0];
        if self.points.last() != Some(&start) {
            self.points.push(start);
        }
        self.contour_ends = vec![self.points.len()];
        self.nibs.clear();
        self.brush = None;
        self.kind = Kind::Pen;
        self.outline.get_mut().take();
    }

    pub(in crate::ui) fn edited(&self, edit: &Edit, center: Position, zoom: f64) -> Self {
        let mut mark = self.clone();
        let (cx, cy) = center;
        match edit {
            Edit::Move(dx, dy) => mark = self.moved(|(x, y)| (x + dx, y + dy)),
            Edit::Duplicate => mark = self.moved(|(x, y)| (x + 14. / zoom, y + 14. / zoom)),
            Edit::Rotate => {
                mark = self.moved(|(x, y)| (cx - (y - cy), cy + (x - cx)));
                for nib in &mut mark.nibs {
                    nib.degrees = ((u16::from(nib.degrees) + 90) % 180) as u8;
                }
            }
            Edit::Resize(scale) => {
                mark = self.moved(|(x, y)| (cx + (x - cx) * scale, cy + (y - cy) * scale));
                mark.width = (mark.width * scale).clamp(0.1, 4_000_000.);
            }
            Edit::Recolor(color) => mark.color = *color,
            Edit::Link(link) => mark.link.clone_from(link),
            Edit::Fill(color) => {
                mark.fill();
                if let Some(color) = color {
                    mark.color = *color;
                }
            }
            Edit::Outline => {
                mark.contour_ends.clear();
                mark.outline.get_mut().take();
            }
            Edit::Delete => unreachable!(),
        }
        mark
    }

    /// Keep extension data, the anchor and the original ID, also when a
    /// drawing is moved or recolored after being partly erased.
    pub(in crate::ui) fn replace(&self, value: &mut Value, id: &str) {
        let fields = value.as_object_mut().unwrap();
        for key in ["points", "contours", "nibs", "inkLink", "brush"] {
            fields.remove(key);
        }
        fields.extend(self.write(id).as_object().unwrap().clone());
    }
}
