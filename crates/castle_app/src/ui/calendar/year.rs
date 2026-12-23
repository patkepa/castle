use std::collections::HashSet;

use gpui::Role;
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
};

use super::{model::busy_days, *};

const MONTH_WIDTH: f32 = 210.;
const MONTH_GAP: f32 = 44.;

impl CastleApp {
    pub(super) fn render_calendar_year(
        &self,
        library: &AppSnapshot,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let year = self.calendar.anchor.year();
        let months = (1..=12)
            .filter_map(|month| NaiveDate::from_ymd_opt(year, month, 1))
            .collect::<Vec<_>>();
        let busy = NaiveDate::from_ymd_opt(year, 1, 1)
            .zip(NaiveDate::from_ymd_opt(year, 12, 31))
            .map(|(first, last)| busy_days(&library.calendar_events, &library.tasks, first, last))
            .unwrap_or_default();
        div()
            .id("calendar-year-grid")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                // Wraps to four, three, two or one month across.
                div()
                    .mx_auto()
                    .max_w(px(4. * MONTH_WIDTH + 3. * MONTH_GAP))
                    .py_6()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap_x(px(MONTH_GAP))
                    .gap_y(px(24.))
                    .children(
                        months
                            .into_iter()
                            .map(|month| self.year_month(month, &busy, today, cx)),
                    ),
            )
            .into_any_element()
    }

    fn year_month(
        &self,
        month: NaiveDate,
        busy: &HashSet<NaiveDate>,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .w(px(MONTH_WIDTH))
            .flex_none()
            .child(
                div().pb_1().flex().child(
                    Button::new(SharedString::from(format!("year-month-{month}")))
                        .ghost()
                        .small()
                        .px_2()
                        .accessibility_label(month.format("%B %Y").to_string())
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(month.format("%B").to_string()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.calendar.anchor = month;
                            this.calendar.view = View::Month;
                            cx.notify();
                        })),
                ),
            )
            .child(
                div()
                    .grid()
                    .grid_cols(7)
                    .text_size(px(11.))
                    .children(weekday_initials())
                    .children(month_days(month, true).into_iter().map(|date| {
                        let day = div()
                            .id(SharedString::from(format!("year-day-{date}")))
                            .h(px(26.));
                        if date.month() != month.month() {
                            return day;
                        }
                        // Tab stops at the month names rather than at every day.
                        day.debug_selector(move || format!("year-day-{date}"))
                            .role(Role::Button)
                            .aria_label(date.format("%A %-d %B %Y").to_string())
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(HOVER)))
                            .child(small_day(
                                date,
                                date == today,
                                busy.contains(&date),
                                TEXT_SECONDARY,
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_calendar_day(date, cx);
                            }))
                    })),
            )
    }
}
