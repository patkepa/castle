//! Only the current take is decoded. The view and its timer live exactly as
//! long as their scene, including when a chat panel replaces an edge visit.
use std::{
    io::Cursor,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, Context, MouseDownEvent, MouseMoveEvent, Pixels, Render, RenderImage, ScrollEvent,
    Task, Window, canvas, img, point, prelude::*, px, size,
};

use super::{Scene, portrait};
use crate::ui::media::image_decode::decode_webp_animation;

pub(super) const REST: Duration = Duration::from_secs(95);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum Clip {
    Left,
    Right,
    Ceiling,
    Sill,
    Breach,
    Caught,
    Idle,
    Talk,
    Wink,
    Knock,
}

impl Clip {
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::Left => include_bytes!("../../../assets/attrea/left.webp"),
            Self::Right => include_bytes!("../../../assets/attrea/right.webp"),
            Self::Ceiling => include_bytes!("../../../assets/attrea/ceiling.webp"),
            Self::Sill => include_bytes!("../../../assets/attrea/sill.webp"),
            Self::Breach => include_bytes!("../../../assets/attrea/breach.webp"),
            Self::Caught => include_bytes!("../../../assets/attrea/caught.webp"),
            Self::Idle => include_bytes!("../../../assets/attrea/idle.webp"),
            Self::Talk => include_bytes!("../../../assets/attrea/talk.webp"),
            Self::Wink => include_bytes!("../../../assets/attrea/wink.webp"),
            Self::Knock => include_bytes!("../../../assets/attrea/knock.webp"),
        }
    }

    fn next(self) -> (Self, Duration) {
        match self {
            Self::Left => (Self::Ceiling, REST),
            Self::Ceiling => (Self::Caught, REST),
            Self::Caught => (Self::Sill, REST),
            Self::Sill => (Self::Right, REST),
            Self::Right => (Self::Breach, REST),
            Self::Breach => (Self::Left, REST),
            Self::Talk => (Self::Talk, Duration::ZERO),
            Self::Wink | Self::Knock => (Self::Idle, Duration::ZERO),
            Self::Idle => (Self::Idle, Duration::from_secs(8)),
        }
    }

    /// The clip is attached to the viewport, never to the zoomed board or
    /// scrolling page. Keep the centre clear for reading and composing.
    fn bounds(self, area: Bounds<Pixels>, edge: Pixels) -> Bounds<Pixels> {
        let w = area.size.width;
        let h = area.size.height;
        let side = edge.min(w * 0.30).min(h * 0.32);
        let x = w - side;
        let y = h - side;
        let (offset, extent) = match self {
            Self::Left => (point(px(0.), y * 0.42), size(side, side)),
            Self::Right | Self::Caught => (point(x, y * 0.38), size(side, side)),
            Self::Ceiling => (point(x * 0.72, px(0.)), size(side, side)),
            Self::Sill => (point(x * 0.78, y), size(side, side)),
            Self::Breach => {
                let width = side * 1.48;
                (
                    point(w - width - px(16.), h - width * 0.5 - px(12.)),
                    size(width, width * 0.5),
                )
            }
            _ => return area,
        };
        Bounds::new(area.origin + offset, extent)
    }
}

pub(in crate::ui) struct Player {
    pub(super) scene: Scene,
    clip: Clip,
    edge: Pixels,
    frame: Option<Arc<RenderImage>>,
    task: Option<Task<()>>,
    knock: bool,
    quiet_until: Instant,
}

impl Player {
    pub(super) fn new(scene: Scene, edge: Pixels, delay: Duration, cx: &mut Context<Self>) -> Self {
        cx.on_release(|player, cx| player.clear(cx)).detach();
        let clip = match scene {
            Scene::Visit(_, clip) => clip,
            Scene::Welcome | Scene::Thinking => Clip::Idle,
            Scene::Speaking => Clip::Talk,
        };
        let mut player = Self {
            scene,
            clip,
            edge,
            frame: None,
            task: None,
            knock: false,
            quiet_until: cx.background_executor().now(),
        };
        player.play(clip, delay, cx);
        player
    }

    fn clear(&mut self, cx: &mut App) {
        if let Some(frame) = self.frame.take() {
            cx.drop_image(frame, None);
        }
    }

    pub(super) fn greet(&mut self, cx: &mut Context<Self>) {
        self.play(
            if self.knock { Clip::Knock } else { Clip::Wink },
            Duration::ZERO,
            cx,
        );
        self.knock = !self.knock;
    }

    pub(super) fn retreat(&mut self, cx: &mut Context<Self>) {
        self.quiet_until = cx.background_executor().now() + REST;
        if self.frame.is_some() {
            self.clear(cx);
            let (next, delay) = self.clip.next();
            self.play(next, delay, cx);
            cx.notify();
        }
    }

