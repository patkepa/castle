//! An iPad workspace follows a three-finger drag. Only release may navigate,
//! so a peek never opens a document, changes history or triggers a save.
use crate::{
    theme::{ACCENT_HOVER, LINE, NAV, TEXT_SECONDARY},
    ui::{CastleApp, icons::icon, motion},
};
#[cfg(any(target_os = "ios", test))]
use gpui::TouchPhase;
use gpui::{Context, Div, SpringState, Window, div, prelude::*, px, rgb};
use std::time::Instant;

#[derive(Clone, Copy)]
pub(super) struct Swipe {
    slide: SpringState,
    released: Option<Instant>,
    arriving: bool,
}

impl Swipe {
    pub(super) fn preview(self) -> f32 {
        if self.arriving {
            return 0.;
        }
        (self.slide.position / 108.).clamp(-1., 1.)
    }
}

#[cfg(any(target_os = "ios", test))]
fn commits(dx: f32, velocity: f32, width: f32) -> bool {
    // A flick can finish a shorter drag. A deliberate reversal brakes it.
    let threshold = (width * 0.1).clamp(56., 112.);
    let speed = velocity * dx.signum();
    dx.abs() >= 24. && speed > -350. && (dx.abs() >= threshold || speed >= 650.)
}

impl CastleApp {
    #[cfg(any(target_os = "ios", test))]
    pub(in crate::ui) fn can_swipe_apps(&self) -> bool {
        self.on_tablet() && self.adjacent_app(1).is_some() && self.tablet.back.is_none()
    }

    /// Return the departure position for UIKit's outgoing snapshot, or zero
    /// if the current workspace stays on screen.
    #[cfg(any(target_os = "ios", test))]
    pub(in crate::ui) fn swipe_workspace(
        &mut self,
        phase: TouchPhase,
        dx: f32,
        velocity: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> f32 {
        if phase != TouchPhase::Started && self.tablet.swipe.is_none_or(|s| s.released.is_some()) {
            return 0.;
        }
        cx.notify();
        if !self.can_swipe_apps() {
            self.tablet.swipe = None;
            return 0.;
        }
        let width = f32::from(window.viewport_size().width);
        let limit = (width * 0.38).clamp(1., 240.);
        let offset = if cx.reduce_motion() {
            0.
        } else if phase == TouchPhase::Cancelled {
            // UIKit may reset its translation when interrupted.
            self.tablet.swipe.map_or(0., |s| s.slide.position)
        } else {
            limit * (dx / limit).tanh()
        };
        let released = matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled);
        // Navigation can be refused, e.g. by an unsaved form. In that case
        // the current workspace returns just as it does on cancellation.
        let arriving = phase == TouchPhase::Ended
            && commits(dx, velocity, width)
            && self.step_app_tab(if dx < 0. { 1 } else { -1 }, window, cx);
        let position = if arriving {
            -offset.signum() * (width * 0.14).min(144.)
        } else {
            offset
        };
        self.tablet.swipe = (!released || !cx.reduce_motion()).then_some(Swipe {
            slide: SpringState {
                position,
                velocity: 0.,
            },
            released: released.then(|| cx.background_executor().now()),
            arriving,
        });
        if arriving { offset } else { 0. }
    }

    pub(in crate::ui) fn animate_app_swipe(
        &mut self,
        fullscreen: bool,
        window: &Window,
        cx: &Context<Self>,
    ) {
        let Some(mut swipe) = self.tablet.swipe else {
            return;
        };
        if fullscreen || !self.can_navigate_from_shell() {
            self.tablet.swipe = None;
            return;
        }
        if let Some(last) = swipe.released {
            let now = cx.background_executor().now();
            swipe.slide = motion::PANEL_SLIDE.step(
                swipe.slide,
                0.,
                now.saturating_duration_since(last).as_secs_f32(),
            );
            if cx.reduce_motion() || motion::PANEL_SLIDE.is_settled(swipe.slide, 0., 0.5) {
                self.tablet.swipe = None;
                return;
            }
            swipe.released = Some(now);
            self.tablet.swipe = Some(swipe);
            window.request_animation_frame();
        }
    }

    pub(in crate::ui) fn app_swipe_body(&self, body: Div) -> Div {
        let Some(swipe) = self.tablet.swipe.filter(|s| s.slide.position != 0.) else {
            return body;
        };
        let offset = swipe.slide.position;
        let left = offset < 0.;
        let mut body = body.left(px(offset));
        if !swipe.arriving
            && let Some(app) = self.adjacent_app(if left { 1 } else { -1 })
        {
            // The reveal sits just outside the moving row. It never takes
            // layout width from the sidebar, editor or calendar.
            body = body.child(
                div()
                    .debug_selector(|| "app-swipe-preview".into())
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w(px(offset.abs()))
                    .when(left, |peek| peek.right(px(offset)).border_l_1())
                    .when(!left, |peek| peek.left(px(-offset)).border_r_1())
                    .border_color(rgb(LINE))
                    .bg(rgb(NAV))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .opacity(swipe.preview().abs())
                    .child(icon(app.icon(), 24, ACCENT_HOVER))
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(TEXT_SECONDARY))
                            .child(app.label()),
                    ),
            );
        }
        body
    }
}
