//! Keep the toolbar, event inspector and hour scroll position stationary
//! while changing the period or the level of detail.

use super::*;
use crate::ui::{brick::GROUND, motion};

impl CastleApp {
    pub(super) fn calendar_transition(
        &self,
        library: &AppSnapshot,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (view, anchor) = (self.calendar.view, self.calendar.anchor);
        let change = motion::change((view, anchor), motion::TRAVEL, window, cx);
        let mut stage = div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden();
        let mut page = div().absolute().inset_0().flex().bg(rgb(GROUND));
        if let Some(((old, date), t)) = change {
            let progress = gpui::ease_out_quint()(t);
            if old == view {
                if view.period_label(date) != view.period_label(anchor) {
                    let direction = if date < anchor { 1. } else { -1. };
                    page = page
                        .w_full()
                        .left(px(direction * 52. * (1. - progress)))
                        .opacity(0.5 + 0.5 * progress);
                }
            } else {
                stage = stage.child(
                    div()
                        .id("previous-calendar")
                        .absolute()
                        .inset_0()
                        .flex()
                        .opacity(1. - progress)
                        .child(self.calendar_body(library, old, date, false, cx)),
                );
                page = page.opacity(progress);
                if old == View::Month && view == View::Day {
                    let days = month_days(date, false);
                    if let Some(index) = days.iter().position(|day| *day == anchor) {
                        let weeks = days.len().div_ceil(7);
                        let remaining = 1. - progress;
                        page = page
                            .left(relative((index % 7) as f32 / 7. * remaining))
                            .right(relative((6 - index % 7) as f32 / 7. * remaining))
                            .top(relative((index / 7) as f32 / weeks as f32 * remaining))
                            .bottom(relative(
                                (weeks - 1 - index / 7) as f32 / weeks as f32 * remaining,
                            ))
                            .overflow_hidden();
                    }
                }
                stage = stage.child(div().absolute().inset_0().occlude());
            }
        }
        if self.on_tablet()
            && !self.calendar_ink.on()
            && self.calendar.form.is_none()
            && !self.calendar.busy()
            && self.calendar.event_drag.is_none()
            && self.can_navigate_from_shell()
        {
            if let Some(dx) = self.tablet.calendar.filter(|_| !cx.reduce_motion()) {
                page = page.w_full().left(px(dx.clamp(-104., 104.) * 0.5));
            }
            stage = stage.on_scroll(cx.listener(|app, event: &gpui::ScrollEvent, _, cx| {
                let Some(dx) = crate::ui::tablet::horizontal(&mut app.tablet.calendar, event)
                else {
                    return;
                };
                cx.stop_propagation();
                if event.touch_phase == gpui::TouchPhase::Ended && dx.abs() >= 52. {
                    app.step_calendar(dx < 0., cx);
                }
                cx.notify();
            }));
        }
        stage
            .child(page.child(self.calendar_body(library, view, anchor, true, cx)))
            .children(self.calendar_ink_surface(window, cx))
            .children(self.calendar_ink_tools(window, cx))
    }
}
