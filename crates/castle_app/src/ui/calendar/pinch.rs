//! Change the distance between hours without moving the time under the pinch.
use gpui::{HitboxBehavior, PinchEvent, TouchPhase, canvas};

use super::*;

const MIN_HOUR_HEIGHT: f32 = 24.;
const MAX_HOUR_HEIGHT: f32 = 180.;

impl CastleApp {
    pub(super) fn hour_gestures(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        canvas(
            |bounds, window, _cx| {
                #[cfg(all(target_os = "ios", not(test)))]
                crate::ui::canvas::listen_pinch(window, _cx);
                window.insert_hitbox(bounds, HitboxBehavior::Normal)
            },
            move |_, hit, window, _| {
                window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
                    if !phase.capture() {
                        return;
                    }
                    // Like scrolling, a pinch reaches through entries and the drawing
                    // surface. A popover or a menu covering the grid blocks it.
                    let over_hours = hit.should_handle_scroll(window);
                    let _ = app.update(cx, |this, cx| {
                        if this.pinch_calendar(event, over_hours, cx) {
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    });
                });
            },
        )
        .absolute()
        .inset_0()
    }

    fn pinch_calendar(
        &mut self,
        event: &PinchEvent,
        over_hours: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let bounds = self.calendar.time_scroll.bounds();
        let y = event.position.y - bounds.top();
        if event.phase == TouchPhase::Started {
            self.calendar.pinched_hour = None;
            if !over_hours || self.calendar.busy() || !self.can_navigate_from_shell() {
                return false;
            }
            // The first finger may already have started a hold or a stroke.
            self.calendar.selection = None;
            self.calendar.event_drag = None;
            self.calendar_ink.cancel_stroke();
            self.tablet.calendar = None;
            self.calendar.hovered_slot = None;
            let offset = self.calendar.time_scroll.offset().y;
            self.calendar.pinched_hour = Some(f32::from(y - offset) / self.calendar.hour_height);
            cx.notify();
        }
        let calendar = &mut self.calendar;
        let Some(hour) = calendar.pinched_hour else {
            return false;
        };
        if matches!(event.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            calendar.pinched_hour = None;
            // The last touch can lift far from the original midpoint.
            if event.phase == TouchPhase::Cancelled || event.delta == 0. {
                return true;
            }
        }
        if !event.delta.is_finite() {
            return true;
        }
        // Stop compressing when the whole day fits. Resizing the window may
        // already have made it taller than the current 24 hours.
        let fit = f32::from(bounds.size.height) / 24.;
        let minimum = fit.min(calendar.hour_height).max(MIN_HOUR_HEIGHT);
        let height = (calendar.hour_height * (1. + event.delta)).clamp(minimum, MAX_HOUR_HEIGHT);
        let scroll = &calendar.time_scroll;
        // The scroll handle's maximum still describes the previous layout.
        let bottom = (bounds.size.height - px(24. * height)).min(px(0.));
        let top = (y - px(hour * height)).clamp(bottom, px(0.));
        if height != calendar.hour_height || top != scroll.offset().y {
            calendar.hour_height = height;
            scroll.set_offset(point(scroll.offset().x, top));
            cx.notify();
        }
        true
    }
}
