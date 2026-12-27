use std::time::{Duration, Instant};

type Position = (f64, f64);

/// Interpolate in board coordinates so panning or zooming the local camera
/// never changes a peer's trajectory. Never predict past the reported tip.
pub(super) struct Cursor {
    from: Position,
    target: Position,
    start: Instant,
    span: Duration,
}

impl Cursor {
    pub fn new(target: Position, start: Instant) -> Self {
        Self {
            from: target,
            target,
            start,
            span: Duration::ZERO,
        }
    }

    fn position(&self, now: Instant) -> Position {
        // Move on the very first paint, even if it coincides with arrival.
        let elapsed = now.saturating_duration_since(self.start) + Duration::from_millis(8);
        if elapsed >= self.span {
            return self.target;
        }
        let t = elapsed.as_secs_f64() / self.span.as_secs_f64();
        (
            self.from.0 + (self.target.0 - self.from.0) * t,
            self.from.1 + (self.target.1 - self.from.1) * t,
        )
    }

    pub fn sample(&mut self, target: Position, now: Instant, zoom: f64, snap: bool) -> Position {
        if snap {
            *self = Self::new(target, now);
        } else if target != self.target {
            let gap = now.saturating_duration_since(self.start);
            let from = self.position(now);
            let pixels = (from.0 - target.0).hypot(from.1 - target.1) * zoom;
            *self = Self::new(target, now);
            // Resume immediately after a pause or a jump to another area.
            if gap < Duration::from_millis(120) && (0.5..180.).contains(&pixels) {
                self.from = from;
                self.span = gap.min(Duration::from_millis(40));
            }
        }
        self.position(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uneven_samples_move_on_arrival_and_settle_without_overshoot() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut cursor = Cursor::new((0., 0.), now);
        let target = (40., 20.);
        let first = cursor.sample(target, at(40), 1., false);
        let between = cursor.sample(target, at(48), 1., false);
        assert!(0. < first.0 && first.0 < between.0 && between.0 < target.0);
        assert_eq!(between.0, between.1 * 2.);
        let new = (70., 10.);
        let changed = cursor.sample(new, at(56), 1., false);
        assert!(between.0 < changed.0 && changed.0 < new.0);
        assert_eq!(cursor.sample(new, at(72), 1., false), new);
        assert_eq!(cursor.sample(new, at(200), 1., false), new);
    }

    #[test]
    fn pauses_jumps_and_pen_tips_snap_to_the_exact_sample() {
        let now = Instant::now();
        let mut cursor = Cursor::new((0., 0.), now);
        for (ms, x, snap) in [(200, 30., false), (220, 130., false), (240, 145., true)] {
            let target = (x, 0.);
            assert_eq!(
                cursor.sample(target, now + Duration::from_millis(ms), 2., snap),
                target
            );
        }
    }
}
