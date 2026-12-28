//! The castle standing on a page. Its rows slip to the side under the pointer
//! and, while something is unsettled, now and then by themselves.

use std::time::Duration;

use gpui::{
    App, Bounds, Context, IntoElement, MouseMoveEvent, Pixels, Point, RenderOnce, Task, Window,
    canvas, div, point, prelude::*, px, size,
};

use super::{Brick, GREEN, Glitch, MAGENTA, Place, WHITE, block::noise, castle};

/// The castle in the dark.
const UNLIT: u32 = 0x181818;
/// How high a row that slips is.
const ROW: f32 = 4.;
/// How far from the pointer rows still slip, and how far the closest ones go.
const REACH: f32 = 42.;
const SLIP: f32 = 56.;
const BEAT: Duration = Duration::from_millis(42);
/// The least room to the right of the castle, and the share of the page it can take.
const MARGIN: f32 = 30.;
const WIDEST: f32 = 0.54;
/// How tall the castle gets when it is alone.
const TALLEST: f32 = 430.;

impl Brick {
    /// The castle in the lower right of its parent.
    pub(in crate::ui) fn keep(&self, restless: bool) -> Keep {
        Keep {
            brick: self.clone(),
            restless,
            alone: false,
        }
    }

    /// The castle in the middle of its parent, with nothing else around it.
    pub(in crate::ui) fn castle(&self) -> Keep {
        Keep {
            alone: true,
            ..self.keep(false)
        }
    }
}

#[derive(IntoElement)]
pub(in crate::ui) struct Keep {
    brick: Brick,
    restless: bool,
    alone: bool,
}

/// Where the castle stands on its page.
fn stand(page: Bounds<Pixels>, alone: bool) -> Bounds<Pixels> {
    let (width, height) = (f32::from(page.size.width), f32::from(page.size.height));
    if alone {
        let tall = (height * 0.5).min(TALLEST).min(width * 0.8 / castle::SHAPE);
        let castle = size(px(tall * castle::SHAPE), px(tall));
        return Bounds::centered_at(page.center(), castle);
    }
    let tall = (height * 0.92).min(width * WIDEST / castle::SHAPE);
    let wide = tall * castle::SHAPE;
    let margin = MARGIN.max(width * 0.045);
    Bounds::new(
        page.bottom_right() - point(px(wide + margin), px(tall)),
        size(px(wide), px(tall)),
    )
}

/// How far the rows of the castle have slipped.
#[derive(Default)]
struct Slips {
    rows: Vec<f32>,
    /// How far down the castle the pointer is.
    pointer: Option<f32>,
    beat: u32,
    /// Beats until rows that slipped by themselves go back.
    hold: u32,
    ticking: Option<Task<()>>,
    waiting: Option<Task<()>>,
}

impl Slips {
    fn point_at(&mut self, at: Point<Pixels>, castle: Bounds<Pixels>, cx: &mut Context<Self>) {
        let near = Bounds::from_corners(
            castle.origin - point(px(14.), px(10.)),
            castle.bottom_right() + point(px(14.), px(0.)),
        );
        self.pointer = near
            .contains(&at)
            .then(|| f32::from(at.y - castle.origin.y));
        if self.pointer.is_some() {
            self.start(cx);
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if self.ticking.is_some() || cx.reduce_motion() {
            return;
        }
        self.ticking = Some(cx.spawn(async move |slips, cx| {
            loop {
                let going = slips.update(cx, |slips, cx| {
                    cx.notify();
                    slips.tick()
                });
                if !going.unwrap_or_default() {
                    break;
                }
                cx.background_executor().timer(BEAT).await;
            }
            let _ = slips.update(cx, |slips, _| slips.ticking = None);
        }));
    }

    /// Moves the rows on. True while any of them is out of place.
    fn tick(&mut self) -> bool {
        self.beat = self.beat.wrapping_add(1) % 10_000;
        self.hold = self.hold.saturating_sub(1);
        if self.rows.is_empty() {
            self.rows = vec![0.; 256];
        }
        let beat = self.beat as f32;
        for (i, slip) in self.rows.iter_mut().enumerate() {
            let i = i as f32;
            let near = self
                .pointer
                .map_or(0., |pointer| 1. - ((i + 0.5) * ROW - pointer).abs() / REACH);
            if near > 0. {
                let chance = noise(i * 3. + beat * 7.);
                let far = noise(i * 5. + beat * 11.) * 2. - 1.;
                *slip = if chance < 0.7 {
                    (far * SLIP * near).round()
                } else {
                    0.
                };
            } else if self.hold == 0 {
                *slip = if slip.abs() < 2. { 0. } else { *slip * 0.35 };
            }
        }
        self.pointer.is_some() || self.hold > 0 || self.rows.iter().any(|slip| *slip != 0.)
    }

    /// Lets a few rows slip once.
    fn slip(&mut self, cx: &mut Context<Self>) {
        self.tick();
        let seed = self.beat as f32;
        let first = 8 + (noise(seed) * 56.) as usize;
        let count = 3 + (noise(seed + 1.) * 6.) as usize;
        let side = if noise(seed + 2.) < 0.5 { -1. } else { 1. };
        let far = side * (7. + noise(seed + 3.) * 15.);
        for (i, slip) in self.rows.iter_mut().skip(first).take(count).enumerate() {
            *slip = if i % 2 == 1 { far } else { far * 0.55 };
        }
        self.hold = 3;
        self.start(cx);
    }

    fn set_restless(&mut self, restless: bool, cx: &mut Context<Self>) {
        if restless == self.waiting.is_some() {
            return;
        }
        self.waiting = restless.then(|| {
            cx.spawn(async move |slips, cx| {
                let mut seed = 0.;
                loop {
                    seed += 1.;
                    let pause = Duration::from_millis(2_400 + (noise(seed) * 3_200.) as u64);
                    cx.background_executor().timer(pause).await;
                    if slips.update(cx, |slips, cx| slips.slip(cx)).is_err() {
                        break;
                    }
                }
            })
        });
    }
}

impl RenderOnce for Keep {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let slips = window.use_state(cx, |_, _| Slips::default());
        let amount = Glitch::current(cx).amount();
        let active = window.is_window_active() && amount > 0.;
        slips.update(cx, |slips, cx| {
            if active {
                slips.set_restless(self.restless, cx);
            } else {
                *slips = Slips::default();
            }
        });
        let place = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
        let (measured, brick, alone) = (place.clone(), self.brick.clone(), self.alone);
        let (pointed, drawn) = (slips.clone(), slips);
        div()
            .absolute()
            .inset_0()
            .on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
                if active {
                    let castle = place.get();
                    pointed.update(cx, |slips, cx| slips.point_at(event.position, castle, cx));
                }
            })
            .child(
                canvas(
                    move |bounds, window, cx| {
                        brick.know_castle(cx);
                        let castle = stand(bounds, alone);
                        measured.set(castle);
                        brick.offer(Place::Castle, castle, window);
                        castle
                    },
                    move |_, castle, window, cx| {
                        let lit = self.brick.rests_on(&Place::Castle) && !self.brick.failing();
                        if lit && self.brick.0.borrow().away {
                            castle::outline(castle, window, cx);
                        } else {
                            let slips = &drawn.read(cx).rows;
                            paint(castle, slips, lit, amount, window, cx);
                        }
                    },
                )
                .size_full(),
            )
    }
}

