//! What an event is about, in a few sentences.

use chrono::Days;

use super::*;
use crate::ui::{
    controls::panel_button,
    elastic::ElasticScrollExt,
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

impl external::Occurrence {
    pub(super) fn about(&self, today: NaiveDate) -> Sentence {
        let first = self.start.date();
        let mut about = Sentence::new(capitalized(&day(first, today)));
        if self.all_day {
            about = about.words("all day");
            if first != self.last_day() {
                about = about
                    .words("through")
                    .strong(day_name(self.last_day(), today));
            }
        } else {
            about = about
                .words("from")
                .strong(self.start.format("%-H:%M").to_string());
            about = if self.end.date() == first {
                about.words("to")
            } else {
                about.words(format!("until {} at", day_name(self.end.date(), today)))
            };
            about = about.strong(self.end.format("%-H:%M").to_string());
        }
        about
            .words(".")
            .words("From")
            .strong(&self.calendar.title)
            .words(".")
    }
}

impl CastleApp {
    /// The day an event's sentence is about.
    fn day_of(&self, event: &CalendarEvent, today: NaiveDate) -> NaiveDate {
        if event.recurrence.is_some() {
            return self.calendar.popover.day;
        }
        event.date.parse().unwrap_or(today)
    }

    pub(super) fn selected_event_details(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let today = Local::now().date_naive();
        let id = self.calendar.selected_event.as_deref()?;
        if let Some(event) = self.connections.event(id) {
            let source = if event.calendar.account.is_empty() {
                "Read-only".to_owned()
            } else {
                format!("{} · Read-only", event.calendar.account)
            };
            let extra = div()
                .debug_selector(|| "external-event-details".into())
                .mt(px(14.))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(14.))
                .text_color(rgb(QUIET))
                .when(!event.location.is_empty(), |body| {
                    body.child(
                        div()
                            .id("calendar-location")
                            .role(gpui::Role::Label)
                            .aria_label(event.location.clone())
                            .child(event.location.clone()),
                    )
                })
                .when_some(event.meeting.as_ref(), |body, meeting| {
                    let url = meeting.url.clone();
                    body.child(
                        self.calendar_button("calendar-join", meeting.label, true)
                            .debug_selector(|| "calendar-join".into())
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                })
                .child(
                    div()
                        .id("calendar-source")
                        .role(gpui::Role::Label)
                        .aria_label(source.clone())
                        .text_size(px(12.5))
                        .child(source),
                );
            return Some(self.event_panel(
                &event.title,
                Some(event.calendar.color),
                event.about(today),
                None,
                Some(extra),
                cx,
            ));
        }
        let event = library
            .calendar_events
            .iter()
            .find(|event| event.note_id == id || event.id == id)?;
        let about = describe_event(event, self.day_of(event, today), today);
        let note_id = event.note_id.clone();
        let edit = panel_button("calendar-edit-event", "edit", "Edit event", cx).on_click(
            cx.listener(move |this, _, window, cx| {
                this.edit_calendar_event(note_id.clone(), this.calendar.popover.day, window, cx);
            }),
        );
        let description = (!event.description.is_empty()).then(|| {
            self.render_description(&event.description, &event.note_id, cx)
                .mt(px(14.))
                .line_height(px(21.))
                .text_color(rgb(QUIET))
        });
        Some(self.event_panel(
            &event.title,
            event.color,
            about,
            Some(edit),
            description,
            cx,
        ))
    }

    fn event_panel(
        &self,
        title: &str,
        color: Option<CalendarEventColor>,
        about: Sentence,
        edit: Option<Button>,
        description: Option<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // On iPhone the top bar's back button closes the details.
        let close = (!self.on_phone()).then(|| {
            panel_button("close-calendar-details", "cross", "Close details", cx)
                .size(self.metrics().task_relation_row)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_calendar_details(window, cx);
                }))
        });
        let header = div()
            .flex()
            .items_start()
            .gap(px(12.))
            .mr(px(10. - PANEL_INSET))
            .children(color.map(|c| color::mark(c).mt(px(9.))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(HEAD_FONT)
                    .text_size(px(21.))
                    .line_height(px(27.))
                    .child(crate::ui::brick::heading(title.to_owned())),
            )
            .child(div().flex_none().flex().children(edit).children(close));
        let words = div()
            .id("calendar-event-words")
            .flex_1()
            .min_h_0()
            .px(px(PANEL_INSET))
            .pt(px(20.))
            .pb(px(24.))
            .child(header)
            .child(self.sentence("event-about", &about, ASIDE, cx).mt(px(14.)))
            .children(description);
        self.side_panel()
            .id("calendar-event-details")
            .role(gpui::Role::Group)
            .aria_label(format!("{title}. {}", about.text()))
            .w(px(DETAILS_WIDTH - GAP))
            .min_h_0()
            .child(words.elastic_scroll())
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
            color: None,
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