    fn play(&mut self, clip: Clip, delay: Duration, cx: &mut Context<Self>) {
        self.clip = clip;
        let clock = cx.background_executor().clone();
        self.task = Some(cx.spawn(async move |player, cx| {
            clock.timer(delay).await;
            // Events during the rest period extend it without allocating a
            // fresh timer on every keystroke or scroll event.
            loop {
                let Ok(until) = player.read_with(cx, |player, _| player.quiet_until) else {
                    return;
                };
                let remaining = until.saturating_duration_since(clock.now());
                if remaining.is_zero() {
                    break;
                }
                clock.timer(remaining).await;
            }
            let decoded = clock
                .spawn(async move { decode_webp_animation(Cursor::new(clip.bytes())) })
                .await;
            let Ok(Some(decoded)) = decoded else { return };
            let (next, pause) = clip.next();
            loop {
                let mut end = clock.now();
                for frame in decoded.render_images() {
                    end += Duration::from(frame.delay(0));
                    if end <= clock.now() {
                        continue;
                    }
                    if !matches!(
                        player.update(cx, |player, cx| {
                            if player.quiet_until > clock.now() {
                                player.play(clip, REST, cx);
                                return false;
                            }
                            player.clear(cx);
                            player.frame = Some(frame.clone());
                            cx.notify();
                            true
                        }),
                        Ok(true)
                    ) {
                        return;
                    }
                    clock
                        .timer(end.saturating_duration_since(clock.now()))
                        .await;
                }
                if next != clip {
                    break;
                }
                clock.timer(pause).await;
            }
            let _ = player.update(cx, |player, cx| {
                if matches!(player.scene, Scene::Visit(..)) {
                    player.retreat(cx);
                } else {
                    player.play(next, pause, cx);
                }
            });
        }));
    }
}

impl Render for Player {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !matches!(self.scene, Scene::Visit(..)) {
            return match &self.frame {
                Some(frame) => img(frame.clone()).size_full().into_any_element(),
                None => portrait(32.).size_full().into_any_element(),
            };
        }
        let frame = self.frame.clone();
        let clip = self.clip;
        let edge = self.edge;
        let actor = cx.weak_entity();
        // Paint without adding a hitbox. The gesture that dismisses her is
        // still delivered to the card, link, pen or control underneath.
        canvas(
            |_, _, _| (),
            move |area, _, window, _| {
                let press = actor.clone();
                window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                    if phase.capture() {
                        let _ = press.update(cx, Self::retreat);
                    }
                });
                let scroll = actor.clone();
                window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                    if phase.capture() {
                        let _ = scroll.update(cx, Self::retreat);
                    }
                });
                let Some(frame) = frame else { return };
                let bounds = clip.bounds(area, edge);
                let near = bounds.dilate(px(8.));
                if !near.contains(&window.mouse_position()) {
                    let _ = window.paint_image(bounds, bounds, Default::default(), frame, 0, false);
                }
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() && near.contains(&event.position) {
                        let _ = actor.update(cx, Self::retreat);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .size_full()
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::Route;
    use gpui::TestAppContext;

    #[test]
    fn native_clips_have_timed_transparent_frames() {
        for clip in [
            Clip::Sill,
            Clip::Left,
            Clip::Right,
            Clip::Ceiling,
            Clip::Breach,
            Clip::Caught,
            Clip::Idle,
            Clip::Wink,
            Clip::Knock,
            Clip::Talk,
        ] {
            let image = decode_webp_animation(Cursor::new(clip.bytes()))
                .unwrap()
                .unwrap();
            let frames = image.render_images();
            assert!(frames.len() > 10);
            assert!(
                frames
                    .iter()
                    .all(|frame| Duration::from(frame.delay(0)) >= Duration::from_millis(10))
            );
            let bytes = frames[frames.len() / 2].as_bytes(0).unwrap();
            let (pixels, _) = bytes.as_chunks::<4>();
            assert!(pixels.iter().any(|pixel| pixel[3] == 0));
            assert!(pixels.iter().any(|pixel| pixel[3] == 255));
        }
    }

    #[gpui::test]
    fn input_interrupts_a_visit_and_postpones_the_next_one(cx: &mut TestAppContext) {
        let scene = Scene::Visit(std::mem::discriminant(&Route::Tasks), Clip::Caught);
        let actor = cx.new(|cx| Player::new(scene, px(120.), Duration::ZERO, cx));
        cx.run_until_parked();
        assert!(actor.read_with(cx, |actor, _| actor.frame.is_some()));
        actor.update(cx, Player::retreat);
        cx.run_until_parked();
        cx.executor().advance_clock(REST / 2);
        actor.update(cx, Player::retreat);
        cx.executor().advance_clock(REST / 2);
        cx.run_until_parked();
        assert!(actor.read_with(cx, |actor, _| actor.frame.is_none()));
        cx.executor().advance_clock(REST / 2);
        cx.run_until_parked();
        assert!(actor.read_with(cx, |actor, _| actor.frame.is_some()
            && actor.clip == Clip::Sill));
    }
}
