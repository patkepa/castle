//! A small block. It is whole while things are settled. While something is
//! going on, a cut keeps running through it.

use std::time::Duration;

use gpui::{App, IntoElement, RenderOnce, Task, Window, div, prelude::*, px, rgb};

const SIZE: f32 = 11.;
const CORNER: f32 = 2.5;
const BEAT: Duration = Duration::from_millis(105);
/// How far the lower part slips to the side in each beat with a cut.
const SLIPS: [f32; 4] = [1.7, -1.2, 2.2, -1.9];

#[derive(IntoElement)]
pub(in crate::ui) struct Mark {
    running: bool,
    color: u32,
}

/// The mark of something that may be going on.
pub(in crate::ui) fn mark(running: bool, color: u32) -> Mark {
    Mark { running, color }
}

struct Beats {
    count: usize,
    _ticking: Task<()>,
}

/// The height of the upper part and how far the lower one has slipped, or
/// nothing in the beats when the block is whole.
fn cut(beat: usize) -> Option<(f32, f32)> {
    let step = beat % 6;
    let slip = SLIPS.get(step)?;
    Some((2. + 2. * step as f32, *slip))
}

impl RenderOnce for Mark {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let amount = super::Glitch::effects(cx).amount();
        let beat = if !self.running {
            4
        } else if cx.reduce_motion() || amount == 0. || !window.is_window_active() {
            2
        } else {
            let beats = window.use_state(cx, |_, cx| Beats {
                count: 0,
                _ticking: cx.spawn(async move |beats, cx| {
                    loop {
                        cx.background_executor().timer(BEAT).await;
                        let ticked = beats.update(cx, |beats: &mut Beats, cx| {
                            beats.count += 1;
                            cx.notify();
                        });
                        if ticked.is_err() {
                            break;
                        }
                    }
                }),
            });
            beats.read(cx).count
        };
        let part = || div().absolute().left_0().w(px(SIZE)).bg(rgb(self.color));
        let block = div().id("mark").relative().flex_none().size(px(SIZE));
        match cut(beat) {
            None => block.child(part().h(px(SIZE)).rounded(px(CORNER))),
            Some((height, slip)) => block
                .child(part().h(px(height)).rounded_t(px(CORNER.min(height))))
                .child(
                    part()
                        .top(px(height + 1.))
                        .left(px(slip * amount.min(1.3)))
                        .h(px(SIZE - 1. - height))
                        .rounded_b(px(CORNER)),
                ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cut_runs_down_and_then_the_block_is_whole_for_a_while() {
        let cuts: Vec<_> = (0..7)
            .map(|beat| cut(beat).map(|(height, _)| height))
            .collect();
        let down = [2., 4., 6., 8.].map(Some);
        assert_eq!(cuts[..4], down);
        assert_eq!(cuts[4..], [None, None, Some(2.)]);
    }
}
