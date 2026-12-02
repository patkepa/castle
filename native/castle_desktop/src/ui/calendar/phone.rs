use super::*;

impl CalendarState {
    pub(in crate::ui) fn phone_day(
        date: Option<NaiveDate>,
        event: Option<String>,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        Self::open(date, event, View::Day, cx)
    }
}

impl CastleApp {
    pub(in crate::ui) fn render_phone_calendar(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let page = div().min_h_0().flex_1().flex().flex_col().bg(rgb(CANVAS));
        let page = if let Some(form) = &self.calendar.form {
            page.child(
                self.render_calendar_form(library, form, cx)
                    .w_full()
                    .flex_1(),
            )
        } else if let Some(event) = self.selected_calendar_event(library) {
            page.child(self.render_event_details(event, cx).w_full().flex_1())
        } else {
            let date = self.calendar.anchor;
            let now = Local::now();
            let day = CalendarDay {
                date,
                items: scheduled_items(&library.calendar_events, &library.tasks, date),
            };
            page.child(
                calendar_toolbar()
                    .child(self.calendar_date_controls(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(date.format("%a, %b %-d").to_string()),
                    )
                    .child(self.calendar_create_button(cx)),
            )
            .child(self.render_time_grid(
                vec![day],
                now.date_naive(),
                now.hour() * 60 + now.minute(),
                cx,
            ))
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(crate::ui::phone::header(
                crate::ui::phone::PhoneTab::Calendar,
            ))
            .child(page.child(self.render_calendar_feedback(cx)))
    }
}
