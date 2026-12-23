use super::*;
use crate::ui::{
    controls::outlined_button,
    phone::{PhoneTab, TopBar},
};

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
        beneath: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        // Beneath the form lies the event it edits, if any; beneath the
        // event, the day.
        let form = self.calendar.form.as_ref().filter(|_| !beneath);
        let event = self
            .selected_calendar_event(library)
            .filter(|_| !beneath || self.calendar.form.is_some());
        let page = div().min_h_0().flex_1().flex().flex_col().bg(rgb(CANVAS));
        let tab = PhoneTab::Calendar.label();
        let close = cx.listener(|this, _, window, cx| {
            this.phone_pop(window, cx);
        });
        let (bar, page) = if let Some(form) = form {
            (
                TopBar::new().back(tab, close),
                page.child(
                    self.render_calendar_form(library, form, cx)
                        .w_full()
                        .flex_1(),
                ),
            )
        } else if let Some(event) = event {
            (
                TopBar::new().back(tab, close),
                page.child(self.render_event_details(event, cx).w_full().flex_1()),
            )
        } else {
            let date = self.calendar.anchor;
            let now = Local::now();
            let draft = self.calendar_draft(cx);
            let day = CalendarDay {
                date,
                items: scheduled_items(
                    &library.calendar_events,
                    &library.tasks,
                    draft.as_ref(),
                    date,
                ),
            };
            let bar = TopBar::new();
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

    fn calendar_date_controls(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                outlined_button("calendar-previous", false)
                    .h(px(34.))
                    .tooltip(format!(
                        "Previous {}",
                        self.calendar.view.label().to_lowercase()
                    ))
                    .child(icon("chevron-left", 16, TEXT_SECONDARY))
                    .on_click(cx.listener(|this, _, _, cx| this.step_calendar(false, cx))),
            )
            .child(
                calendar_button("calendar-today", "Today", false)
                    .on_click(cx.listener(|this, _, _, cx| this.show_calendar_today(cx))),
            )
            .child(
                outlined_button("calendar-next", false)
                    .h(px(34.))
                    .tooltip(format!(
                        "Next {}",
                        self.calendar.view.label().to_lowercase()
                    ))
                    .child(icon("chevron-right", 16, TEXT_SECONDARY))
                    .on_click(cx.listener(|this, _, _, cx| this.step_calendar(true, cx))),
            )
    }
}

fn calendar_toolbar() -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_3()
        .px_5()
        .py_3()
        .border_b_1()
        .border_color(rgb(LINE))
        .bg(rgb(NAV))
}
