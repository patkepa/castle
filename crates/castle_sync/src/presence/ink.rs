//! Shared preview geometry for Protobuf presence streams.
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, prost::Enumeration)]
#[serde(rename_all = "lowercase")]
#[repr(i32)]
pub enum InkKind {
    Pen = 1,
    Highlighter = 2,
    Arrow = 3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LiveStroke {
    pub id: String,
    pub kind: InkKind,
    pub color: u32,
    pub width: f64,
    pub points: Vec<(f64, f64)>,
    /// Width percentage and orientation in degrees, or empty for fixed width.
    pub nibs: Vec<[u8; 2]>,
}

impl LiveStroke {
    pub const MAX_POINTS: usize = 512;
    pub const MAX_STROKES: usize = 8;

    pub(crate) fn valid(&self) -> bool {
        let coordinate = |n: f64| n.abs() <= 9_007_199_254_740_991.;
        !self.id.is_empty()
            && self.id.len() <= 256
            && !self.id.contains(char::is_control)
            && self.color <= 0xffffff
            && (0.1..=4_000_000.).contains(&self.width)
            && (1..=Self::MAX_POINTS).contains(&self.points.len())
            && self
                .points
                .iter()
                .all(|&(x, y)| coordinate(x) && coordinate(y))
            && (self.kind != InkKind::Arrow
                || (self.points.len() == 2
                    && self.points[0] != self.points[1]
                    && self.nibs.is_empty()))
            && (self.nibs.is_empty()
                || (self.nibs.len() == self.points.len()
                    && self
                        .nibs
                        .iter()
                        .all(|[size, angle]| (45..=160).contains(size) && *angle < 180)))
    }

    /// Bound a full snapshot even after a reconnect. Two signed coordinates
    /// take at most 18 bytes on the board grid, plus two for the nib. Leave
    /// 8 KiB for the path, stroke IDs, styles and envelope of a 64 KiB view.
    pub fn fits(ink: &[Arc<Self>]) -> bool {
        ink.len() <= Self::MAX_STROKES
            && ink.iter().map(|s| s.points.len()).sum::<usize>() <= 56 * 1024 / 20
    }

    pub(crate) fn hundredths(n: f64) -> Option<i64> {
        let scaled = (n * 100.).round() as i64;
        (scaled as f64 / 100. == n).then_some(scaled)
    }
}
