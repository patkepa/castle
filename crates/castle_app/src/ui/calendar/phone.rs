use super::*;
use crate::ui::{
    brick::{self, Place},
    phone::{PhoneTab, icon_action, text_action},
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
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Div {
        // Beneath the form lies the event it edits, if any; beneath the
        // event, the day.
        let form = self.calendar.form.as_ref().filter(|_| !beneath);
        let event = (form.is_none() && (!beneath || self.calendar.form.is_some()))
            .then(|| self.selected_event_details(library, cx))
            .flatten();
        let page = div().min_h_0().flex_1().flex().flex_col().bg(rgb(CANVAS));
        let tab = PhoneTab::Calendar.label();
        let close = cx.listener(|this, _, window, cx| {
            this.phone_pop(window, cx);
        });
        let (bar, page) = if let Some(form) = form {
            (
                self.phone_bar("Edit event", cx).back(tab, close),
                page.child(
                    self.render_calendar_form(library, form, cx)
                        .w_full()
                        .flex_1(),
                ),
            )
        } else if let Some(event) = event {
            (
                self.phone_bar("Event", cx).back(tab, close),
                page.child(event.w_full().flex_1()),
            )
        } else {
            let date = self.calendar.anchor;
            let bar = self
                .phone_bar("Calendar", cx)
                .action(
                    text_action("calendar-today", "Today")
                        .on_click(cx.listener(|this, _, _, cx| this.show_calendar_today(cx))),
                )
                .when(external::SUPPORTED, |bar| {
                    bar.action(
                        icon_action("calendar-connections", "link", self.connections.label())
                            .debug_selector(|| "calendar-connections".into())
                            .on_click(cx.listener(|this, _, _, cx| this.show_calendars(cx))),
                    )
                })
                .action(
                    icon_action("phone-calendar-actions", "more", "Calendar actions")
                        .debug_selector(|| "phone-calendar-actions".into())
                        .on_click(
                            cx.listener(|this, _, window, cx| this.show_page_actions(window, cx)),
                        ),
                );
            let place = Place::Day(date);
            let ink = self.brick.inks(&place);
            let today = date == chrono::Local::now().date_naive()
                && self.calendar.selection.is_none()
                && self.calendar.selected_event.is_none();
            let page = page
                .children(
                    self.calendar_notice(cx)
                        .map(|notice| notice.mb(px(brick::GAP))),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .gap(px(brick::GAP))
                        .mb(px(brick::GAP))
                        .child(
                            self.brick.slab().child(
                                icon_action("calendar-previous", "chevron-left", "Previous day")
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.step_calendar(false, cx)),
                                    ),
                            ),
                        )
                        .child(
                            self.brick
                                .slab_of(self.brick.stone(today.then_some(place)))
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .truncate()
                                        .text_color(rgb(ink.title))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(date.format("%A, %-d %B").to_string()),
                                ),
                        )
                        .child(self.brick.slab().child(
                            icon_action("calendar-next", "chevron-right", "Next day").on_click(
                                cx.listener(|this, _, _, cx| this.step_calendar(true, cx)),
                            ),
                        )),
                )
                .child(self.calendar_transition(library, window, cx));
            (bar, page)
        };
        self.draws_on_calendar(div(), cx)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(bar)
            .child(page.children(self.render_calendar_feedback(cx)))
    }
}
