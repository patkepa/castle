//! Someone else on the same page: a small gray block with a tail of its own,
//! and a name next to it.

use std::time::Instant;

use gpui::{
    App, Bounds, Corners, FontWeight, Pixels, Point, SpringConfig, SpringState, TextAlign, Window,
    fill, point, px, rgb, size,
};

use super::GROUND;
use crate::theme::UI_FONT;

/// The color of everyone else.
pub(in crate::ui) const GUEST: u32 = 0x9c9c9c;
const NAME: u32 = 0xc8c8c8;
const STRIPS: usize = 5;
const WIDTH: f32 = 10.;
const STRIP_HEIGHT: f32 = 4.5;
const CORNER: f32 = 2.;
const NAME_HEIGHT: f32 = 18.;
/// The longest a frame can take before the strips stop catching up with it.
const SLOWEST_FRAME: f32 = 0.034;

/// How far the strips of someone's block are behind it, on the page.
pub(in crate::ui) struct Tail {
    at: (f64, f64),
    behind: [[SpringState; 2]; STRIPS],
    seen: Instant,
}

const STILL: SpringState = SpringState {
    position: 0.,
    velocity: 0.,
};

impl Tail {
    pub(in crate::ui) fn new(at: (f64, f64), now: Instant) -> Self {
        Self {
            at,
            behind: [[STILL; 2]; STRIPS],
            seen: now,
        }
    }

    /// Moves the block to `at`, where its strips arrive one after the other.
    /// True while some are still on their way. `zoom` turns lengths on the
    /// page into pixels.
    pub(in crate::ui) fn follow(
        &mut self,
        at: (f64, f64),
        zoom: f64,
        now: Instant,
        jump: bool,
    ) -> bool {
        if jump {
            *self = Self::new(at, now);
            return false;
        }
        let elapsed = now.saturating_duration_since(self.seen).as_secs_f32();
        let elapsed = elapsed.min(SLOWEST_FRAME);
        let moved = [at.0 - self.at.0, at.1 - self.at.1];
        self.at = at;
        self.seen = now;
        let mut moving = false;
        for (index, strip) in self.behind.iter_mut().enumerate() {
            // The second strip leads, the lowest one comes last.
            let speeds = [
                23.8 - (index as f32 - 1.).abs() * 2.8,
                23.8 - index as f32 * 2.,
            ];
            for ((side, speed), moved) in strip.iter_mut().zip(speeds).zip(moved) {
                side.position -= moved as f32;
                *side = SpringConfig::new(speed * speed, 2. * speed, 1.).step(*side, 0., elapsed);
                if side.position.abs() * (zoom as f32) < 0.3 {
                    *side = STILL;
                }
                moving |= side.position != 0.;
            }
        }
        moving
    }

    /// Where each strip is, seen from where the block belongs.
    pub(in crate::ui) fn strips(&self, zoom: f64) -> [Point<Pixels>; STRIPS] {
        self.behind.map(|[x, y]| {
            point(
                px(x.position * zoom as f32),
                px(y.position * zoom as f32),
            )
        })
    }
}

/// Paints someone's block with its top left corner at `at`.
pub(in crate::ui) fn paint_guest(
    name: &str,
    at: Point<Pixels>,
    strips: &[Point<Pixels>; STRIPS],
    area: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    for (index, behind) in strips.iter().enumerate() {
        let mut corners = Corners::default();
        if index == 0 {
            corners.top_left = px(CORNER);
            corners.top_right = px(CORNER);
        }
        if index == STRIPS - 1 {
            corners.bottom_left = px(CORNER);
            corners.bottom_right = px(CORNER);
        }
        let top = point(px(0.), px(index as f32 * STRIP_HEIGHT));
        // Half a pixel more keeps neighbors from showing a seam.
        let height = STRIP_HEIGHT + if index + 1 < STRIPS { 0.5 } else { 0. };
        window.paint_quad(
            fill(
                Bounds::new(at + *behind + top, size(px(WIDTH), px(height))),
                rgb(GUEST),
            )
            .corner_radii(corners),
        );
    }
    let last = strips[STRIPS - 1];
    paint_name(name, at + last + point(px(18.), px(-1.)), area, window, cx);
}

/// Painted directly so that someone's name can't get in the way of a click.
pub(in crate::ui) fn paint_name(
    name: &str,
    mut at: Point<Pixels>,
    area: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let text = name.chars().take(20).collect::<String>();
    let mut run = gpui::TextStyle::default().to_run(text.len());
    run.color = rgb(NAME).into();
    run.font = gpui::font(UI_FONT);
    run.font.weight = FontWeight::MEDIUM;
    let line = window
        .text_system()
        .shape_line(text.into(), px(12.5), &[run], None);
    let extent = size(line.width + px(12.), px(NAME_HEIGHT));
    at.x = at.x.min(area.right() - extent.width).max(area.left());
    at.y = at.y.min(area.bottom() - extent.height).max(area.top());
    window.paint_quad(fill(Bounds::new(at, extent), rgb(GROUND)).corner_radii(px(4.)));
    let _ = line.paint(
        at + point(px(6.), px(0.)),
        px(NAME_HEIGHT),
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn strips_trail_behind_a_guest_and_catch_up() {
        let start = Instant::now();
        let mut tail = Tail::new((0., 0.), start);
        let frame = |n: u64| start + Duration::from_millis(16 * n);
        assert!(tail.follow((200., 100.), 1., frame(1), false));
        let behind = tail.strips(1.);
        assert!(behind.iter().all(|strip| strip.x < px(0.) && strip.y < px(0.)));
        assert!(
            behind[1].x > behind[4].x,
            "the lowest strip comes last: {behind:?}"
        );
        let arrived = (2..60).find(|&n| !tail.follow((200., 100.), 1., frame(n), false));
        assert!(arrived.is_some_and(|frames| frames < 40), "{arrived:?}");
        assert_eq!(tail.strips(1.), [point(px(0.), px(0.)); STRIPS]);
    }

    #[test]
    fn a_jump_brings_every_strip_along() {
        let start = Instant::now();
        let mut tail = Tail::new((0., 0.), start);
        assert!(!tail.follow((500., 0.), 2., start + Duration::from_millis(16), true));
        assert_eq!(tail.strips(2.), [point(px(0.), px(0.)); STRIPS]);
    }
}
