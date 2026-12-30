//! Temporary ink. Keep the path and its glow tessellated while only their
//! opacity changes. Each released stroke has its own clock.
use super::{CanvasViewport, Kind, Mark, display};
use gpui::{App, Bounds, Pixels, Point, Window, fill, point, px, rgba, size};
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

const HOLD: Duration = Duration::from_millis(250);
pub(in crate::ui) const LASER_TIME: Duration = Duration::from_millis(1500);

fn opacity(age: Duration) -> f32 {
    let t = (age.saturating_sub(HOLD).as_secs_f32() / (LASER_TIME - HOLD).as_secs_f32()).min(1.);
    1. - t * t * (3. - 2. * t)
}

struct Trail {
    released: Instant,
    line: Rc<Mark>,
    glow: Mark,
}

#[derive(Clone, Default)]
pub(in crate::ui) struct Lasers(Rc<RefCell<Vec<Trail>>>);

impl Lasers {
    pub(in crate::ui) fn release(&self, line: Rc<Mark>, now: Instant) {
        let mut trails = self.0.borrow_mut();
        trails.retain(|t| now.saturating_duration_since(t.released) < LASER_TIME);
        trails.push(Trail {
            released: now,
            glow: line.glow(),
            line,
        });
    }

    pub(in crate::ui) fn paint(
        &self,
        view: CanvasViewport,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &App,
    ) {
        let mut trails = self.0.borrow_mut();
        if trails.is_empty() {
            return;
        }
        let now = cx.background_executor().now();
        trails.retain(|trail| {
            let age = now.saturating_duration_since(trail.released);
            if age >= LASER_TIME {
                return false;
            }
            trail
                .line
                .paint_beam(&trail.glow, opacity(age), view, origin, window);
            true
        });
        if !trails.is_empty() {
            window.request_animation_frame();
        }
    }

    #[cfg(test)]
    pub(in crate::ui) fn count(&self) -> usize {
        self.0.borrow().len()
    }

    pub(in crate::ui) fn is_empty(&self) -> bool {
        self.0.borrow().is_empty()
    }
}

impl Mark {
    fn glow(&self) -> Mark {
        let mut glow = Mark::new(Kind::Pen, self.color, self.width * 3., self.points[0]);
        glow.points.clone_from(&self.points);
        glow
    }

    pub(in crate::ui) fn paint_laser(
        &self,
        view: CanvasViewport,
        origin: Point<Pixels>,
        window: &mut Window,
    ) {
        self.paint_beam(&self.glow(), 1., view, origin, window);
    }

    fn paint_beam(
        &self,
        glow: &Mark,
        opacity: f32,
        view: CanvasViewport,
        origin: Point<Pixels>,
        window: &mut Window,
    ) {
        let alpha = |v: f32| (v * opacity).round() as u32;
        let width = (self.width * view.zoom) as f32;
        glow.paint_ink(view, origin, window, width + 6., alpha(47.));
        self.paint_ink(view, origin, window, width, alpha(255.));
        let (x, y) = self.endpoints().1;
        let tip = origin
            + point(
                px(display((x - view.x) * view.zoom)),
                px(display((y - view.y) * view.zoom)),
            );
        for (radius, color, strength) in [
            (8., self.color, 46.),
            (4.5, self.color, 255.),
            (2.3, 0xfff5ef, 255.),
        ] {
            let r = px(radius + (width - 3.) * 0.5);
            let bounds = Bounds::new(tip - point(r, r), size(r * 2., r * 2.));
            window.paint_quad(fill(bounds, rgba(color << 8 | alpha(strength))).corner_radii(r));
        }
    }
}

#[test]
fn laser_holds_then_fades_smoothly_to_zero() {
    assert_eq!(opacity(Duration::ZERO), 1.);
    assert_eq!(opacity(HOLD), 1.);
    assert_eq!(opacity(HOLD + (LASER_TIME - HOLD) / 2), 0.5);
    let mut previous = 1.;
    for frame in 0..=100 {
        let value = opacity(Duration::from_millis(frame * 16));
        assert!(value <= previous && previous - value < 0.02);
        previous = value;
    }
    assert_eq!(opacity(LASER_TIME), 0.);
    assert_eq!(opacity(LASER_TIME * 2), 0.);
}
