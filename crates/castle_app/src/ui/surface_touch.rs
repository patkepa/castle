//! Finger panning shared by the Canvas and the People graph on iPhone and
//! iPad.
//!
//! GPUI's touch recognizer turns a drag into scrolling locked to one axis,
//! which suits lists but not a board that moves freely. These surfaces pan
//! with UIKit's own recognizer instead, through `canvas::magnify`, and keep
//! here what they need to decide whether a pan may begin and how a release
//! carries on as a fling.

use gpui::{Pixels, Point, point, px};
use std::time::{Duration, Instant};

/// A finger that rested this long before moving was held for a menu, as in
/// GPUI's long press, so moving it does not pan.
const LONG_PRESS: Duration = Duration::from_millis(500);
/// How quickly a fling slows, as an exponential rate per second.
const FLING_FRICTION: f32 = 4.5;
/// Release speeds below this, in points per second, do not fling.
const FLING_MIN_SPEED: f32 = 120.;
const FLING_STOP_SPEED: f32 = 12.;
/// The fastest fling, in points per second, so a flick cannot throw the
/// surface out of sight.
const FLING_MAX_SPEED: f32 = 6000.;

#[cfg(all(target_os = "ios", not(test)))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PanKind {
    Map,
    Widget,
    Surface,
    Object,
}

#[derive(Default)]
pub(super) struct SurfaceTouch {
    /// Where and when the latest touch landed on the surface.
    start: Option<(Point<Pixels>, Instant)>,
    fling: Option<Fling>,
}

struct Fling {
    velocity: (f32, f32),
    at: Instant,
}

impl SurfaceTouch {
    /// Notes a finger landing; it stops any fling, as on iOS.
    pub(super) fn touch_started(&mut self, position: Option<Point<Pixels>>) {
        self.start = position.map(|position| (position, Instant::now()));
        self.fling = None;
    }

    /// Where a drag started, provided the finger was not held for a menu.
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(super) fn drag_start(&self) -> Option<Point<Pixels>> {
        self.start
            .filter(|(_, at)| at.elapsed() < LONG_PRESS)
            .map(|(position, _)| position)
    }

    /// Lets the surface coast on after the fingers lift at `velocity`, in
    /// points per second.
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(super) fn release(&mut self, velocity: (f32, f32)) {
        let speed = velocity.0.hypot(velocity.1);
        self.fling = (speed > FLING_MIN_SPEED).then(|| {
            let scale = speed.min(FLING_MAX_SPEED) / speed;
            Fling {
                velocity: (velocity.0 * scale, velocity.1 * scale),
                at: Instant::now(),
            }
        });
    }

    pub(super) fn stop_fling(&mut self) {
        self.fling = None;
    }

    /// How far the fling moves the surface since the last frame, or `None`
    /// once it has stopped.
    pub(super) fn step_fling(&mut self) -> Option<Point<Pixels>> {
        let fling = self.fling.as_mut()?;
        let now = Instant::now();
        // A stalled frame resumes the fling instead of jumping across it.
        let elapsed = now.duration_since(fling.at).as_secs_f32().min(0.05);
        fling.at = now;
        let step = point(
            px(fling.velocity.0 * elapsed),
            px(fling.velocity.1 * elapsed),
        );
        let decay = (-FLING_FRICTION * elapsed).exp();
        fling.velocity = (fling.velocity.0 * decay, fling.velocity.1 * decay);
        if fling.velocity.0.hypot(fling.velocity.1) < FLING_STOP_SPEED {
            self.fling = None;
        }
        Some(step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_release_does_not_fling() {
        let mut touch = SurfaceTouch::default();
        touch.release((40., 30.));
        assert!(touch.step_fling().is_none());
    }

    #[test]
    fn a_fling_keeps_its_diagonal_direction() {
        let mut touch = SurfaceTouch::default();
        touch.release((900., -600.));
        std::thread::sleep(Duration::from_millis(10));
        let step = touch.step_fling().unwrap();
        let (x, y) = (f32::from(step.x), f32::from(step.y));
        assert!(x > 0. && y < 0.);
        assert!((x / y + 1.5).abs() < 0.01);
    }

    #[test]
    fn a_touch_off_the_surface_or_held_for_a_menu_does_not_pan() {
        let mut touch = SurfaceTouch::default();
        assert_eq!(touch.drag_start(), None);
        touch.touch_started(None);
        assert_eq!(touch.drag_start(), None);
        let start = point(px(21.), px(32.));
        touch.touch_started(Some(start));
        assert_eq!(touch.drag_start(), Some(start));
        touch.start = Some((start, Instant::now() - LONG_PRESS));
        assert_eq!(touch.drag_start(), None);
    }

    #[test]
    fn a_new_touch_catches_a_fling() {
        let mut touch = SurfaceTouch::default();
        touch.release((900., 0.));
        touch.touch_started(Some(point(px(0.), px(0.))));
        assert!(touch.step_fling().is_none());
    }
}
