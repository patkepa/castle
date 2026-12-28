//! Touch and pointer interactions for the iPad's shared desktop shell.
mod app_swipe;
pub(super) mod hold;
#[cfg(target_os = "ios")]
pub(super) mod native;

use std::time::Instant;

use gpui::{
    AnimationExt, AnyElement, App, BackGestureEvent, BackGesturePhase, BoxShadow, Context, Div,
    ElementId, MouseButton, RenderOnce, ScrollDelta, ScrollEvent, ScrollSource, SpringAnimation,
    Stateful, TouchPhase, Window, div, point, prelude::*, px, rgb,
};

use super::{CastleApp, motion, route_history::HistoryDirection, sidebar::SIDEBAR_WIDTH};
use crate::theme::{ACCENT_HOVER, HOVER};

/// Keep the hover listener still while its contents rise. Otherwise the
/// bottom edge keeps leaving and re-entering the pointer during the lift.
#[derive(IntoElement)]
struct Target(AnyElement);

#[derive(Default)]
struct Feedback {
    hovered: bool,
    tap: Option<Instant>,
}

impl RenderOnce for Target {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_state(cx, |_, _| Feedback::default());
        let hover = state.clone();
        let reduce = cx.reduce_motion();
        let feedback = state.read(cx);
        let over = feedback.hovered && !window.last_input_was_touch();
        let tap = feedback.tap.map_or(0., |start| {
            let elapsed = cx
                .background_executor()
                .now()
                .saturating_duration_since(start);
            (1. - elapsed.as_secs_f32() / motion::FADE.as_secs_f32()).max(0.)
        });
        if tap > 0. {
            window.request_animation_frame();
        }
        div()
            .id("target")
            .on_hover(move |over, _, cx| {
                hover.update(cx, |state, cx| {
                    state.hovered = *over;
                    cx.notify();
                });
            })
            .capture_any_mouse_down(move |event, _, cx| {
                if event.button == MouseButton::Left {
                    state.update(cx, |state, cx| {
                        state.tap = Some(cx.background_executor().now());
                        cx.notify();
                    });
                }
            })
            .child(div().relative().rounded_md().child(self.0).with_spring(
                "elevation",
                SpringAnimation::new(motion::POPOVER).to(if over { 1_f32 } else { 0. }),
                move |face, level| {
                    let light = level.max(tap);
                    face.when(light > 0., |face| {
                        face.when(!reduce, |face| face.top(px(tap - 2. * level)))
                            .bg(rgb(HOVER).opacity(light))
                            .shadow(vec![
                                BoxShadow {
                                    color: rgb(0).opacity(0.35 * level).into(),
                                    offset: point(px(0.), px(3. * level)),
                                    blur_radius: px(8. * level),
                                    spread_radius: px(0.),
                                    inset: false,
                                },
                                BoxShadow {
                                    color: rgb(ACCENT_HOVER).opacity(0.62 * light).into(),
                                    offset: Default::default(),
                                    blur_radius: px(0.),
                                    spread_radius: px(1.),
                                    inset: false,
                                },
                            ])
                    })
                },
            ))
    }
}

impl CastleApp {
    pub(super) fn lift(&self, id: impl Into<ElementId>, element: impl IntoElement) -> AnyElement {
        if !self.on_tablet() {
            return element.into_any_element();
        }
        div()
            .id(id)
            .flex_none()
            .min_w_0()
            .child(Target(element.into_any_element()))
            .into_any_element()
    }

    pub(super) fn lift_row(&self, row: Stateful<Div>) -> AnyElement {
        self.lift(gpui::Element::id(&row).expect("stateful row"), row)
    }
}

#[derive(Default)]
pub(super) struct Gestures {
    apps: Option<f32>,
    swipe: Option<app_swipe::Swipe>,
    pub(super) calendar: Option<f32>,
    sidebar: Option<f32>,
    back: Option<f32>,
}

/// Only the first horizontal touch delta starts a swipe. GPUI sends momentum
/// after Ended without a new Started, so it cannot change another tab.
pub(super) fn horizontal(travel: &mut Option<f32>, event: &ScrollEvent) -> Option<f32> {
    let (ScrollSource::Touch, ScrollDelta::Pixels(delta)) = (event.source, event.delta) else {
        return None;
    };
    if event.touch_phase == TouchPhase::Started {
        *travel = (delta.x != px(0.) && delta.y == px(0.)).then_some(0.);
    }
    let distance = travel.as_mut()?;
    *distance += f32::from(delta.x);
    let result = *distance;
    if matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
        *travel = None;
    }
    Some(result)
}

