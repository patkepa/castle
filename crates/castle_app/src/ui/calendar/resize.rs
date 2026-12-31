//! Move a timed event or drag either endpoint between calendar columns.

mod touch;

use super::{
    entry::ENTRY,
    model::{SLOT_MINUTES, event_end, minute},
    *,
};
use crate::ui::brick::FADED_INK;
use chrono::{NaiveDateTime, TimeDelta};
use gpui::{CursorStyle, MouseDownEvent, MouseMoveEvent, MouseUpEvent};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Start,
    End,
    Body,
}

fn minutes(time: NaiveDateTime) -> u32 {
    time.hour() * 60 + time.minute()
}

pub(super) struct EventDrag {
    pub(super) original: CalendarEvent,
    pub(super) preview: CalendarEvent,
    part: Part,
    /// The column pressed can be a continuation or a later weekly occurrence.
    day: NaiveDate,
    origin: Pixels,
    start: NaiveDateTime,
    end: NaiveDateTime,
    shift: TimeDelta,
    moved: bool,
    /// Latest finger position while a frame is pending for edge scrolling.
    scroll_at: Option<gpui::Point<Pixels>>,
}

impl EventDrag {
    fn new(event: &CalendarEvent, part: Part, day: NaiveDate, origin: Pixels) -> Option<Self> {
        let start = minute(&event.start_time)?;
        let date = NaiveDate::parse_from_str(&event.date, "%Y-%m-%d").ok()?;
        let (last, end) = event_end(event).unwrap_or_else(|| {
            let end = event
                .end_time
                .as_deref()
                .and_then(minute)
                .unwrap_or_else(|| (start + 60).min(DAY_END));
            (date, end)
        });
        Some(Self {
            original: event.clone(),
            preview: event.clone(),
            part,
            day,
            origin,
            start: date.and_hms_opt(0, 0, 0)? + TimeDelta::minutes(start.into()),
            end: last.and_hms_opt(0, 0, 0)? + TimeDelta::minutes(end.into()),
            shift: TimeDelta::zero(),
            moved: false,
            scroll_at: None,
        })
    }

    pub(super) fn pending_click(&self) -> bool {
        self.part == Part::Body && !self.moved
    }

    fn update(&mut self, day: NaiveDate, y: Pixels, hour_height: f32) -> bool {
        let delta = f32::from(y - self.origin) * 60. / hour_height;
        let slot = SLOT_MINUTES as f32;
        // A horizontal drag preserves off-grid times. Midnight at the bottom
        // of a column is 24:00 for positioning, 00:00 on the next date on disk.
        let initial = match self.part {
            Part::Start => minutes(self.start),
            Part::End if minutes(self.end) == 0 => DAY_END,
            Part::End => minutes(self.end),
            Part::Body => 0,
        } as f32;
        let vertical = if delta.abs() < slot / 2. {
            0.
        } else {
            let snapped = ((initial + delta) / slot).round() * slot;
            match self.part {
                Part::Body => snapped,
                Part::Start => snapped.clamp(0., (DAY_END - SLOT_MINUTES) as f32) - initial,
                Part::End => snapped.clamp(0., DAY_END as f32) - initial,
            }
        };
        self.apply_shift(
            (day - self.day) + TimeDelta::minutes(vertical as i64),
            false,
        )
    }

    fn apply_shift(&mut self, shift: TimeDelta, whole_days: bool) -> bool {
        let duration = self.end - self.start;
        let shrink = (duration - TimeDelta::minutes(SLOT_MINUTES.into())).max(TimeDelta::zero());
        // Dragging a Month handle past the other end must not change the hour.
        let shrink = if whole_days {
            TimeDelta::days(shrink.num_days())
        } else {
            shrink
        };
        let shift = match self.part {
            Part::Start => shift.min(shrink),
            Part::End => shift.max(-shrink),
            Part::Body => shift,
        };
        if shift == self.shift {
            return false;
        }
        self.moved = true;
        self.shift = shift;
        if shift.is_zero() {
            self.preview.clone_from(&self.original);
            return true;
        }
        let start = if self.part == Part::End {
            self.start
        } else {
            self.start + shift
        };
        let end = if self.part == Part::Start {
            self.end
        } else {
            self.end + shift
        };
        self.preview.date = start.date().to_string();
        self.preview.start_time = minutes_label(minutes(start));
        self.preview.end_date = (end.date() != start.date()).then(|| end.date().to_string());
        self.preview.end_time = if self.part == Part::Body
            && self.original.end_time.is_none()
            && self.preview.end_date.is_none()
            && duration == TimeDelta::hours(1)
        {
            None
        } else {
            Some(minutes_label(minutes(end)))
        };
        true
    }
}

