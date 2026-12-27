//! A single cancellable player belongs to the active scene. Only a visible
//! visitor has a frame, and the next one is drawn off the UI thread.
use super::{
    Scene,
    motion::{Clip, Tracking, ease},
    rig,
};
use gpui::{
    App, Bounds, Context, MouseDownEvent, Pixels, Render, RenderImage, Task, Window, canvas, point,
    prelude::*, px, size,
};
use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) const REST: Duration = Duration::from_secs(55);
const VISITS: &[Clip] = &[
    Clip::Left,
    Clip::Perch,
    Clip::Ceiling,
    Clip::Caught,
    Clip::Perch,
    Clip::Sill,
    Clip::Right,
    Clip::Perch,
    Clip::Breach,
];

impl Clip {
    fn bounds(self, area: Bounds<Pixels>, edge: Pixels) -> Bounds<Pixels> {
        let w = area.size.width;
        let h = area.size.height;
        let side = edge.min(w * 0.30).min(h * 0.32);
        let x = w - side;
        let y = h - side;
        let (offset, extent) = match self {
            Self::Left => (point(px(0.), y * 0.42), size(side, side)),
            Self::Right | Self::Caught => (point(x, y * 0.34), size(side, side)),
            Self::Ceiling => (point(x * 0.72, px(0.)), size(side, side)),
            Self::Sill | Self::Perch => {
                // Leave room for the floating action at the trailing edge.
                let inset = (x * 0.22).max(px(86.)).min(x * 0.5);
                (point(x - inset, y), size(side, side))
            }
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

#[derive(Clone, Copy, Default)]
struct Viewport {
    width: u32,
    pointer: Option<[f32; 2]>,
}

impl Viewport {
    fn measure(clip: Clip, bounds: Bounds<Pixels>, window: &Window) -> Self {
        let width = f32::from(bounds.size.width).max(1.);
        let mouse = window.mouse_position();
        let pointer = (window.is_window_hovered()
            && mouse != point(px(0.), px(0.))
            && Bounds::new(point(px(0.), px(0.)), window.viewport_size()).contains(&mouse))
        .then(|| {
            let delta = mouse - bounds.center();
            // The breach shows a cropped band of the square model.
            let crop = if clip == Clip::Breach { 0.0625 } else { 0. };
            [
                f32::from(delta.x) / width,
                f32::from(delta.y) / width + crop,
            ]
        });
        Self {
            width: (width * window.scale_factor()).round() as u32,
            pointer,
        }
    }
}

pub(in crate::ui) struct Player {
    pub(super) scene: Scene,
    clip: Clip,
    edge: Pixels,
    viewport: Rc<Cell<Viewport>>,
    frame: Option<Arc<RenderImage>>,
    task: Option<Task<()>>,
    knock: bool,
    position: usize,
    tracking: Tracking,
    dismissed: Option<Instant>,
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
            viewport: Default::default(),
            frame: None,
            task: None,
            knock: false,
            dismissed: None,
            tracking: Tracking::default(),
            position: VISITS
                .iter()
                .position(|&take| take == clip)
                .unwrap_or_default(),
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

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.dismissed
            .get_or_insert_with(|| cx.background_executor().now());
    }

    fn finished(&mut self, cx: &mut Context<Self>) {
        if matches!(self.scene, Scene::Visit(..)) {
            self.clear(cx);
            self.tracking = Tracking::default();
            self.position = (self.position + 1) % VISITS.len();
            self.play(VISITS[self.position], REST, cx);
            cx.notify();
        } else {
            self.play(Clip::Idle, Duration::ZERO, cx);
        }
    }

    fn play(&mut self, clip: Clip, delay: Duration, cx: &mut Context<Self>) {
        self.clip = clip;
        self.dismissed = None;
        let clock = cx.background_executor().clone();
        let viewport = self.viewport.clone();
        let mut tracking = self.tracking;
        self.task = Some(cx.spawn(async move |player, cx| {
            clock.timer(delay).await;
            let start = clock.now();
            let mut last = start;
            loop {
                let now = clock.now();
                let age = now.saturating_duration_since(start).as_secs_f32();
                let Ok(dismissed) = player.read_with(cx, |player, _| player.dismissed) else {
                    return;
                };
                let opacity = dismissed.map_or(1., |time| {
                    1. - ease(now.saturating_duration_since(time).as_secs_f32(), 0., 0.35)
                });
                if age >= clip.duration() || opacity <= 0. {
                    break;
                }
                let view = viewport.get();
                let dt = now.saturating_duration_since(last).as_secs_f32();
                last = now;
                let (frame, follow) = clock
                    .spawn(async move {
                        let mut pose = clip.pose(age);
                        tracking.follow(&mut pose, view.pointer, dt);
                        let width = if view.width == 0 {
                            256
                        } else {
                            view.width.clamp(96, 768)
                        };
                        (rig::frame(clip, &pose, width, opacity), tracking)
                    })
                    .await;
                tracking = follow;
                if player
                    .update(cx, |player, cx| {
                        player.clear(cx);
                        player.frame = Some(frame);
                        player.tracking = tracking;
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
                let elapsed = clock.now().saturating_duration_since(now);
                clock
                    .timer(Duration::from_millis(33).saturating_sub(elapsed))
                    .await;
            }
            let _ = player.update(cx, Self::finished);
        }));
    }
}

fn hits_ink(frame: &RenderImage, bounds: Bounds<Pixels>, at: gpui::Point<Pixels>) -> bool {
    if !bounds.contains(&at) {
        return false;
    }
    let size = frame.size(0);
    let offset = at - bounds.origin;
    let x = (f32::from(offset.x) / f32::from(bounds.size.width) * size.width.0 as f32) as usize;
    let y = (f32::from(offset.y) / f32::from(bounds.size.height) * size.height.0 as f32) as usize;
    let alpha = (y * size.width.0 as usize + x) * 4 + 3;
    frame
        .as_bytes(0)
        .and_then(|pixels| pixels.get(alpha))
        .is_some_and(|&a| a > 64)
}

impl Render for Player {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = self.frame.clone();
        let clip = self.clip;
        let edge = self.edge;
        let actor = cx.weak_entity();
        let viewport = self.viewport.clone();
        let visiting = matches!(self.scene, Scene::Visit(..));
        // No hitbox. Reading, typing, scrolling, and approaching the character
        // all leave her in place. A direct click also reaches the page below.
        canvas(
            |_, _, _| (),
            move |area, _, window, _| {
                let bounds = clip.bounds(area, edge);
                viewport.set(Viewport::measure(clip, bounds, window));
                let Some(frame) = frame else { return };
                let _ =
                    window.paint_image(bounds, bounds, Default::default(), frame.clone(), 0, false);
                if visiting {
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                        if phase.capture() && hits_ink(&frame, bounds, event.position) {
                            let _ = actor.update(cx, Self::dismiss);
                        }
                    });
                }
            },
        )
        .when(visiting, |actor| actor.absolute().inset_0())
        .size_full()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::Route;
    use gpui::TestAppContext;

    #[test]
    fn only_a_click_on_visible_ink_can_dismiss_attrea() {
        let pose = Clip::Perch.pose(10.);
        let frame = rig::frame(Clip::Perch, &pose, 296, 1.);
        let bounds = Bounds::new(point(px(31.), px(43.)), size(px(148.), px(148.)));
        assert!(!hits_ink(
            &frame,
            bounds,
            bounds.origin + point(px(1.), px(1.))
        ));
        assert!(hits_ink(&frame, bounds, bounds.center()));
    }

    #[test]
    fn visits_linger_blink_and_leave_the_surface_clear() {
        for &clip in VISITS {
            let time = if clip == Clip::Perch { 56. } else { 12. };
            let visible = |age| {
                let image = rig::frame(clip, &clip.pose(age), 160, 1.);
                image
                    .as_bytes(0)
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|px| px[3] > 0)
                    .count()
            };
            assert!(visible(time) > 500, "{clip:?}");
            assert_eq!(visible(clip.duration()), 0, "{clip:?}");
        }
        assert!(Clip::Perch.pose(3.9).lids[0] < 0.2);
        assert!(Clip::Perch.pose(4.5).lids[0] > 0.9);
    }

    #[gpui::test]
    fn a_long_visit_can_be_dismissed_and_resumes_after_a_break(cx: &mut TestAppContext) {
        let scene = Scene::Visit(std::mem::discriminant(&Route::library_root()), Clip::Perch);
        let actor = cx.new(|cx| Player::new(scene, px(148.), Duration::ZERO, cx));
        cx.run_until_parked();
        let advance = |cx: &TestAppContext, duration| {
            cx.executor().advance_clock(duration);
            cx.run_until_parked();
        };
        advance(cx, Duration::from_millis(100));
        assert!(actor.read_with(cx, |player, _| player.frame.is_some()));
        actor.update(cx, Player::dismiss);
        advance(cx, Duration::from_millis(400));
        assert!(actor.read_with(cx, |player, _| player.frame.is_none()));
        advance(cx, REST);
        assert!(actor.read_with(cx, |player, _| player.frame.is_some()
            && player.clip == Clip::Ceiling));
    }
}