impl CastleApp {
    pub(super) fn swipe_apps(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dx) = horizontal(&mut self.tablet.apps, event) else {
            return;
        };
        cx.stop_propagation();
        if event.touch_phase == TouchPhase::Ended && dx.abs() >= 44. {
            self.step_app_tab(if dx < 0. { 1 } else { -1 }, window, cx);
        }
        cx.notify();
    }

    pub(super) fn preview_app(&self, selected: Option<usize>) -> Option<f32> {
        let index = selected? as f32;
        if let Some(swipe) = self.tablet.swipe {
            return Some(index - swipe.preview());
        }
        Some(index - (self.tablet.apps.unwrap_or_default() / 88.).clamp(-1., 1.))
    }

    pub(super) fn swipe_sidebar(
        &mut self,
        event: &ScrollEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dx) = horizontal(&mut self.tablet.sidebar, event) else {
            return;
        };
        cx.stop_propagation();
        if event.touch_phase == TouchPhase::Ended && dx <= -64. && self.sidebar_visible() {
            self.toggle_sidebar(cx);
        }
        cx.notify();
    }

    pub(super) fn sidebar_drag(&self) -> Option<f32> {
        self.tablet
            .sidebar
            .map(|dx| 1. + dx / SIDEBAR_WIDTH)
            .or_else(|| self.tablet.back.filter(|_| !self.sidebar_visible()))
    }

    fn edge_swipe(
        &mut self,
        event: &BackGestureEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.phase {
            BackGesturePhase::Started | BackGesturePhase::Progressed => {
                self.tablet.back = Some(
                    (event.progress * f32::from(window.viewport_size().width) / SIDEBAR_WIDTH)
                        .min(1.),
                );
            }
            BackGesturePhase::Cancelled => self.tablet.back = None,
            BackGesturePhase::Committed => {
                if self.tablet.back.take().is_some() {
                    if self.sidebar_visible() {
                        self.traverse_route_history(HistoryDirection::Back, window, cx);
                    } else {
                        self.toggle_sidebar(cx);
                    }
                }
            }
        }
        cx.notify();
    }

    pub(super) fn tablet_body(&self, body: Div, cx: &mut Context<Self>) -> Div {
        if !self.on_tablet() || !self.can_navigate_from_shell() || self.sidebar_app().is_none() {
            return body;
        }
        let visible = self.sidebar_visible();
        let back = visible && !self.view_settings.narrow && self.history().previous().is_some();
        let dragging = self.tablet.sidebar.is_some() || self.tablet.back.is_some();
        // Keep listening at the gesture's original point even when the panel
        // has travelled out from beneath it or now covers it in Split View.
        let listeners = |layer: Div| {
            layer
                .when(!visible || back, |layer| {
                    layer.on_back_gesture(cx.listener(Self::edge_swipe))
                })
                .when(self.tablet.sidebar.is_some(), |layer| {
                    layer.on_scroll(cx.listener(Self::swipe_sidebar))
                })
        };
        if dragging {
            body.child(listeners(div().absolute().inset_0()))
        } else {
            listeners(body)
        }
    }

    pub(super) fn tablet_page(
        &self,
        page: Div,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if !self.on_tablet() {
            return page;
        }
        let change = motion::change(
            (self.history().index(), self.route.clone()),
            motion::FADE,
            window,
            cx,
        );
        // The entire workspace moves together during an app swipe.
        if self.tablet.swipe.is_some() {
            return page;
        }
        let back = self
            .tablet
            .back
            .filter(|_| self.sidebar_visible())
            .unwrap_or_default();
        let (offset, opacity) = if let Some(((old, _), t)) = change {
            let sign = if old > self.history().index() {
                -1.
            } else {
                1.
            };
            (sign * 16. * (1. - t).powi(3), 0.75 + 0.25 * t)
        } else if !cx.reduce_motion() {
            (28. * back, 1. - 0.15 * back)
        } else {
            (0., 1.)
        };
        page.relative().left(px(offset)).opacity(opacity)
    }
}
