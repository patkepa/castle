//! A single cancellable player belongs to the active scene. Only a visible
//! visitor has a frame, and the next one is drawn off the UI thread.
use super::Scene;
use crate::ui::media::svg::rendered_frame;
use gpui::{
    App, Bounds, Context, MouseDownEvent, Pixels, Render, RenderImage, Task, Window, canvas, point,
    prelude::*, px, size,
};
use live2d_portrait::{Player, attrea::Clip};
use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};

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

fn bounds(clip: Clip, area: Bounds<Pixels>, edge: Pixels) -> Bounds<Pixels> {
    let w = area.size.width;
    let h = area.size.height;
    let side = edge.min(w * 0.30).min(h * 0.32);
    let x = w - side;
    let y = h - side;
    let (offset, extent) = match clip {
        Clip::Left => (point(px(0.), y * 0.42), size(side, side)),
        Clip::Right | Clip::Caught => (point(x, y * 0.34), size(side, side)),
        Clip::Ceiling => (point(x * 0.72, px(0.)), size(side, side)),
        Clip::Sill | Clip::Perch => {
            // Leave room for the floating action at the trailing edge.
            let inset = (x * 0.22).max(px(86.)).min(x * 0.5);
            (point(x - inset, y), size(side, side))
        }
        Clip::Breach => {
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

#[derive(Clone, Copy, Default)]
struct Viewport {
    width: u32,
    pointer: Option<[f32; 2]>,
}

impl Viewport {
    fn measure(bounds: Bounds<Pixels>, window: &Window) -> Self {
        let width = f32::from(bounds.size.width).max(1.);
        let mouse = window.mouse_position();
        let pointer = (window.is_window_hovered()
            && mouse != point(px(0.), px(0.))
            && Bounds::new(point(px(0.), px(0.)), window.viewport_size()).contains(&mouse))
        .then(|| {
            let delta = mouse - bounds.center();
            [f32::from(delta.x) / width, f32::from(delta.y) / width]
        });
        Self {
            width: (width * window.scale_factor()).round() as u32,
            pointer,
        }
    }
}

pub(in crate::ui) struct AttreaView {
    pub(super) scene: Scene,
    playback: Player<Clip>,
    edge: Pixels,
    viewport: Rc<Cell<Viewport>>,
    frame: Option<Arc<RenderImage>>,
    task: Option<Task<()>>,
    knock: bool,
    position: usize,
    dismissed: bool,
}

impl AttreaView {
    pub(super) fn new(scene: Scene, edge: Pixels, delay: Duration, cx: &mut Context<Self>) -> Self {
        cx.on_release(|player, cx| player.clear(cx)).detach();
        let clip = match scene {
            Scene::Visit(_, clip) => clip,
            Scene::Welcome | Scene::Thinking => Clip::Idle,
            Scene::Speaking => Clip::Talk,
        };
        let mut player = Self {
            scene,
            playback: Player::new(clip),
            edge,
            viewport: Default::default(),
            frame: None,
            task: None,
            knock: false,
            dismissed: false,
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

    fn dismiss(&mut self, _: &mut Context<Self>) {
        self.dismissed = true;
    }

    fn finished(&mut self, cx: &mut Context<Self>) {
        if matches!(self.scene, Scene::Visit(..)) {
            self.clear(cx);
            self.position = (self.position + 1) % VISITS.len();
            self.play(VISITS[self.position], REST, cx);
            cx.notify();
        } else {
            self.play(Clip::Idle, Duration::ZERO, cx);
        }
    }

    fn play(&mut self, clip: Clip, delay: Duration, cx: &mut Context<Self>) {
        if matches!(self.scene, Scene::Visit(..)) {
            self.playback = Player::new(clip);
        } else {
            self.playback.play(clip);
        }
        self.dismissed = false;
        let clock = cx.background_executor().clone();
        let viewport = self.viewport.clone();
        self.task = Some(cx.spawn(async move |player, cx| {
            clock.timer(delay).await;
            let mut last = clock.now();
            loop {
                let now = clock.now();
                let delta = now.saturating_duration_since(last);
                last = now;
                let Ok(mut playback) = player.read_with(cx, |view, _| {
                    let mut playback = view.playback;
                    if view.dismissed {
                        playback.dismiss();
                    }
                    playback
                }) else {
                    return;
                };
                let view = viewport.get();
                let width = if view.width == 0 {
                    256
                } else {
                    view.width.clamp(96, 768)
                };
                let (frame, playback) = clock
                    .spawn(async move {
                        let frame = playback
                            .render(delta, width, view.pointer)
                            .expect("bounded portrait size")
                            .map(rendered_frame);
                        (frame, playback)
                    })
                    .await;
                let Some(frame) = frame else {
                    break;
                };
                if player
                    .update(cx, |view, cx| {
                        view.clear(cx);
                        view.frame = Some(frame);
                        view.playback = playback;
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

impl Render for AttreaView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = self.frame.clone();
        let clip = *self.playback.animation();
        let edge = self.edge;
        let actor = cx.weak_entity();
        let viewport = self.viewport.clone();
        let visiting = matches!(self.scene, Scene::Visit(..));
        // No hitbox. Reading, typing, scrolling, and approaching the character
        // all leave her in place. A direct click also reaches the page below.
        canvas(
            |_, _, _| (),
            move |area, _, window, _| {
                let bounds = bounds(clip, area, edge);
                viewport.set(Viewport::measure(bounds, window));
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
        let frame = rendered_frame(
            Player::new(Clip::Perch)
                .render(Duration::from_secs(10), 296, None)
                .unwrap()
                .unwrap(),
        );
        let bounds = Bounds::new(point(px(31.), px(43.)), size(px(148.), px(148.)));
        assert!(!hits_ink(
            &frame,
            bounds,
            bounds.origin + point(px(1.), px(1.))
        ));
        assert!(hits_ink(&frame, bounds, bounds.center()));
    }

    #[gpui::test]
    fn a_long_visit_can_be_dismissed_and_resumes_after_a_break(cx: &mut TestAppContext) {
        let scene = Scene::Visit(std::mem::discriminant(&Route::library_root()), Clip::Perch);
        let actor = cx.new(|cx| AttreaView::new(scene, px(148.), Duration::ZERO, cx));
        cx.run_until_parked();
        let advance = |cx: &TestAppContext, duration| {
            cx.executor().advance_clock(duration);
            cx.run_until_parked();
        };
        advance(cx, Duration::from_millis(100));
        assert!(actor.read_with(cx, |player, _| player.frame.is_some()));
        actor.update(cx, AttreaView::dismiss);
        advance(cx, Duration::from_millis(400));
        assert!(actor.read_with(cx, |player, _| player.frame.is_none()));
        advance(cx, REST);
        assert!(actor.read_with(cx, |player, _| player.frame.is_some()
            && *player.playback.animation() == Clip::Ceiling));
    }
}
