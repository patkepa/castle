//! Shared preview geometry. Only v1 streams and ordinary RPCs need the
//! original JSON point strings and hexadecimal Pencil profiles.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, Serializer};
use std::{fmt::Write, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, prost::Enumeration)]
#[serde(rename_all = "lowercase")]
#[repr(i32)]
pub enum InkKind {
    Pen = 1,
    Highlighter = 2,
    Arrow = 3,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(try_from = "Legacy")]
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

    /// Keep a snapshot deliverable to a v1 subscriber. Count exactly only
    /// when a conservative upper bound on the old JSON is close to 32 KiB.
    pub fn fits(ink: &[Arc<Self>]) -> bool {
        const LIMIT: usize = 32 * 1024;
        if ink.len() > Self::MAX_STROKES {
            return false;
        }
        let bound = |digits: usize| {
            ink.iter()
                .map(|s| {
                    128 + 2 * s.id.len() + (2 * digits + 2) * s.points.len() + 4 * s.nibs.len()
                })
                .sum::<usize>()
        };
        // Allow for sign, decimal point, leading zeroes and 17 significant
        // digits. For several long, overlapping previews try the usual
        // board grid (at most "-99999.99") before resorting to JSON.
        let fits_coordinate = |n: f64| n == 0. || n.abs() >= 0.001;
        let short = |n: f64| n.abs() < 100_000. && Self::hundredths(n).is_some();
        let all = |fits: fn(f64) -> bool| {
            ink.iter()
                .all(|s| s.points.iter().all(|&(x, y)| fits(x) && fits(y)))
        };
        (bound(23) <= LIMIT && all(fits_coordinate))
            || (bound(9) <= LIMIT && all(short))
            || serde_json::to_vec(ink).is_ok_and(|bytes| bytes.len() <= LIMIT)
    }

    pub(crate) fn hundredths(n: f64) -> Option<i64> {
        let scaled = (n * 100.).round() as i64;
        (scaled as f64 / 100. == n).then_some(scaled)
    }
}

#[derive(Serialize, Deserialize)]
struct Legacy {
    id: String,
    kind: InkKind,
    version: u8,
    color: String,
    width: f64,
    points: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    nibs: String,
}

impl Serialize for LiveStroke {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut points = String::new();
        for &(x, y) in &self.points {
            if !points.is_empty() {
                points.push(' ');
            }
            write!(points, "{x},{y}").unwrap();
        }
        let mut nibs = String::with_capacity(self.nibs.len() * 4);
        for &[size, angle] in &self.nibs {
            write!(nibs, "{size:02x}{angle:02x}").unwrap();
        }
        Legacy {
            version: 1,
            id: self.id.clone(),
            kind: self.kind,
            color: format!("#{:06x}", self.color),
            width: self.width,
            points,
            nibs,
        }
        .serialize(serializer)
    }
}

impl TryFrom<Legacy> for LiveStroke {
    type Error = anyhow::Error;
    fn try_from(raw: Legacy) -> Result<Self> {
        let rgb = raw.color.strip_prefix('#').context("Missing RGB color")?;
        ensure!(
            raw.version == 1 && rgb.len() == 6 && rgb.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid preview"
        );
        let mut points = Vec::new();
        for pair in raw.points.split_ascii_whitespace() {
            ensure!(points.len() < Self::MAX_POINTS, "Too many preview points");
            let (x, y) = pair.split_once(',').context("Invalid preview point")?;
            points.push((x.parse()?, y.parse()?));
        }
        let mut nibs = Vec::new();
        ensure!(
            raw.nibs.is_empty() || (raw.nibs.len() == points.len() * 4 && raw.nibs.is_ascii()),
            "Invalid Pencil profile"
        );
        for i in (0..raw.nibs.len()).step_by(4) {
            nibs.push([
                u8::from_str_radix(&raw.nibs[i..i + 2], 16)?,
                u8::from_str_radix(&raw.nibs[i + 2..i + 4], 16)?,
            ]);
        }
        Ok(Self {
            id: raw.id,
            kind: raw.kind,
            color: u32::from_str_radix(rgb, 16)?,
            width: raw.width,
            points,
            nibs,
        })
    }
}
