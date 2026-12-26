//! Keep the toolbar, event inspector and hour scroll position stationary
//! while changing the period or the level of detail.

use super::*;
use crate::ui::motion;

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
        let mut page = div().absolute().inset_0().flex().bg(rgb(CANVAS));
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
                        .child(self.calendar_body(library, old, date, cx)),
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
        stage
            .child(page.child(self.calendar_body(library, view, anchor, cx)))
            .children(self.calendar_ink_surface(window, cx))
            .children(self.calendar_ink_tools(window, cx))
    }
}
