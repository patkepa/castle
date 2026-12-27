//! Attrea's bundled SVG rig and choreography. The visit clock can linger
//! at a pose while the eyes, breathing and hair continue in real time.
mod rig;

use crate::{Animation, Motion, Pixmap, Pose, Transform, View, pose::ease};
use std::{sync::LazyLock, time::Duration};

/// The small static face for toolbars and message history.
pub const AVATAR_PNG: &[u8] = include_bytes!("../assets/attrea/avatar.png");

/// Choose a performance. Left and Right refer to the entry edge.
/// Idle and Talk loop. Other clips end after a single visit or gesture.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Clip {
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

impl Clip {
    fn motion(self) -> &'static Motion {
        macro_rules! take {
            ($name:literal) => {{
                static MOTION: LazyLock<Motion> = LazyLock::new(|| {
                    let bytes =
                        include_bytes!(concat!("../assets/attrea/Attrea.", $name, ".motion3.json"));
                    Motion::from_slice(bytes).expect("bundled Attrea motion")
                });
                &*MOTION
            }};
        }
        // The rig names a peek for the direction she faces, the public API names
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
}

impl Animation for Clip {
    fn view(&self) -> View {
        if *self == Self::Breach {
            View {
                width: 1254.,
                top: 391.875,
                height: 627.,
            }
        } else {
            View::square(1254.)
        }
    }

    fn duration(&self) -> Option<Duration> {
        match self {
            Self::Idle | Self::Talk => None,
            Self::Wink => Some(Duration::from_millis(1650)),
            Self::Knock => Some(Duration::from_millis(5250)),
            _ => Some(Duration::from_secs_f32(8. + self.timing().1)),
        }
    }

    fn draw(&self, pose: &Pose, image: &mut Pixmap, root: Transform) {
        rig::draw_clip(image, root, *self, pose);
    }

    fn pose(&self, age: f32) -> Pose {
        let (hold, extra) = self.timing();
        let motion = self.motion();
        let t = match self {
            Self::Idle | Self::Talk => motion.time(age),
            Self::Wink => age + 9.79,
            Self::Knock => age + 0.35,
            _ => age.min(hold).max(age - extra),
        };
        let mut p = motion.pose(t);
        p.roll /= 3.;
        p.eye_offset = [-0.032, 0.055];
        p.head_roll = 0.82;
        p.breathe(age);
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
                if *self == Self::Knock {
                    p.smile += 0.52 * ease(age, 3.75, 4.3);
                    p.lids[1] *= 1. - pulse(age, 4.36);
                }
                let end = self.duration().unwrap().as_secs_f32();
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

fn pulse(t: f32, start: f32) -> f32 {
    ease(t, start, start + 0.075) - ease(t, start + 0.125, start + 0.255)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Player;

    #[test]
    fn visits_linger_blink_and_leave_the_surface_clear() {
        for clip in [
            Clip::Sill,
            Clip::Left,
            Clip::Right,
            Clip::Ceiling,
            Clip::Caught,
            Clip::Breach,
            Clip::Perch,
        ] {
            let time = if clip == Clip::Perch { 56 } else { 12 };
            let mut player = Player::new(clip);
            let image = player
                .render(Duration::from_secs(time), 160, None)
                .unwrap()
                .unwrap();
            assert!(
                image.pixels().iter().filter(|p| p.alpha() > 0).count() > 500,
                "{clip:?}"
            );
            let end = clip.duration().unwrap();
            assert!(
                player
                    .render(end - Duration::from_secs(time), 160, None)
                    .unwrap()
                    .is_none()
            );
            let mut image = Pixmap::new(image.width(), image.height()).unwrap();
            let (_, root) = clip.view().dimensions(image.width()).unwrap();
            clip.draw(&clip.pose(end.as_secs_f32()), &mut image, root);
            assert!(image.pixels().iter().all(|p| p.alpha() == 0), "{clip:?}");
        }
        assert!(Clip::Perch.pose(3.9).lids[0] < 0.2);
        assert!(Clip::Perch.pose(4.5).lids[0] > 0.9);
    }

    #[test]
    fn chat_clips_and_static_portrait_render_without_a_host() {
        for clip in [Clip::Idle, Clip::Talk, Clip::Knock, Clip::Wink] {
            let frame = Player::new(clip)
                .render(Duration::from_secs(1), 192, None)
                .unwrap()
                .unwrap();
            assert!(frame.pixels().iter().any(|pixel| pixel.alpha() > 0));
            assert_eq!(frame.width(), frame.height());
        }
    }

    #[test]
    fn knock_reaches_the_glass_then_winks_and_relaxes() {
        let clip = Clip::Knock;
        assert_eq!(rig::Hand::at(clip.pose(0.).t).hand, 0.);
        for tap in [1.17, 1.66] {
            let knock = rig::Hand::at(clip.pose(tap - 0.35).t);
            assert!(knock.hand > 0.95 && knock.reach > 1.5);
        }
        let wink = clip.pose(4.46);
        assert!(wink.lids[0] > 0.9 && wink.lids[1] < 0.1);
        let rest = clip.pose(clip.duration().unwrap().as_secs_f32());
        assert_eq!(rest.lids, [1.; 2]);
        assert_eq!(rig::Hand::at(rest.t).hand, 0.);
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
                let p = Player::new(clip)
                    .advance(Duration::from_secs(6), Some([dx, dy]))
                    .unwrap();
                let (sin, cos) = p.angle.to_radians().sin_cos();
                let [x, y] = p.gaze;
                assert!(
                    (x * cos - y * sin) * dx + (x * sin + y * cos) * dy > 3.6,
                    "{clip:?}"
                );
            }
        }
    }
}
