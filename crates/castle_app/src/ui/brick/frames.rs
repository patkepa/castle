//! How long the frames of the white's last move took to draw, for builds with
//! `CASTLE_FRAME_TIMES=1`.

use std::time::Duration;

use gpui::SharedString;

#[derive(Default)]
pub(super) struct FrameTimes {
    /// The frames of a move that hasn't ended yet.
    frames: Vec<Duration>,
    pub(super) last_move: Option<SharedString>,
}

impl FrameTimes {
    /// Adds a frame while the white is `moving`, and the one that ends a move.
    /// True if there is a new result to show.
    pub(super) fn add(&mut self, took: Duration, moving: bool) -> bool {
        if moving || !self.frames.is_empty() {
            self.frames.push(took);
        }
        if moving || self.frames.is_empty() {
            return false;
        }
        let mut frames = std::mem::take(&mut self.frames);
        frames.sort_unstable();
        let count = frames.len();
        let ms = |rank: usize| frames[rank - 1].as_secs_f32() * 1_000.;
        let (most, slowest) = (ms((count * 95).div_ceil(100)), ms(count));
        self.last_move = Some(
            format!("{count} frames, 95% within {most:.1} ms, slowest {slowest:.1} ms").into(),
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_up_a_move_once_it_ends() {
        let mut times = FrameTimes::default();
        let ms = |ms: u64| Duration::from_micros(ms * 1_000 + 40);
        // Frames outside a move don't count, however slow they are.
        assert!(!times.add(ms(90), false));
        for i in (1..=39).rev() {
            assert!(!times.add(ms(i), true));
            assert_eq!(times.last_move, None);
        }
        assert!(times.add(ms(40), false));
        let first = "40 frames, 95% within 38.0 ms, slowest 40.0 ms";
        assert_eq!(times.last_move.as_deref(), Some(first));
        assert!(!times.add(ms(90), false));
        assert_eq!(times.last_move.as_deref(), Some(first));

        // The next move starts over.
        assert!(!times.add(ms(3), true));
        assert_eq!(times.last_move.as_deref(), Some(first));
        assert!(times.add(ms(2), false));
        assert_eq!(
            times.last_move.as_deref(),
            Some("2 frames, 95% within 3.0 ms, slowest 3.0 ms")
        );
    }
}
