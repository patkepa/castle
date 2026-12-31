//! Pressing and dragging on the calendar to make an event, and the draft that
//! shows it in place until it is saved.

use castle_runtime::CalendarEventFields;
use gpui::{ClickEvent, InteractiveElement, MouseMoveEvent};

use super::{
    model::{DRAFT_ID, SLOT_MINUTES},
    *,
};
use crate::ui::tablet::hold::{self, Target};

/// What the pointer picks: a quarter hour in Day and Week, a whole day in Month.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Spot {
    Slot(NaiveDate, u32),
    Day(NaiveDate),
}

impl Spot {
    pub(super) fn slots(date: NaiveDate) -> impl Iterator<Item = (u32, Self)> {
        (0..DAY_END / SLOT_MINUTES)
            .map(|slot| slot * SLOT_MINUTES)
            .map(move |minute| (minute, Self::Slot(date, minute)))
    }

    fn start(self) -> (NaiveDate, u32) {
        match self {
            Self::Slot(date, minute) => (date, minute),
            Self::Day(date) => (date, 9 * 60),
        }
    }

    fn end(self) -> (NaiveDate, u32) {
        match self {
            Self::Slot(date, minute) => (date, minute + SLOT_MINUTES),
            Self::Day(date) => (date, 17 * 60),
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::ui) struct Selection {
    anchor: Spot,
    pointer: Spot,
}

impl Selection {
    pub(super) fn between(anchor: Spot, pointer: Spot) -> Self {
        Self { anchor, pointer }
    }

    pub(super) fn at(spot: Spot) -> Self {
        Self {
            anchor: spot,
            pointer: spot,
        }
    }

    pub(super) fn pointer(self) -> Spot {
        self.pointer
    }

    pub(super) fn pointer_day(self) -> NaiveDate {
        self.pointer.start().0
    }

    pub(super) fn first_day(self) -> NaiveDate {
        self.anchor.min(self.pointer).start().0
    }

    /// The event this makes, which runs from the first spot through the last.
    /// A single spot makes an hour.
    pub(super) fn fields(self) -> CalendarEventFields {
        let first = self.anchor.min(self.pointer);
        let last = self.anchor.max(self.pointer);
        let (date, start) = first.start();
        let (mut end_date, mut end) = if first == last {
            (date, start + 60)
        } else {
            last.end()
        };
        if end >= DAY_END {
            end_date = end_date.succ_opt().unwrap_or(end_date);
            end -= DAY_END;
        }
        CalendarEventFields {
            title: String::new(),
            description: String::new(),
            date: date.to_string(),
            start_time: minutes_label(start),
            end_time: minutes_label(end),
            end_date: if end_date == date {
                String::new()
            } else {
                end_date.to_string()
            },
            recurrence: None,
            repeat_until: String::new(),
            kind: CalendarEventKind::Work,
            color: None,
            people_ids: Vec::new(),
        }
    }
}

/// An unsaved event as the calendar would show it.
pub(super) fn draft_event(fields: CalendarEventFields) -> CalendarEvent {
    let filled = |value: String| (!value.is_empty()).then_some(value);
    let mut end_date = filled(fields.end_date);
    // Saved without an end date, a time before the start is on the next day.
    if end_date.is_none() && !fields.end_time.is_empty() && fields.end_time < fields.start_time {
        end_date = NaiveDate::parse_from_str(&fields.date, "%Y-%m-%d")
            .ok()
            .and_then(|date| date.succ_opt())
            .map(|date| date.to_string());
    }
    CalendarEvent {
        id: DRAFT_ID.into(),
        note_id: DRAFT_ID.into(),
        route: String::new(),
        title: filled(fields.title.trim().to_owned()).unwrap_or_else(|| "New event".into()),
        description: String::new(),
        date: fields.date,
        start_time: fields.start_time,
        end_time: filled(fields.end_time),
        end_date,
        recurrence: fields.recurrence,
        repeat_until: filled(fields.repeat_until),
        kind: fields.kind,
        color: fields.color,
        people: Vec::new(),
    }
}

impl CastleApp {
    /// The event being dragged out, or else the new one open in the form.
    pub(super) fn calendar_draft(&self, cx: &gpui::App) -> Option<CalendarEvent> {
        let fields = match self.calendar.selection {
            Some(selection) => selection.fields(),
            None => self.calendar.form.as_ref()?.new_event_values(cx)?,
        };
        Some(draft_event(fields))
    }

    /// Lets a press on `area` start an event at `spot`, and a drag reach it.
    pub(super) fn selects_spot(
        &self,
        area: Stateful<Div>,
        spot: Spot,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if self.calendar.event_drag.is_some() {
            return area;
        }
        area.cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    if this.calendar.touch_event.take().is_some() && window.last_input_was_touch() {
                        // A tap dismisses the handles. A recognized hold on an
                        // empty spot can still start a new event immediately.
                        cx.notify();
                        return;
                    }
                    if !this.calendar.busy() && this.can_leave_calendar_form(AfterEdit::Stay, cx) {
                        this.calendar.selection = Some(Selection::at(spot));
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && let Some(selection) = &mut this.calendar.selection
                    && selection.pointer != spot
                {
                    selection.pointer = spot;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if matches!(event, ClickEvent::Keyboard(_)) {
                    this.new_calendar_event(Selection::at(spot), window, cx);
                }
            }))
    }

    /// Makes the event when the pointer is released over `area`, which holds
    /// every spot. Releasing it anywhere else drops the selection.
    pub(super) fn ends_selection(&self, area: Div, cx: &mut Context<Self>) -> Div {
        let area = if self.on_tablet() {
            area.child(hold::target(cx, Target::Calendar))
        } else {
            area
        };
        area.when(self.policy().hold_to_move_events, |area| {
            area.child(self.event_touch_continuation(cx))
        })
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                if let Some(selection) = this.calendar.selection.take() {
                    this.new_calendar_event(selection, window, cx);
                    cx.notify();
                } else if this.calendar.event_drag.is_some() {
                    // A release over the hour labels missed every day column.
                    this.cancel_calendar_selection(cx);
                }
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.cancel_calendar_selection(cx);
            }),
        )
    }

    pub(super) fn cancel_calendar_selection(&mut self, cx: &mut Context<Self>) -> bool {
        if self.calendar.saving {
            return false;
        }
        let cancelled = self.calendar.selection.is_some()
            || self.calendar.event_drag.is_some()
            || self.calendar.touch_event.is_some();
        if cancelled {
            self.calendar.clear_selection();
            cx.notify();
        }
        cancelled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn span(anchor: Spot, pointer: Spot) -> [String; 4] {
        let fields = Selection { anchor, pointer }.fields();
        [
            fields.date,
            fields.start_time,
            fields.end_date,
            fields.end_time,
        ]
    }

    #[test]
    fn a_selection_runs_from_its_first_spot_through_its_last() {
        let (morning, evening) = (Spot::Slot(day(22), 540), Spot::Slot(day(22), 1080));
        assert_eq!(span(morning, morning), ["2026-12-22", "09:00", "", "10:00"]);
        assert_eq!(span(evening, morning), ["2026-12-22", "09:00", "", "18:15"]);
        // The later day counts even when its time is the earlier one.
        let across = ["2026-12-22", "18:00", "2026-12-24", "09:15"];
        assert_eq!(span(evening, Spot::Slot(day(24), 540)), across);
        assert_eq!(span(Spot::Slot(day(24), 540), evening), across);
        assert_eq!(
            span(evening, Spot::Slot(day(22), 1425)),
            ["2026-12-22", "18:00", "2026-12-23", "00:00"]
        );
        assert_eq!(
            span(Spot::Day(day(9)), Spot::Day(day(9))),
            ["2026-12-09", "09:00", "", "10:00"]
        );
        assert_eq!(
            span(Spot::Day(day(11)), Spot::Day(day(9))),
            ["2026-12-09", "09:00", "2026-12-11", "17:00"]
        );
    }
}
