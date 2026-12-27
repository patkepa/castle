//! Timings and transitions shared by Castle's views.

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    Animation, AnimationExt, App, Bounds, Div, Pixels, SpringAnimation, SpringConfig, SpringState,
    Window, canvas, div, ease_out_quint, fill, prelude::*, px, rgb,
};

use crate::theme::{ACCENT, ACTIVE, LINE};

/// Critically damped, so a panel never swings past its edge.
pub(super) const PANEL_SLIDE: SpringConfig = SpringConfig::new(600., 49., 1.);
pub(super) const POPOVER: SpringConfig = SpringConfig::new(1600., 80., 1.);
const SELECTION: SpringConfig = SpringConfig::new(1225., 70., 1.);
pub(super) const FADE: Duration = Duration::from_millis(150);
pub(super) const TRAVEL: Duration = Duration::from_millis(280);
pub(super) const HIGHLIGHT: Duration = Duration::from_millis(720);

#[cfg(test)]
pub(super) fn advance_frame(cx: &mut gpui::VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

/// A location hint that doesn't affect text layout, selection or scrolling.
pub(super) fn destination_tint(start: Instant, window: &Window, cx: &App) -> Option<gpui::Rgba> {
    let elapsed = cx.background_executor().now().duration_since(start);
    if elapsed >= HIGHLIGHT || cx.reduce_motion() {
        return None;
    }
    window.request_animation_frame();
    let t = elapsed.as_secs_f32() / HIGHLIGHT.as_secs_f32();
    Some(rgb(ACCENT).opacity(0.28 * (1. - gpui::ease_in_out(t))))
}

/// Keep one outgoing value for a short transition. Window state is scoped
/// to the calling renderer and is discarded as soon as the page goes away.
#[track_caller]
pub(super) fn change<T: Clone + PartialEq + 'static>(
    key: T,
    duration: Duration,
    window: &mut Window,
    cx: &mut App,
) -> Option<(T, f32)> {
    let now = cx.background_executor().now();
    let state = window.use_state(cx, |_, _| (key.clone(), None::<(T, Instant)>));
    if state.read(cx).0 == key && state.read(cx).1.is_none() {
        return None;
    }
    let reduce = cx.reduce_motion();
    state.update(cx, |(current, previous), _| {
        if *current != key {
            *previous = Some((std::mem::replace(current, key), now));
        }
        let (old, start) = previous.as_ref()?;
        let t = now.duration_since(*start).as_secs_f32() / duration.as_secs_f32();
        if reduce || t >= 1. {
            *previous = None;
            return None;
        }
        window.request_animation_frame();
        Some((old.clone(), t))
    })
}

/// Keep the content laid out at full width while the page gives up space
/// for it. A closing panel releases its controls as soon as it is dismissed.
pub(super) fn inspector(
    id: &'static str,
    width: f32,
    background: u32,
    content: Option<impl IntoElement + 'static>,
) -> impl IntoElement {
    inspector_with_exit(id, width, background, content, None)
}

/// The outgoing view is clipped to the spring's current width, but never
/// contributes to its target. Reopening immediately replaces the exit layer.
pub(super) fn inspector_with_exit(
    id: &'static str,
    width: f32,
    background: u32,
    content: Option<impl IntoElement + 'static>,
    exit: Option<Div>,
) -> impl IntoElement {
    let target = if content.is_some() { width } else { 0. };
    div().relative().flex_none().overflow_hidden().with_spring(
        id,
        SpringAnimation::new(PANEL_SLIDE)
            .to(target)
            .with_epsilon(0.5),
        move |slot, width| {
            slot.w(px(width.round()))
                .when(width > 0. || content.is_some(), |slot| {
                    let panel = div().absolute().top_0().bottom_0().left_0().flex();
                    slot.child(if let Some(content) = content {
                        panel.child(content)
                    } else {
                        panel
                            .w_full()
                            .bg(rgb(background))
                            .border_l_1()
                            .border_color(rgb(LINE))
                            .children(exit)
                    })
                })
        },
    )
}

