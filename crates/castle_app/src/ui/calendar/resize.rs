//! Drag a timed event's real endpoints, keeping the other endpoint fixed.

use super::{
    model::{SLOT_MINUTES, event_end, minute},
    *,
};
use gpui::{CursorStyle, MouseDownEvent, MouseMoveEvent, MouseUpEvent};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    Start,
    End,
}

pub(super) struct Resize {
    pub(super) original: CalendarEvent,
    pub(super) preview: CalendarEvent,
    edge: Edge,
    /// Pointer height in the scrolling track at mouse-down.
    origin: Pixels,
    date: NaiveDate,
    start: u32,
    end: u32,
    last: NaiveDate,
    minute: u32,
}

impl Resize {
    fn new(event: &CalendarEvent, edge: Edge, origin: Pixels) -> Option<Self> {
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
            edge,
            origin,
            date,
            start,
            end,
            last,
            minute: if edge == Edge::Start { start } else { end },
        })
    }

    fn update(&mut self, y: Pixels) -> bool {
        let delta = f32::from(y - self.origin) * 60. / HOUR_HEIGHT;
        let slot = SLOT_MINUTES as f32;
        let initial = if self.edge == Edge::Start {
            self.start
        } else {
            self.end
        };
        let single_day = self.last == self.date;
        let snapped = (((initial as f32 + delta) / slot).round() * slot) as u32;
        let minute = match self.edge {
            // A press or a return to the original position keeps off-grid times intact.
            _ if delta.abs() < slot / 2. => initial,
            Edge::Start => {
                let limit = if single_day { self.end } else { DAY_END };
                snapped.min(limit.saturating_sub(SLOT_MINUTES))
            }
            Edge::End => {
                let limit = if single_day { self.start } else { 0 };
                snapped.clamp((limit + SLOT_MINUTES).min(DAY_END), DAY_END)
            }
        };
        if minute == self.minute {
            return false;
        }
        self.minute = minute;
        if minute == initial {
            self.preview.clone_from(&self.original);
            return true;
        }
        let end = match self.edge {
            Edge::Start => {
                self.preview.start_time = minutes_label(minute);
                // Fix an implicit one-hour end before changing the start.
                self.end
            }
            Edge::End => minute,
        };
        self.preview.end_time = Some(minutes_label(end % DAY_END));
        let end_date = if end == DAY_END {
            self.last.succ_opt().unwrap_or(self.last)
        } else {
            self.last
        };
        self.preview.end_date = (end_date != self.date).then(|| end_date.to_string());
        true
    }
}

impl CastleApp {
    pub(super) fn event_resize_handles(
        &self,
        mut entry: Stateful<Div>,
        item: Item<'_>,
        height: Pixels,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if self.calendar.busy() || self.calendar.selection.is_some() {
            return entry;
        }
        entry = entry.relative().group("timed-event");
        for (edge, visible) in [(Edge::Start, item.starts_here), (Edge::End, item.ends_here)] {
            if !visible {
                continue;
            }
            let held = self
                .calendar
                .resize
                .as_ref()
                .is_some_and(|drag| drag.original.note_id == item.note_id && drag.edge == edge);
            if self.calendar.resize.is_some() && !held {
                continue;
            }
            let id = item.note_id.to_owned();
            let handle = div()
                .absolute()
                .left_0()
                .right_0()
                .h((height / 4.).clamp(px(3.), px(7.)))
                .flex()
                .justify_center()
                .when(edge == Edge::Start, |area| area.top_0().items_start())
                .when(edge == Edge::End, |area| area.bottom_0().items_end())
                .cursor(CursorStyle::ResizeUpDown)
                .child(
                    div()
                        .w(px(22.))
                        .max_w_full()
                        .h(px(2.))
                        .rounded_full()
                        .bg(rgb(ACCENT_HOVER))
                        .when(!held, |bar| {
                            bar.opacity(0.)
                                .group_hover("timed-event", |s| s.opacity(1.))
                        }),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, mouse: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if this.calendar.busy() || !this.can_leave_calendar_form(cx) {
                            return;
                        }
                        let Some(event) = this.library_state.snapshot().and_then(|library| {
                            library
                                .calendar_events
                                .iter()
                                .find(|event| event.note_id == id)
                        }) else {
                            return;
                        };
                        let origin = mouse.position.y - this.calendar.time_scroll.offset().y;
                        this.calendar.resize = Resize::new(event, edge, origin).map(Box::new);
                        this.calendar.hovered_slot = None;
                        cx.notify();
                    }),
                );
            entry = entry.child(handle);
        }
        entry
    }

    pub(super) fn resize_tracks(&self, cx: &mut Context<Self>) -> Div {
        if self.calendar.busy() {
            return div();
        }
        div()
            .when(self.calendar.resize.is_some(), |tracks| {
                tracks.cursor(CursorStyle::ResizeUpDown)
            })
            .on_mouse_move(cx.listener(|this, mouse: &MouseMoveEvent, _, cx| {
                let Some(drag) = &mut this.calendar.resize else {
                    return;
                };
                if mouse.pressed_button != Some(MouseButton::Left) {
                    this.cancel_calendar_selection(cx);
                } else if drag.update(mouse.position.y - this.calendar.time_scroll.offset().y) {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, mouse: &MouseUpEvent, window, cx| {
                    let Some(drag) = &mut this.calendar.resize else {
                        return;
                    };
                    drag.update(mouse.position.y - this.calendar.time_scroll.offset().y);
                    if drag.preview != drag.original && this.can_leave_calendar_form(cx) {
                        this.save_calendar_resize(window, cx);
                    } else {
                        this.calendar.resize = None;
                    }
                    cx.notify();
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
            people: Vec::new(),
        }
    }

    #[test]
    fn resizing_the_end_to_midnight_keeps_the_weekly_series_on_its_original_dates() {
        let event = event();
        let mut drag = Resize::new(&event, Edge::End, px(0.)).unwrap();
        assert!(drag.update(px(HOUR_HEIGHT)));
        let mut expected = event.clone();
        expected.end_time = Some("00:00".into());
        expected.end_date = Some("2026-12-25".into());
        assert_eq!(drag.preview, expected);
        CalendarEventFields::from(&drag.preview).validate().unwrap();

        let mut earlier = Resize::new(&drag.preview, Edge::End, px(0.)).unwrap();
        earlier.update(px(-HOUR_HEIGHT / 2.));
        assert_eq!(earlier.preview, event);
    }

    #[test]
    fn resizing_limits_the_duration_and_restores_off_grid_times_on_return() {
        let mut event = event();
        event.start_time = "22:35".into();
        let mut drag = Resize::new(&event, Edge::Start, px(100.)).unwrap();
        assert!(!drag.update(px(102.)));
        assert!(drag.update(px(200.)));
        assert_eq!(drag.preview.start_time, "23:15");
        assert!(drag.update(px(100.)));
        assert_eq!(drag.preview, event);

        let mut drag = Resize::new(&event, Edge::End, px(100.)).unwrap();
        drag.update(px(0.));
        assert_eq!(drag.preview.end_time.as_deref(), Some("22:50"));
    }
}
