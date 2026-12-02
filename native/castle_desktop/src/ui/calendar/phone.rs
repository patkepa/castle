use super::*;
use crate::ui::phone::{PhoneTab, TopBar};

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
    /// Screens above the day: an event's details, then its edit form.
    pub(in crate::ui) fn phone_calendar_depth(&self) -> usize {
        usize::from(self.calendar.selected_event.is_some())
            + usize::from(self.calendar.form.is_some())
    }

    pub(in crate::ui) fn render_phone_calendar(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let page = div().min_h_0().flex_1().flex().flex_col().bg(rgb(CANVAS));
        let tab = PhoneTab::Calendar.label();
        let close = cx.listener(|this, _, window, cx| {
            this.close_calendar_details(window, cx);
        });
        let (bar, page) = if let Some(form) = &self.calendar.form {
            let title = if form.is_editing() {
                "Edit event"
            } else {
                "New event"
            };
            (
                TopBar::new(title).back(tab, close),
                page.child(
                    self.render_calendar_form(library, form, cx)
                        .w_full()
                        .flex_1(),
                ),
            )
        } else if let Some(event) = self.selected_calendar_event(library) {
            (
                TopBar::new("Event").back(tab, close),
                page.child(self.render_event_details(event, cx).w_full().flex_1()),
            )
        } else {
            let date = self.calendar.anchor;
            let now = Local::now();
            let day = CalendarDay {
                date,
                items: scheduled_items(&library.calendar_events, &library.tasks, date),
            };
            let bar = TopBar::new(tab).add(
                "phone-new-event",
                "New event",
                cx.listener(|this, _, window, cx| this.new_calendar_event_at_anchor(window, cx)),
            );
            let page = page
                .child(
                    calendar_toolbar()
                        .child(self.calendar_date_controls(cx))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(date.format("%a, %b %-d").to_string()),
                        ),
                )
                .child(self.render_time_grid(
                    vec![day],
                    now.date_naive(),
                    now.hour() * 60 + now.minute(),
                    cx,
                ));
            (bar, page)
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(bar)
            .child(page.child(self.render_calendar_feedback(cx)))
    }
}