/// Short travel for floating inspectors. No change to the viewport below.
pub(super) fn floating_panel<E: Styled + IntoElement + 'static>(
    id: &'static str,
    panel: E,
    inset: Pixels,
) -> impl IntoElement {
    panel.with_spring(
        id,
        SpringAnimation::new(PANEL_SLIDE)
            .to(1_f32)
            .from(0.)
            .with_epsilon(0.004),
        move |panel, shown| panel.right(inset - px(36. * (1. - shown))).opacity(shown),
    )
}

pub(super) fn popover<E: Styled + IntoElement + 'static>(
    id: &'static str,
    surface: E,
) -> impl IntoElement {
    surface.with_animation(
        id,
        Animation::new(FADE).with_easing(ease_out_quint()),
        |surface, shown| {
            surface
                .opacity(shown)
                .relative()
                .top(px(-5. * (1. - shown)))
        },
    )
}

/// A spring for elements whose position is also needed outside their own
/// layout, e.g. by the toggle in the top bar, or to unmount a closing panel.
#[derive(Default)]
pub(super) struct Reveal {
    spring: SpringState,
    drawn_at: Option<Instant>,
}

impl Reveal {
    pub(super) fn seek(&mut self, shown: f32) {
        self.spring = SpringState {
            position: shown.clamp(0., 1.),
            velocity: 0.,
        };
        self.drawn_at = None;
    }

    pub(super) fn advance(
        &mut self,
        config: SpringConfig,
        open: bool,
        snap: bool,
        now: Instant,
    ) -> bool {
        let target = if open { 1. } else { 0. };
        if let Some(drawn) = self.drawn_at {
            let elapsed = now.saturating_duration_since(drawn).as_secs_f32();
            self.spring = config.step(self.spring, target, elapsed);
        }
        if snap || config.is_settled(self.spring, target, 0.004) {
            self.spring = SpringState {
                position: target,
                velocity: 0.,
            };
            self.drawn_at = None;
            return false;
        }
        self.drawn_at = Some(now);
        true
    }

    pub(super) fn shown(&self) -> f32 {
        self.spring.position.clamp(0., 1.)
    }
}

/// Paint a single moving background behind a row of buttons. Animate the
/// index so resizing the window or switching to icons immediately uses the
/// new button positions. The buttons themselves never leave their hit areas.
pub(super) fn selection(id: &'static str, buttons: Div, selected: Option<usize>) -> Div {
    selection_at(id, buttons, selected.map(|index| index as f32))
}

pub(super) fn selection_at(id: &'static str, buttons: Div, selected: Option<f32>) -> Div {
    let Some(selected) = selected else {
        return buttons;
    };
    let bounds = Rc::new(Cell::new(Vec::new()));
    let measured = bounds.clone();
    let buttons = buttons.on_children_prepainted(move |children, _, _| measured.set(children));
    div()
        .relative()
        .flex()
        .flex_none()
        .child(div().absolute().inset_0().with_spring(
            id,
            SpringAnimation::new(SELECTION).to(selected),
            move |layer, position| {
                layer.child(
                    canvas(
                        |_, _, _| (),
                        move |_, _, window, _| {
                            if let Some(rect) = highlight(&bounds.take(), position) {
                                window.paint_quad(fill(rect, rgb(ACTIVE)).corner_radii(px(6.)));
                            }
                        },
                    )
                    .size_full(),
                )
            },
        ))
        .child(buttons)
}

fn highlight(buttons: &[Bounds<Pixels>], position: f32) -> Option<Bounds<Pixels>> {
    let position = position.clamp(0., buttons.len().checked_sub(1)? as f32);
    let mut rect = buttons[position.floor() as usize];
    let next = buttons[position.ceil() as usize];
    rect.origin.x += (next.origin.x - rect.origin.x) * position.fract();
    rect.size.width += (next.size.width - rect.size.width) * position.fract();
    Some(rect)
}
