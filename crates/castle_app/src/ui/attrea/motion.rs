//! Play Attrea's authored linear motion3 tracks. The visit clock can linger
//! at a pose while the eyes, breathing and hair continue in real time.
use serde::Deserialize;
use std::{f32::consts::TAU, sync::LazyLock};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::ui) enum Clip {
    Left,
    Right,
    Ceiling,
    Sill,
    Perch,
    Breach,
    Caught,
    Idle,
    Talk,
    Wink,
    Knock,
}

#[derive(Deserialize)]
struct Motion {
    #[serde(rename = "Curves")]
    curves: Vec<Curve>,
}

#[derive(Deserialize)]
struct Curve {
    #[serde(rename = "Id")]
    id: String,
    #[serde(rename = "Segments")]
    segments: Vec<f32>,
}

impl Curve {
    fn at(&self, t: f32) -> f32 {
        // source/cubism.cjs writes an initial (time, value), followed by
        // linear (0, time, value) segments. Constant spans omit interior keys.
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

impl Clip {
    fn motion(self) -> &'static Motion {
        macro_rules! take {
            ($name:literal) => {{
                static MOTION: LazyLock<Motion> = LazyLock::new(|| {
                    let bytes = include_bytes!(concat!(
                        "../../../../../resources/attrea/runtime/Attrea.",
                        $name,
                        ".motion3.json"
                    ));
                    serde_json::from_slice(bytes).expect("bundled Attrea motion")
                });
                &*MOTION
            }};
        }
        // The rig names a peek for the direction she faces, Castle names
        // the edge that she comes from.
        match self {
            Self::Left => take!("peek-right"),
            Self::Right => take!("peek-left"),
            Self::Ceiling => take!("peek-ceiling"),
            Self::Sill | Self::Perch => take!("peek-sill"),
            Self::Breach => take!("breach"),
            Self::Caught => take!("caught"),
            Self::Idle => take!("idle"),
            Self::Talk => take!("talk"),
            Self::Wink => take!("smirk"),
            Self::Knock => take!("knock"),
        }
    }

    /// Keep the original blink, double take and exit speeds. Only extend
    /// the settled middle of each visit.
    fn timing(self) -> (f32, f32) {
        match self {
            Self::Perch => (2.5, 54.),
            Self::Breach => (4.1, 10.),
            Self::Caught => (2.1, 12.),
            Self::Left | Self::Right | Self::Ceiling | Self::Sill => (2.45, 12.),
            Self::Idle | Self::Talk | Self::Wink | Self::Knock => (0., 0.),
        }
    }

    pub(super) fn duration(self) -> f32 {
        match self {
            Self::Idle | Self::Talk => f32::INFINITY,
            Self::Wink => 1.65,
            Self::Knock => 5.25,
            _ => 8. + self.timing().1,
        }
    }

    pub(super) fn pose(self, age: f32) -> Pose {
        let (hold, extra) = self.timing();
        let t = match self {
            Self::Idle | Self::Talk => age % 12.,
            Self::Wink => age + 9.79,
            Self::Knock => age + 0.35,
            _ => age.min(hold).max(age - extra),
        };
        let mut p = Pose {
            t,
            ..Default::default()
        };
        for curve in &self.motion().curves {
            let v = curve.at(t);
            match curve.id.as_str() {
                "ParamPeekX" => p.x = v,
                "ParamPeekY" => p.y = v,
                "ParamPeekAngle" => p.angle = v,
                "ParamAngleX" => p.yaw = v / 30.,
                "ParamAngleY" => p.pitch = -v / 30.,
                "ParamAngleZ" => p.roll = v / 3.,
                "ParamEyeBallX" => p.gaze[0] = v,
                "ParamEyeBallY" => p.gaze[1] = -v,
                "ParamEyeLOpen" => p.lids[1] = v,
                "ParamEyeROpen" => p.lids[0] = v,
                "ParamBrowLY" => p.brows[1] = v,
                "ParamBrowRY" => p.brows[0] = v,
                "ParamMouthOpenY" => p.open = v,
                "ParamMouthForm" => p.smile = v,
                "ParamShock" => p.shock = v,
                "ParamHand" => p.hand = v,
                "ParamHandX" => p.wrist[0] = 950. + v,
                "ParamHandY" => p.wrist[1] = 775. + v,
                "ParamHandSize" => p.reach = v,
                "ParamWrist" => p.twist = v,
                "ParamForearm" => p.elbow = v,
                "ParamReach" => p.sleeve = v,
                _ => {}
            }
        }
        p.breath = (age * TAU / 4.).sin() + 0.13 * (age * TAU / 2.).sin();
        p.sway = (age * TAU / 6.).sin();
        let present = ease(t, 0.3, 1.4) * (1. - ease(t, 6.5, 7.24));
        match self {
            Self::Left | Self::Right => p.x *= 1. - 0.12 * present,
            Self::Sill => p.y -= 0.12 * present,
            Self::Perch => {
                // She pulls up to rest her elbows over the bottom edge.
                let up = ease(age, 1.45, 2.95) * (1. - ease(age, 59.4, 60.5));
                p.y -= 0.12 * present + 0.185 * up;
                p.smile += 0.38 * up;
            }
            Self::Wink | Self::Knock => {
                // Raise the hand from below the frame, then ease the expression
                // back to the chat pose without interrupting live tracking.
                if self == Self::Knock {
                    p.smile += 0.52 * ease(age, 3.75, 4.3);
                    p.lids[1] *= 1. - pulse(age, 4.36);
                }
                let end = self.duration();
                let weight = ease(age, 0., 0.23) * (1. - ease(age, end - 0.55, end));
                p.smile *= weight;
                p.roll *= weight;
                p.pitch *= weight;
                p.yaw *= weight;
                for lid in &mut p.lids {
                    *lid = 1. + (*lid - 1.) * weight;
                }
            }
            _ => {}
        }
        if (hold..hold + extra).contains(&age) {
            let time = age - hold;
            let weight = ease(time, 0., 0.65) * (1. - ease(time, extra - 0.65, extra));
            let glance = (time * 0.87).sin();
            p.roll += weight * (2.9 * glance + 0.9 * p.sway);
            p.yaw += weight * 0.18 * glance;
            p.pitch += weight * 0.13 * (time * 1.4).sin();
            p.gaze[0] += weight * 0.46 * glance;
            p.gaze[1] += weight * 0.25 * p.sway;
            p.y -= 0.009 * p.breath * weight;
            let beat = time % 10.8;
            let blink = pulse(beat, 1.3)
                .max(pulse(beat, 5.85))
                .max(pulse(beat, 6.2));
            p.lids = [1. - blink; 2];
        }
        p
    }
}

pub(super) fn ease(t: f32, start: f32, end: f32) -> f32 {
    let x = ((t - start) / (end - start)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

fn pulse(t: f32, start: f32) -> f32 {
    ease(t, start, start + 0.075) - ease(t, start + 0.125, start + 0.255)
}

#[derive(Default)]
pub(super) struct Pose {
    pub t: f32,
    pub x: f32,
    pub y: f32,
    pub angle: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub gaze: [f32; 2],
    pub lids: [f32; 2],
    pub brows: [f32; 2],
    pub smile: f32,
    pub open: f32,
    pub shock: f32,
    pub sway: f32,
    pub breath: f32,
    pub lag: f32,
    pub hand: f32,
    pub wrist: [f32; 2],
    pub twist: f32,
    pub reach: f32,
    pub elbow: f32,
    pub sleeve: f32,
}

/// The eyes lead the turn. All rates are in seconds, independent of how
/// often the window delivers pointer events or the renderer draws.
#[derive(Clone, Copy, Default)]
pub(super) struct Tracking {
    eyes: [f32; 2],
    head: [f32; 2],
    weight: f32,
}

impl Tracking {
    pub(super) fn follow(&mut self, p: &mut Pose, pointer: Option<[f32; 2]>, dt: f32) {
        let smooth = |speed: f32| 1. - (-speed * dt).exp();
        let mut goal = [0.; 2];
        if let Some([x, y]) = pointer {
            // Invert the placement rotation before aiming. A ceiling peek
            // and a sideways lean both need to look back into the window.
            let (sin, cos) = (p.angle + p.roll * 0.82).to_radians().sin_cos();
            let x = x - p.x;
            let y = y - p.y;
            let dx = x * cos + y * sin + 0.032;
            let dy = y * cos - x * sin - 0.055;
            let distance = (dx * dx + dy * dy + 0.28).sqrt();
            goal = [dx / distance, dy / distance];
        }
        self.weight += (f32::from(pointer.is_some()) - self.weight) * smooth(9.);
        for (i, target) in goal.iter().enumerate() {
            self.eyes[i] += (target - self.eyes[i]) * smooth(19.);
            self.head[i] += (self.eyes[i] - self.head[i]) * smooth(5.);
            p.gaze[i] += (self.eyes[i] - p.gaze[i]) * self.weight;
        }
        p.yaw = (p.yaw * (1. - 0.58 * self.weight) + self.head[0] * 0.94).clamp(-1., 1.);
        p.pitch = (p.pitch * (1. - 0.54 * self.weight) + self.head[1] * 0.85).clamp(-1., 1.);
        p.roll += 4.2 * self.head[0];
        p.lag = 5. * (self.head[0] - self.eyes[0]) + 1.4 * p.sway;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_motion_curves_are_linear_with_increasing_key_times() {
        for clip in [
            Clip::Sill,
            Clip::Left,
            Clip::Right,
            Clip::Ceiling,
            Clip::Breach,
            Clip::Caught,
            Clip::Idle,
            Clip::Talk,
            Clip::Knock,
            Clip::Wink,
        ] {
            for curve in &clip.motion().curves {
                let (keys, tail) = curve.segments[2..].as_chunks::<3>();
                assert!(tail.is_empty() && !keys.is_empty());
                let mut last = curve.segments[0];
                for [kind, time, _] in keys {
                    assert_eq!(*kind, 0.);
                    assert!(*time > last);
                    last = *time;
                }
            }
        }
    }

    #[test]
    fn knock_reaches_the_glass_then_winks_and_relaxes() {
        let clip = Clip::Knock;
        assert_eq!(clip.pose(0.).hand, 0.);
        for tap in [1.17, 1.66] {
            let knock = clip.pose(tap - 0.35);
            assert!(knock.hand > 0.95 && knock.reach > 1.5);
        }
        let wink = clip.pose(4.46);
        assert!(wink.lids[0] > 0.9 && wink.lids[1] < 0.1);
        let rest = clip.pose(clip.duration());
        assert_eq!(rest.lids, [1.; 2]);
        assert_eq!(rest.hand, 0.);
        assert_eq!(rest.smile, 0.);
    }

    #[test]
    fn eyes_follow_in_screen_space_even_when_upside_down() {
        for clip in [
            Clip::Right,
            Clip::Left,
            Clip::Ceiling,
            Clip::Perch,
            Clip::Breach,
            Clip::Idle,
        ] {
            for [dx, dy] in [[-4., 0.], [4., 0.], [0., -4.], [0., 4.]] {
                let mut p = clip.pose(6.);
                Tracking::default().follow(&mut p, Some([dx, dy]), 1.);
                let (sin, cos) = p.angle.to_radians().sin_cos();
                let [x, y] = p.gaze;
                assert!(
                    (x * cos - y * sin) * dx + (x * sin + y * cos) * dy > 3.6,
                    "{clip:?}"
                );
            }
        }
    }

    #[test]
    fn gaze_leads_the_head_and_returns_to_rest() {
        let mut tracking = Tracking::default();
        for _ in 0..5 {
            tracking.follow(&mut Clip::Perch.pose(18.), Some([2., 0.]), 0.033);
        }
        assert!(tracking.eyes[0] > tracking.head[0] && tracking.head[0] > 0.);
        tracking.follow(&mut Clip::Perch.pose(18.), None, 1.);
        assert!(tracking.head[0].abs() < 0.01);
    }
}
