//! The linear Parameter subset of Live2D motion3 used by the portrait exporter.
use crate::Pose;
use serde::Deserialize;
use std::collections::HashSet;

/// An immutable set of validated, piecewise-linear parameter tracks.
/// Times are in seconds. A constant track may contain a single key.
#[derive(Debug, Deserialize)]
#[serde(try_from = "File")]
pub struct Motion {
    duration: f32,
    looping: bool,
    curves: Vec<Curve>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct File {
    version: u32,
    meta: Meta,
    curves: Vec<Curve>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Meta {
    duration: f32,
    #[serde(default, rename = "Loop")]
    looping: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Curve {
    target: String,
    id: String,
    segments: Vec<f32>,
}

impl TryFrom<File> for Motion {
    type Error = String;
    fn try_from(file: File) -> Result<Self, String> {
        let duration = file.meta.duration;
        if file.version != 3 || !duration.is_finite() || duration <= 0. {
            return Err("expected motion3 version 3 with a positive duration".into());
        }
        let mut ids = HashSet::new();
        for curve in &file.curves {
            let id = &curve.id;
            if curve.target != "Parameter" || id.is_empty() || !ids.insert(id) {
                return Err(format!("expected a unique Parameter track, got {id:?}"));
            }
            let [first, _, rest @ ..] = curve.segments.as_slice() else {
                return Err(format!("missing initial key in {id}"));
            };
            let (keys, tail) = rest.as_chunks::<3>();
            if !tail.is_empty() || keys.iter().any(|k| k[0] != 0.) {
                return Err(format!("expected complete linear segments in {id}"));
            }
            let mut last = *first;
            if !curve.segments.iter().all(|n| n.is_finite()) || !(0.0..=duration).contains(first) {
                return Err(format!("invalid key in {id}"));
            }
            for &[_, time, _] in keys {
                if time <= last || time > duration {
                    return Err(format!("invalid key time in {id}"));
                }
                last = time;
            }
        }
        Ok(Self {
            duration,
            looping: file.meta.looping,
            curves: file.curves,
        })
    }
}

impl Curve {
    fn at(&self, t: f32) -> f32 {
        let (keys, _) = self.segments[2..].as_chunks::<3>();
        let i = keys.partition_point(|key| key[1] <= t);
        let [_, start, value] = if i == 0 {
            [0., self.segments[0], self.segments[1]]
        } else {
            keys[i - 1]
        };
        let Some(&[_, end, next]) = keys.get(i) else {
            return value;
        };
        value + (next - value) * ((t - start) / (end - start)).clamp(0., 1.)
    }
}

impl Motion {
    /// Parse once and share across players. Other curve types are rejected.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        serde_json::from_slice(bytes)
    }

    /// Length of one pass, in seconds.
    pub fn duration(&self) -> f32 {
        self.duration
    }

    /// Whether the source file requests looping.
    pub fn is_looping(&self) -> bool {
        self.looping
    }

    /// Convert elapsed time to a looping or clamped position in the file.
    pub fn time(&self, elapsed: f32) -> f32 {
        if !elapsed.is_finite() {
            return 0.;
        }
        if self.looping {
            elapsed.max(0.) % self.duration
        } else {
            elapsed.clamp(0., self.duration)
        }
    }

    /// Sample all parameters at a source time, holding the first and last key.
    /// This also exposes custom channels that have no corresponding Pose field.
    pub fn parameters(&self, time: f32) -> impl Iterator<Item = (&str, f32)> {
        let time = time.max(0.).min(self.duration);
        self.curves
            .iter()
            .map(move |curve| (curve.id.as_str(), curve.at(time)))
    }

    /// Sample standard face and placement channels at a source time.
    /// Use `motion.pose(motion.time(elapsed))` to respect the file's loop flag.
    pub fn pose(&self, time: f32) -> Pose {
        let mut p = Pose {
            t: time.max(0.).min(self.duration),
            ..Pose::default()
        };
        for (id, v) in self.parameters(p.t) {
            match id {
                "ParamPeekX" => p.x = v,
                "ParamPeekY" => p.y = v,
                "ParamPeekAngle" => p.angle = v,
                "ParamAngleX" => p.yaw = v / 30.,
                "ParamAngleY" => p.pitch = -v / 30.,
                "ParamAngleZ" => p.roll = v,
                "ParamEyeBallX" => p.gaze[0] = v,
                "ParamEyeBallY" => p.gaze[1] = -v,
                "ParamEyeLOpen" => p.lids[1] = v,
                "ParamEyeROpen" => p.lids[0] = v,
                "ParamBrowLY" => p.brows[1] = v,
                "ParamBrowRY" => p.brows[0] = v,
                "ParamMouthOpenY" => p.open = v,
                "ParamMouthForm" => p.smile = v,
                "ParamShock" => p.shock = v,
                _ => {}
            }
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(keys: &str) -> Result<Motion, serde_json::Error> {
        let input = format!(
            r#"{{"Version":3,"Meta":{{"Duration":2,"Loop":true}},
        "Curves":[{{"Target":"Parameter","Id":"ParamEyeBallX","Segments":[{keys}]}}]}}"#
        );
        Motion::from_slice(input.as_bytes())
    }

    #[test]
    fn sample_holds_endpoints_and_loops_only_when_requested() {
        let m = parse("0.5,-1,0,1.5,1").unwrap();
        assert_eq!(m.pose(0.).gaze[0], -1.);
        assert_eq!(m.pose(1.).gaze[0], 0.);
        assert_eq!(m.pose(2.).gaze[0], 1.);
        assert_eq!(m.time(2.), 0.);
        assert_eq!(m.pose(m.time(3.25)).gaze[0], 0.5);
        assert_eq!(parse("0,0.5").unwrap().pose(1.).gaze[0], 0.5);
    }

    #[test]
    fn invalid_or_unsupported_tracks_fail_at_load_time() {
        for keys in [
            "",
            "0",
            "0,1,0",
            "0,1,0,1",
            "0,1,2,1,0",
            "0,0,0,0,1",
            "-1,1",
            "0,0,0,3,1",
            "0,1,0,1,0,0,0.5,0",
            "0,1e90",
        ] {
            assert!(parse(keys).is_err(), "{keys}");
        }
    }
}
