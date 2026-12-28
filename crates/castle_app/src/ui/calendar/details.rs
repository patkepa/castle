//! What an event is about, in a few sentences.

use chrono::Days;

use super::*;
use crate::ui::{
    controls::panel_button,
    panel::PANEL_INSET,
    sentence::{ASIDE, Sentence, Target, capitalized, day, day_name},
};

/// The room an event's details take beside the page.
pub(super) const DETAILS_WIDTH: f32 = 339.;

/// A time as it is written in a sentence, such as "9:30".
fn clock(time: &str) -> String {
    model::minute(time).map_or_else(|| time.to_owned(), grid::time_label)
}

/// When an event is on `date`, how often, and with whom.
pub(super) fn describe_event(event: &CalendarEvent, date: NaiveDate, today: NaiveDate) -> Sentence {
    let start = clock(&event.start_time);
    let parsed = |value: &str| value.parse::<NaiveDate>().ok();
    let first = parsed(&event.date);
    let last = event.end_date.as_deref().and_then(parsed);
    // How many days it runs on after the one it starts on.
    let more = first
        .zip(last)
        .map_or(0, |(first, last)| (last - first).num_days());
    let mut about = Sentence::new(capitalized(&day(date, today)));
    about = match &event.end_time {
        Some(end) if more <= 0 => about
            .words("from")
            .strong(start)
            .words("to")
            .strong(clock(end)),
        Some(end) => about
            .words("from")
            .strong(start)
            .words(format!(
                "until {} at",
                day_name(date + Days::new(more as u64), today)
            ))
            .strong(clock(end)),
        None => about.words("at").strong(start),
    };
    if event.recurrence.is_some() {
        about = about.words(", every week");
        if let Some(until) = &event.repeat_until {
            let until = parsed(until).map_or_else(|| until.clone(), |until| day_name(until, today));
            about = about.words("until").strong(until);
        }
    }
    about = about.words(".");
    if !event.people.is_empty() {
        about = about.words("With");
        let last = event.people.len() - 1;
        for (index, person) in event.people.iter().enumerate() {
            about = match index {
                0 => about,
                _ if index == last => about.words("and"),
                _ => about.words(","),
            };
            let note = Target::Route(Route::Note(person.note_id.clone()));
            about = about.name(person.name.clone(), note);
        }
        about = about.words(".");
    }
    match event.kind {
        CalendarEventKind::Work => about.words("A work event."),
        CalendarEventKind::Social => about.words("A social event."),
    }
}

impl CastleApp {
    pub(super) fn selected_calendar_event<'a>(
        &self,
        library: &'a AppSnapshot,
    ) -> Option<&'a CalendarEvent> {
        self.calendar.selected_event.as_ref().and_then(|id| {
            library
                .calendar_events
                .iter()
                .find(|event| &event.note_id == id || &event.id == id)
        })
    }

    /// The day an event's sentence is about.
    fn day_of(&self, event: &CalendarEvent, today: NaiveDate) -> NaiveDate {
        if event.recurrence.is_some() {
            return self.calendar.popover.day;
        }
        event.date.parse().unwrap_or(today)
    }

    pub(super) fn render_event_details(
        &self,
        event: &CalendarEvent,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let today = Local::now().date_naive();
        let about = describe_event(event, self.day_of(event, today), today);
        let (form_id, note_id) = (event.note_id.clone(), event.note_id.clone());
        let edit = panel_button("calendar-edit-event", "edit", "Edit event", cx).on_click(
            cx.listener(move |this, _, window, cx| {
                this.edit_calendar_event(form_id.clone(), this.calendar.popover.day, window, cx);
            }),
        );
        let open = panel_button("calendar-event-note", "document", "Open note", cx).on_click(
            cx.listener(move |this, _, window, cx| {
                this.navigate(Route::Note(note_id.clone()), cx);
                this.focus_shell(window, cx);
            }),
        );
        // On iPhone the top bar's back button closes the details.
        let close = (!self.on_phone()).then(|| {
            panel_button("close-calendar-details", "cross", "Close details", cx).on_click(
                cx.listener(|this, _, window, cx| {
                    this.close_calendar_details(window, cx);
                }),
            )
        });
        let header = div()
            .flex()
            .items_start()
            .gap(px(12.))
            .mr(px(10. - PANEL_INSET))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(HEAD_FONT)
                    .text_size(px(21.))
                    .line_height(px(27.))
                    .child(crate::ui::brick::heading(event.title.clone())),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .child(edit)
                    .child(open)
                    .children(close),
            );
        let words = div()
            .id("calendar-event-words")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(PANEL_INSET))
            .pt(px(20.))
            .pb(px(24.))
            .child(header)
            .child(self.sentence("event-about", &about, ASIDE, cx).mt(px(14.)))
            .when(!event.description.is_empty(), |panel| {
                panel.child(
                    self.render_description(&event.description, &event.note_id, cx)
                        .mt(px(14.))
                        .line_height(px(21.))
                        .text_color(rgb(QUIET)),
                )
            });
        self.side_panel()
            .id("calendar-event-details")
            .w(px(DETAILS_WIDTH - GAP))
            .min_h_0()
            .child(words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_runtime::{CalendarEventPerson, CalendarEventRecurrence};

    fn event() -> CalendarEvent {
        CalendarEvent {
            id: "roundtable".into(),
            note_id: "roundtable".into(),
            route: String::new(),
            date: "2026-12-10".into(),
            start_time: "09:00".into(),
            end_time: Some("10:30".into()),
            end_date: None,
            recurrence: None,
            repeat_until: None,
            title: "Research roundtable".into(),
            description: String::new(),
            kind: CalendarEventKind::Work,
            people: Vec::new(),
        }
    }

    fn date(value: &str) -> NaiveDate {
        value.parse().unwrap()
    }

    #[test]
    fn an_event_says_when_it_is_and_with_whom() {
        let person = |name: &str| CalendarEventPerson {
            note_id: name.into(),
            name: name.into(),
            route: String::new(),
        };
        let mut event = event();
        event.recurrence = Some(CalendarEventRecurrence::Weekly);
        event.repeat_until = Some("2027-01-28".into());
        event.people = ["Jamie", "Elena", "Noah"].map(person).into();
        let about = describe_event(&event, date("2026-12-24"), date("2026-12-24"));
        assert_eq!(
            about.text(),
            "Today from 9:00 to 10:30, every week until 28 January. \
             With Jamie, Elena and Noah. A work event."
        );
    }

    #[test]
    fn an_event_that_runs_for_days_names_the_last_one() {
        let mut event = event();
        event.kind = CalendarEventKind::Social;
        event.end_date = Some("2026-12-12".into());
        let about = describe_event(&event, date("2026-12-10"), date("2026-12-24"));
        assert_eq!(
            about.text(),
            "On 10 December from 9:00 until 12 December at 10:30. A social event."
        );
        event.end_time = None;
        event.end_date = None;
        let about = describe_event(&event, date("2026-12-10"), date("2026-12-24"));
        assert_eq!(about.text(), "On 10 December at 9:00. A social event.");
    }
}