fn paint(
    castle: Bounds<Pixels>,
    slips: &[f32],
    lit: bool,
    amount: f32,
    window: &mut Window,
    cx: &App,
) {
    let color = if lit { WHITE } else { UNLIT };
    let across = |first: usize, end: usize| {
        let y = |row: usize| (castle.top() + px(row as f32 * ROW)).min(castle.bottom());
        // Slipped rows need room at the sides.
        Bounds::from_corners(
            point(castle.left() - px(SLIP * amount + 10.), y(first)),
            point(castle.right() + px(SLIP * amount + 10.), y(end)),
        )
    };
    let rows = (f32::from(castle.size.height) / ROW).ceil() as usize;
    let mut settled = 0;
    for row in 0..rows {
        let slip = slips.get(row).copied().unwrap_or_default() * amount;
        if slip == 0. || !lit {
            continue;
        }
        if settled < row {
            castle::paint(castle, across(settled, row), color, window, cx);
        }
        settled = row + 1;
        let fringe = (slip.abs() * 0.22).clamp(1.5, 7.) * slip.signum();
        for (color, x) in [
            (MAGENTA, slip - fringe),
            (GREEN, slip + fringe),
            (WHITE, slip),
        ] {
            let moved = castle + point(px(x), px(0.));
            castle::paint(moved, across(row, row + 1), color, window, cx);
        }
    }
    if settled < rows {
        castle::paint(castle, across(settled, rows), color, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(240.), px(48.)), size(px(width), px(height)))
    }

    #[test]
    fn the_castle_stands_at_the_foot_of_its_page_and_leaves_room_for_words() {
        for (width, height) in [(1_200., 372.), (700., 372.), (1_480., 640.), (420., 300.)] {
            let page = page(width, height);
            let castle = stand(page, false);
            assert_eq!(castle.bottom(), page.bottom());
            assert!(castle.right() <= page.right() - px(MARGIN));
            assert!(castle.size.width <= px(width * WIDEST + 0.1));
            assert!(castle.top() > page.top());
        }
    }

    #[test]
    fn a_castle_alone_stands_in_the_middle_of_its_page() {
        for (width, height) in [(1_434., 806.), (369., 760.), (1_000., 1_300.)] {
            let page = page(width, height);
            let castle = stand(page, true);
            let off = castle.center() - page.center();
            assert!(off.x.abs() < px(0.1) && off.y.abs() < px(0.1), "{off:?}");
            assert!(castle.size.width < page.size.width && castle.size.height <= px(430.));
        }
    }

    #[test]
    fn rows_slip_near_the_pointer_and_go_back_after_it() {
        let mut slips = Slips {
            pointer: Some(200.),
            ..Default::default()
        };
        assert!(slips.tick());
        let slipped = |slips: &Slips| {
            let rows = slips.rows.iter().enumerate();
            rows.filter(|(_, slip)| **slip != 0.)
                .map(|(row, _)| row)
                .collect::<Vec<_>>()
        };
        let rows = slipped(&slips);
        assert!(rows.len() > 5, "{rows:?}");
        assert!(rows.iter().all(|row| (39..=60).contains(row)), "{rows:?}");
        slips.pointer = None;
        let beats = (0..10).take_while(|_| slips.tick()).count();
        assert!(beats < 6, "{beats}");
        assert!(slipped(&slips).is_empty());
    }
}
