//! How the white block lights the stones around it.

use std::time::Duration;

use gpui::{App, Bounds, Edges, Pixels, Point, Task, Window, point, px};

use super::{Brick, Glitch, block::noise};

/// Only mounted while a linked project is offline in the active window.
/// Between brief dips the light is steady and requests no frames.
struct Flicker {
    low: bool,
    _timer: Task<()>,
}

impl Brick {
    pub(in crate::ui) fn update_light(&self, offline: bool, window: &mut Window, cx: &mut App) {
        let away = !window.is_window_active();
        let amount = Glitch::current(cx).amount();
        let dip = offline && !away && amount > 0. && {
            let flicker = window.use_state(cx, |_, cx| Flicker {
                low: false,
                _timer: cx.spawn(async move |light, cx| {
                    let mut beat = 0.;
                    loop {
                        let pause = 1_200 + (noise(beat) * 1_600.) as u64;
                        for (delay, low) in [(pause, true), (110, false)] {
                            cx.background_executor()
                                .timer(Duration::from_millis(delay))
                                .await;
                            if light
                                .update(cx, |light: &mut Flicker, cx| {
                                    light.low = low;
                                    cx.notify();
                                })
                                .is_err()
                            {
                                return;
                            }
                        }
                        beat += 1.;
                    }
                }),
            });
            flicker.read(cx).low
        };
        let mut state = self.0.borrow_mut();
        state.away = away;
        state.dimmed = if dip {
            (0.58 + 0.32 * amount).min(0.95)
        } else if offline {
            0.58
        } else {
            0.
        };
    }
}

/// How far a stone is from the white. Positive to the right and below,
/// negative to the left and above, and 0 where they overlap.
fn gap(stone: Bounds<Pixels>, white: Bounds<Pixels>) -> Point<f32> {
    let along = |start: Pixels, end: Pixels, white_start: Pixels, white_end: Pixels| {
        f32::from((start - white_end).max(px(0.)) - (white_start - end).max(px(0.)))
    };
    point(
        along(stone.left(), stone.right(), white.left(), white.right()),
        along(stone.top(), stone.bottom(), white.top(), white.bottom()),
    )
}

/// How much of the white's light reaches a stone, from 0 to 1.
pub(super) fn light(stone: Bounds<Pixels>, white: Bounds<Pixels>) -> f32 {
    let gap = gap(stone, white);
    let area = f32::from(white.size.width) * f32::from(white.size.height);
    (-gap.x.hypot(gap.y) / (64. + 0.6 * area.sqrt())).exp()
}

/// A stone's gray, from 0 for black to 255 for white.
pub(super) fn gray(base: f32, light: f32) -> u8 {
    (14. + base + 23. * light).max(6.).round() as u8
}

/// How much of the white's light reaches words to be read. They fade slower
/// than stones do, and just as much with a small text cursor as with a row.
pub(super) fn reading(words: Bounds<Pixels>, white: Bounds<Pixels>) -> f32 {
    let gap = gap(words, white);
    (-gap.x.hypot(gap.y) / 190.).exp()
}

/// The gray of words to be read, in steps too small to see.
pub(super) fn reading_gray(light: f32) -> u32 {
    let gray = ((176. + 66. * light) / 3.).round() as u32 * 3;
    gray * 0x010101
}

/// The edges of a stone that catch the `light` it gets, and how brightly, from 0 to 1.
pub(super) fn edge(
    stone: Bounds<Pixels>,
    white: Bounds<Pixels>,
    light: f32,
) -> (Edges<Pixels>, f32) {
    let gap = gap(stone, white);
    // A stone diagonally across from the white catches it on two edges.
    let sideways = gap.x.abs() > gap.y.abs() * 0.4;
    let upright = gap.y.abs() >= gap.x.abs() * 0.4;
    let line = |lit| if lit { px(1.) } else { px(0.) };
    let edges = Edges {
        top: line(upright && gap.y > 0.),
        right: line(sideways && gap.x < 0.),
        bottom: line(upright && gap.y < 0.),
        left: line(sideways && gap.x > 0.),
    };
    let glow = if light < 0.09 {
        0.
    } else {
        (light * light * 52.).round() / 100.
    };
    (edges, glow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px, size};

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    }

    const WHITE: (f32, f32, f32, f32) = (300., 400., 832., 53.);

    fn white() -> Bounds<Pixels> {
        rect(WHITE.0, WHITE.1, WHITE.2, WHITE.3)
    }

    fn lit(stone: Bounds<Pixels>) -> (Edges<Pixels>, f32) {
        edge(stone, white(), light(stone, white()))
    }

    /// A stone as wide as the white, `gap` below it.
    fn below(gap: f32) -> Bounds<Pixels> {
        rect(300., 453. + gap, 832., 53.)
    }

    #[test]
    fn stones_sink_into_the_dark_away_from_the_white() {
        for (gap, expected) in [(3., 37), (190., 22), (5_000., 14)] {
            assert_eq!(gray(0., light(below(gap), white())), expected, "gap {gap}");
        }
        let above = rect(300., 344., 832., 53.);
        assert_eq!(gray(0., light(above, white())), 37);
    }

    #[test]
    fn a_stones_own_brightness_adds_to_the_light() {
        assert_eq!(gray(20., light(below(3.), white())), 57);
        assert_eq!(gray(-30., light(below(5_000.), white())), 6);
    }

    #[test]
    fn words_are_brightest_at_the_text_cursor_and_readable_everywhere() {
        let cursor = rect(640., 300., 9., 20.);
        let paragraph = |y| rect(300., y, 660., 54.);
        let gray = |y| reading_gray(reading(paragraph(y), cursor));
        assert_eq!(gray(280.), 0xf3f3f3);
        assert!(gray(280.) > gray(400.) && gray(400.) > gray(700.));
        assert_eq!(gray(9_000.), 0xb1b1b1);
    }

    #[test]
    fn stones_catch_the_light_on_the_side_that_faces_the_white() {
        let sides = |stone| {
            let (edges, _) = lit(stone);
            [edges.top, edges.right, edges.bottom, edges.left].map(f32::from)
        };
        assert_eq!(sides(below(3.)), [1., 0., 0., 0.]);
        assert_eq!(sides(rect(300., 344., 832., 53.)), [0., 0., 1., 0.]);
        assert_eq!(sides(rect(1135., 400., 80., 53.)), [0., 0., 0., 1.]);
        assert_eq!(sides(rect(217., 400., 80., 53.)), [0., 1., 0., 0.]);
        assert_eq!(sides(rect(1140., 461., 80., 53.)), [1., 0., 0., 1.]);
    }

    #[test]
    fn the_lit_edge_fades_out_with_the_light() {
        assert_eq!(lit(below(3.)).1, 0.5);
        assert!(lit(below(190.)).1 < 0.1);
        assert_eq!(lit(below(5_000.)).1, 0.);
    }
}