impl CastleApp {
    pub(super) fn event_drag_targets(
        &self,
        mut entry: Stateful<Div>,
        item: Item<'_>,
        day: NaiveDate,
        height: Pixels,
        on_white: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if self.calendar.busy() || self.calendar.selection.is_some() {
            return entry;
        }
        let id = item.note_id.to_owned();
        entry = entry.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, mouse: &MouseDownEvent, window, cx| {
                if !window.last_input_was_touch() {
                    this.begin_event_drag(&id, Part::Body, day, mouse.position.y, cx);
                }
            }),
        );
        for (edge, visible) in [(Part::Start, item.starts_here), (Part::End, item.ends_here)] {
            if !visible {
                continue;
            }
            let held = self
                .calendar
                .event_drag
                .as_ref()
                .is_some_and(|drag| drag.original.note_id == item.note_id && drag.part == edge);
            if self.calendar.event_drag.is_some() && !held {
                continue;
            }
            let id = item.note_id.to_owned();
            let handle = div().absolute().left_0().right_0().flex().justify_center();
            let handle = if height < px(14.) {
                // Stagger the grips like the touch handles so the middle of
                // a compact entry can still be clicked or dragged.
                handle
                    .top_0()
                    .bottom(px(GAP))
                    .items_center()
                    .when(edge == Part::Start, |area| area.left(relative(0.75)))
                    .when(edge == Part::End, |area| area.right(relative(0.75)))
            } else {
                handle
                    .h((height / 4.).min(px(8.)))
                    .when(edge == Part::Start, |area| {
                        area.top_0().items_start().pt(px(2.))
                    })
                    .when(edge == Part::End, |area| {
                        area.bottom_0().items_end().pb(px(GAP + 2.))
                    })
            };
            let handle = handle
                .cursor(CursorStyle::ResizeUpDown)
                .child(
                    div()
                        .w(px(18.))
                        .max_w_full()
                        .h(px(2.))
                        .rounded(px(1.))
                        .bg(rgb(if on_white { FADED_INK } else { QUIET }))
                        .when(!held, |bar| {
                            bar.opacity(0.).group_hover(ENTRY, |bar| bar.opacity(1.))
                        }),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, mouse: &MouseDownEvent, window, cx| {
                        if window.last_input_was_touch() {
                            return;
                        }
                        cx.stop_propagation();
                        this.begin_event_drag(&id, edge, day, mouse.position.y, cx);
                    }),
                );
            entry = entry.child(handle);
        }
        entry
    }

    fn begin_event_drag(
        &mut self,
        id: &str,
        part: Part,
        day: NaiveDate,
        y: Pixels,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.calendar.busy() || !self.can_leave_calendar_form(AfterEdit::Stay, cx) {
            return false;
        }
        let Some(event) = self.library_state.snapshot().and_then(|library| {
            library
                .calendar_events
                .iter()
                .find(|event| event.note_id == id)
        }) else {
            return false;
        };
        let origin = y - self.calendar.time_scroll.offset().y;
        self.calendar.touch_event = None;
        self.calendar.event_drag = EventDrag::new(event, part, day, origin).map(Box::new);
        self.calendar.hovered_slot = None;
        cx.notify();
        self.calendar.event_drag.is_some()
    }

    fn update_event_drag(&mut self, day: NaiveDate, y: Pixels, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.calendar.event_drag else {
            return;
        };
        let changed = if self.calendar.view == View::Month {
            drag.apply_shift(day - drag.day, true)
        } else {
            drag.update(
                day,
                y - self.calendar.time_scroll.offset().y,
                self.calendar.hour_height,
            )
        };
        if changed {
            cx.notify();
        }
    }

    fn finish_event_drag(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if let Some(drag) = &self.calendar.event_drag
            && drag.preview != drag.original
            && self.can_leave_calendar_form(AfterEdit::Stay, cx)
        {
            self.save_calendar_drag(window, cx);
        } else {
            self.calendar.event_drag = None;
        }
        cx.notify();
    }

    pub(super) fn event_track(&self, day: NaiveDate, cx: &mut Context<Self>) -> Div {
        if self.calendar.busy() {
            return div();
        }
        div()
            .when_some(self.calendar.event_drag.as_ref(), |track, drag| {
                track.cursor(if drag.part == Part::Body {
                    CursorStyle::ClosedHand
                } else {
                    CursorStyle::ResizeUpDown
                })
            })
            .on_mouse_move(cx.listener(move |this, mouse: &MouseMoveEvent, _, cx| {
                if this.calendar.event_drag.is_none() || this.calendar.touch_event.is_some() {
                    return;
                }
                if mouse.pressed_button != Some(MouseButton::Left) {
                    this.cancel_calendar_selection(cx);
                } else {
                    this.update_event_drag(day, mouse.position.y, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, mouse: &MouseUpEvent, window, cx| {
                    if this.calendar.event_drag.is_none() || this.calendar.touch_event.is_some() {
                        return;
                    }
                    cx.stop_propagation();
                    this.update_event_drag(day, mouse.position.y, cx);
                    this.finish_event_drag(window, cx);
                }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_runtime::{CalendarEventFields, CalendarEventRecurrence};

    fn event() -> CalendarEvent {
        CalendarEvent {
            id: "dinner".into(),
            note_id: "dinner".into(),
            route: String::new(),
            date: "2026-12-24".into(),
            start_time: "22:30".into(),
            end_time: Some("23:30".into()),
            end_date: None,
            recurrence: Some(CalendarEventRecurrence::Weekly),
            repeat_until: Some("2027-01-28".into()),
            title: "Dinner".into(),
            description: String::new(),
            kind: CalendarEventKind::Social,
            color: Some(CalendarEventColor::Green),
            people: Vec::new(),
        }
    }

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()
    }

    #[test]
    fn dragging_a_later_occurrence_uses_the_column_difference_and_keeps_the_other_end_fixed() {
        let mut event = event();
        event.end_date = Some("2026-12-26".into());
        let later = day() + TimeDelta::weeks(1);
        let mut drag = EventDrag::new(&event, Part::Start, later, px(0.)).unwrap();
        drag.update(
            later + TimeDelta::days(1),
            px(DEFAULT_HOUR_HEIGHT / 2.),
            DEFAULT_HOUR_HEIGHT,
        );
        assert_eq!(drag.preview.date, "2026-12-25");
        assert_eq!(drag.preview.start_time, "23:00");
        assert_eq!(drag.preview.end_date, event.end_date);
        assert_eq!(drag.preview.end_time, event.end_time);
        drag.update(later + TimeDelta::days(3), px(0.), DEFAULT_HOUR_HEIGHT);
        assert_eq!(drag.preview.date, "2026-12-26");
        assert_eq!(drag.preview.start_time, "23:15");
        assert!(drag.preview.end_date.is_none());
        CalendarEventFields::from(&drag.preview).validate().unwrap();
    }

    #[test]
    fn moving_the_middle_of_an_event_preserves_duration_across_midnight() {
        let mut event = event();
        event.end_date = Some("2026-12-26".into());
        let middle = day() + TimeDelta::days(1);
        let mut drag = EventDrag::new(&event, Part::Body, middle, px(0.)).unwrap();
        drag.update(day(), px(DEFAULT_HOUR_HEIGHT), DEFAULT_HOUR_HEIGHT);
        assert_eq!(drag.preview.date, "2026-12-23");
        assert_eq!(drag.preview.start_time, "23:30");
        assert_eq!(drag.preview.end_date.as_deref(), Some("2026-12-26"));
        assert_eq!(drag.preview.end_time.as_deref(), Some("00:30"));
        assert_eq!(drag.preview.recurrence, event.recurrence);
        assert_eq!(drag.preview.repeat_until, event.repeat_until);
        assert_eq!(CalendarEventFields::from(&drag.preview).color, event.color);
    }

    #[test]
    fn resizing_the_end_to_midnight_keeps_the_weekly_series_on_its_original_dates() {
        let event = event();
        let mut drag = EventDrag::new(&event, Part::End, day(), px(0.)).unwrap();
        assert!(drag.update(day(), px(DEFAULT_HOUR_HEIGHT), DEFAULT_HOUR_HEIGHT));
        let mut expected = event.clone();
        expected.end_time = Some("00:00".into());
        expected.end_date = Some("2026-12-25".into());
        assert_eq!(drag.preview, expected);
        CalendarEventFields::from(&drag.preview).validate().unwrap();

        let mut earlier = EventDrag::new(&drag.preview, Part::End, day(), px(0.)).unwrap();
        earlier.update(day(), px(-DEFAULT_HOUR_HEIGHT / 2.), DEFAULT_HOUR_HEIGHT);
        assert_eq!(earlier.preview, event);
    }

    #[test]
    fn resizing_limits_the_duration_and_restores_off_grid_times_on_return() {
        let mut event = event();
        event.start_time = "22:35".into();
        let mut drag = EventDrag::new(&event, Part::Start, day(), px(100.)).unwrap();
        assert!(!drag.update(day(), px(102.), DEFAULT_HOUR_HEIGHT));
        assert!(drag.update(day(), px(200.), DEFAULT_HOUR_HEIGHT));
        assert_eq!(drag.preview.start_time, "23:15");
        assert!(drag.update(day(), px(100.), DEFAULT_HOUR_HEIGHT));
        assert_eq!(drag.preview, event);

        let mut drag = EventDrag::new(&event, Part::End, day(), px(100.)).unwrap();
        drag.update(day(), px(0.), DEFAULT_HOUR_HEIGHT);
        assert_eq!(drag.preview.end_time.as_deref(), Some("22:50"));
    }
}
