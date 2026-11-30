mod model;

use std::{collections::HashSet, time::Duration};

use castle_runtime::{AppSnapshot, CalendarEvent, CalendarEventKind};
use chrono::{Datelike, Local, NaiveDate, Timelike};
use gpui::{
    AnyElement, Context, Div, FontWeight, ScrollHandle, SharedString, Stateful, div, point,
    prelude::*, px, relative, rgb,
};

use super::CastleApp;
use crate::{route::Route, theme::*};
use model::{
    DAY_END, Item, ItemKind, View, minutes_label, month_days, place, scheduled_items, week_days,
};

const HOUR_HEIGHT: f32 = 56.0;
const TIME_LABEL_WIDTH: f32 = 56.0;
const SCHEDULED_TASK: u32 = 0x6faa87;
const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const POLISH_MONTHS: [&str; 12] = [
    "Styczeń",
    "Luty",
    "Marzec",
    "Kwiecień",
    "Maj",
    "Czerwiec",
    "Lipiec",
    "Sierpień",
    "Wrzesień",
    "Październik",
    "Listopad",
    "Grudzień",
];

pub(super) struct CalendarState {
    anchor: NaiveDate,
    view: View,
    time_scroll: ScrollHandle,
    selected_event: Option<String>,
    clock: Option<gpui::Task<()>>,
}

impl CalendarState {
    fn new(date: Option<NaiveDate>) -> Self {
        let now = Local::now();
        let anchor = date.unwrap_or_else(|| now.date_naive());
        let time_scroll = ScrollHandle::new();
        let first_hour = if anchor == now.date_naive() {
            now.hour().saturating_sub(1)
        } else {
            8
        };
        time_scroll.set_offset(point(px(0.), px(-(first_hour as f32) * HOUR_HEIGHT)));
        Self {
            anchor,
            view: View::Week,
            time_scroll,
            selected_event: None,
            clock: None,
        }
    }

    pub(super) fn live(
        date: Option<NaiveDate>,
        event: Option<String>,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        let mut state = Self::new(date);
        state.selected_event = event;
        let background = cx.background_executor().clone();
        state.clock = Some(cx.spawn(async move |this, cx| {
            loop {
                background
                    .timer(Duration::from_secs(u64::from(60 - Local::now().second())))
                    .await;
                if this.update(&mut *cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        }));
        state
    }

    pub(super) fn stop_clock(&mut self) {
        self.clock = None;
    }
}

impl Default for CalendarState {
    fn default() -> Self {
        Self::new(None)
    }
}

struct CalendarDay<'a> {
    date: NaiveDate,
    items: Vec<Item<'a>>,
}

impl CastleApp {
    pub(super) fn render_calendar(&self, library: &AppSnapshot, cx: &mut Context<Self>) -> Div {
        let view = self.calendar.view;
        let anchor = self.calendar.anchor;
        let now = Local::now();
        let today = now.date_naive();
        let dates = match view {
            View::Day => vec![anchor],
            View::Week => week_days(anchor),
            View::Month => month_days(anchor, false),
            View::Year => Vec::new(),
        };
        let days = dates
            .into_iter()
            .map(|date| CalendarDay {
                date,
                items: scheduled_items(&library.calendar_events, &library.tasks, date),
            })
            .collect::<Vec<_>>();
        let detail = period_detail(library, &days, view, anchor, today);
        let body = match view {
            View::Day | View::Week => {
                self.render_time_grid(days, today, now.hour() * 60 + now.minute(), cx)
            }
            View::Month => self.render_month(days, today, cx),
            View::Year => self.render_calendar_year(today, cx),
        };
        let selected = self.calendar.selected_event.as_ref().and_then(|id| {
            library
                .calendar_events
                .iter()
                .find(|event| &event.note_id == id || &event.id == id)
        });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .bg(rgb(CANVAS))
            .child(self.render_calendar_toolbar(detail, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .when_some(selected, |row, event| {
                        row.child(self.render_event_details(event, cx))
                    }),
            )
    }

    fn render_event_details(
        &self,
        event: &CalendarEvent,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let note_id = event.note_id.clone();
        let edit_id = note_id.clone();
        let date = NaiveDate::parse_from_str(&event.date, "%Y-%m-%d")
            .ok()
            .map_or_else(
                || event.date.clone(),
                |date| date.format("%A %-d %B %Y").to_string(),
            );
        let time = match (&event.end_time, &event.end_date) {
            (Some(end), Some(last_day)) => {
                format!("{} · ends {last_day} at {end}", event.start_time)
            }
            (Some(end), None) => format!("{}–{end}", event.start_time),
            (None, _) => event.start_time.clone(),
        };
        let kind = if event.kind == CalendarEventKind::Work {
            "Work"
        } else {
            "Social"
        };
        div()
            .id("calendar-event-details")
            .w(px(272.0))
            .flex_none()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .border_l_1()
            .border_color(rgb(LINE))
            .bg(rgb(NAV))
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(event.title.clone()),
                    )
                    .child(
                        calendar_button("close-calendar-details", "Close", false).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.close_calendar_details(window, cx);
                            }),
                        ),
                    ),
            )
            .child(div().text_sm().text_color(rgb(TEXT_SECONDARY)).child(date))
            .child(div().text_sm().text_color(rgb(TEXT_SECONDARY)).child(time))
            .child(div().text_xs().text_color(rgb(MUTED)).child(kind))
            .when(event.recurrence.is_some(), |panel| {
                let recurrence = event.repeat_until.as_ref().map_or_else(
                    || "Repeats weekly".to_owned(),
                    |date| format!("Repeats weekly until {date}"),
                );
                panel.child(div().text_xs().text_color(rgb(MUTED)).child(recurrence))
            })
            .when_some(event.project.as_ref(), |panel, project| {
                panel.child(div().text_sm().child(project.title.clone()))
            })
            .when(!event.people.is_empty(), |panel| {
                panel.child(
                    div().text_sm().child(
                        event
                            .people
                            .iter()
                            .map(|person| person.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", "),
                    ),
                )
            })
            .when(!event.description.is_empty(), |panel| {
                panel.child(div().text_sm().child(event.description.clone()))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        calendar_button("calendar-event-note", "Open note", false).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.navigate(Route::Note(note_id.clone()), cx);
                                this.focus_shell(window);
                            }),
                        ),
                    )
                    .child(
                        calendar_button("calendar-event-source", "Edit Markdown", false).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.navigate(Route::Note(edit_id.clone()), cx);
                                this.start_editing(window, cx);
                            }),
                        ),
                    ),
            )
    }

    pub(super) fn close_calendar_details(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if matches!(self.route, Route::Calendar { .. })
            && self.calendar.selected_event.take().is_some()
        {
            self.focus_shell(window);
            cx.notify();
            return true;
        }
        false
    }

    fn render_calendar_toolbar(&self, detail: String, cx: &mut Context<Self>) -> Div {
        let view = self.calendar.view;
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
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        calendar_button("calendar-previous", "‹", false).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.calendar.anchor =
                                    this.calendar.view.shift(this.calendar.anchor, false);
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        calendar_button("calendar-today", "Today", false).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.calendar.anchor = Local::now().date_naive();
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        calendar_button("calendar-next", "›", false).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.calendar.anchor =
                                    this.calendar.view.shift(this.calendar.anchor, true);
                                cx.notify();
                            },
                        )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(view.period_label(self.calendar.anchor)),
                    )
                    .child(div().text_xs().text_color(rgb(MUTED)).child(detail)),
            )
            .child(
                div()
                    .flex()
                    .gap_1()
                    .children(View::ALL.into_iter().map(|candidate| {
                        calendar_button(candidate.label(), candidate.label(), view == candidate)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.calendar.view = candidate;
                                cx.notify();
                            }))
                    })),
            )
    }

    fn render_time_grid(
        &self,
        days: Vec<CalendarDay<'_>>,
        today: NaiveDate,
        now_minute: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let wide = self.calendar.view == View::Week;
        let labels = div()
            .w(px(TIME_LABEL_WIDTH))
            .flex_none()
            .bg(rgb(NAV))
            .children((0..24).map(|hour| {
                div()
                    .h(px(HOUR_HEIGHT))
                    .px_2()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(minutes_label(hour * 60))
            }));
        let headings = div()
            .flex()
            .flex_none()
            .h(px(42.0))
            .bg(rgb(NAV))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(div().w(px(TIME_LABEL_WIDTH)).flex_none())
            .children(days.iter().map(|day| {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .px_2()
                    .border_l_1()
                    .border_color(rgb(LINE))
                    .text_sm()
                    .text_color(rgb(if day.date == today {
                        ACCENT_HOVER
                    } else {
                        TEXT
                    }))
                    .child(day.date.format("%a %-d").to_string())
            }));
        let tracks = div()
            .flex()
            .child(labels)
            .children(days.into_iter().map(|day| {
                let is_today = day.date == today;
                let mut timeline =
                    div()
                        .relative()
                        .h(px(HOUR_HEIGHT * 24.0))
                        .children((0..24).map(|_| {
                            div()
                                .h(px(HOUR_HEIGHT))
                                .border_t_1()
                                .border_color(rgb(LINE))
                        }));
                for placed in place(day.items) {
                    let width = 1.0 / placed.lanes as f32;
                    let offset = placed.lane as f32 * width;
                    let height = (placed.item.end - placed.item.start) as f32 * HOUR_HEIGHT / 60.0;
                    timeline = timeline.child(
                        div()
                            .absolute()
                            .top(px(placed.item.start as f32 * HOUR_HEIGHT / 60.0))
                            .left(relative(offset))
                            .w(relative(width))
                            .px(px(2.0))
                            .child(
                                self.calendar_note(placed.item, day.date, true, cx)
                                    .h(px(height)),
                            ),
                    );
                }
                if is_today && now_minute < DAY_END {
                    timeline = timeline.child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(now_minute as f32 * HOUR_HEIGHT / 60.0))
                            .h(px(1.0))
                            .bg(rgb(ACCENT)),
                    );
                }
                div()
                    .flex_1()
                    .min_w_0()
                    .border_l_1()
                    .border_color(rgb(LINE))
                    .child(timeline)
            }));
        div()
            .id("calendar-time-grid")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_x_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .h_full()
                    .min_w(px(if wide { 712.0 } else { 300.0 }))
                    .child(headings)
                    .child(
                        div()
                            .id("calendar-hours")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.calendar.time_scroll)
                            .child(tracks),
                    ),
            )
            .into_any_element()
    }

    fn render_month(
        &self,
        days: Vec<CalendarDay<'_>>,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let anchor = self.calendar.anchor;
        div()
            .id("calendar-month-grid")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_scroll()
            .child(
                div()
                    .min_w(px(560.0))
                    .child(
                        div()
                            .grid()
                            .grid_cols(7)
                            .bg(rgb(NAV))
                            .children(WEEKDAYS.map(|label| {
                                div()
                                    .px_3()
                                    .py_2()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child(label)
                            })),
                    )
                    .child(
                        div()
                            .grid()
                            .grid_cols(7)
                            .children(days.into_iter().map(|day| {
                                let date = day.date;
                                div()
                                    .min_w_0()
                                    .min_h(px(100.0))
                                    .p_2()
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .gap_1()
                                    .border_t_1()
                                    .border_r_1()
                                    .border_color(rgb(LINE))
                                    .bg(rgb(if date.month() == anchor.month() {
                                        CANVAS
                                    } else {
                                        PANEL
                                    }))
                                    .child(
                                        calendar_button(
                                            SharedString::from(format!("month-day-{date}")),
                                            date.day().to_string(),
                                            date == today,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.calendar.anchor = date;
                                                this.calendar.view = View::Day;
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                    .children(day.items.into_iter().map(|item| {
                                        self.calendar_note(item, date, false, cx).w_full()
                                    }))
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_calendar_year(&self, today: NaiveDate, cx: &mut Context<Self>) -> AnyElement {
        let year = self.calendar.anchor.year();
        div()
            .id("calendar-year-grid")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_scroll()
            .p_4()
            .child(
                div().min_w(px(520.0)).grid().grid_cols(3).gap_3().children(
                    (1..=12)
                        .filter_map(|month| NaiveDate::from_ymd_opt(year, month, 1))
                        .map(|date| {
                            calendar_button(
                                SharedString::from(format!("year-month-{date}")),
                                format!(
                                    "{} / {}",
                                    date.format("%B"),
                                    POLISH_MONTHS[date.month0() as usize]
                                ),
                                date.month() == today.month() && date.year() == today.year(),
                            )
                            .flex_col()
                            .items_start()
                            .gap_2()
                            .p_3()
                            .border_1()
                            .border_color(rgb(LINE))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.calendar.anchor = date;
                                this.calendar.view = View::Month;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .w_full()
                                    .grid()
                                    .grid_cols(7)
                                    .children(WEEKDAYS.map(|day| {
                                        div()
                                            .text_center()
                                            .text_color(rgb(MUTED))
                                            .child(day[..1].to_owned())
                                    }))
                                    .children(month_days(date, true).into_iter().map(|day| {
                                        let in_month = day.month() == date.month();
                                        div()
                                            .text_center()
                                            .text_color(rgb(if day == today {
                                                ACCENT_HOVER
                                            } else {
                                                TEXT_SECONDARY
                                            }))
                                            .when(in_month, |cell| {
                                                cell.child(day.day().to_string())
                                            })
                                    })),
                            )
                        }),
                ),
            )
            .into_any_element()
    }

    fn calendar_note(
        &self,
        item: Item<'_>,
        day: NaiveDate,
        timed: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let note_id = item.note_id.to_owned();
        let is_event = item.kind == ItemKind::Event;
        let selected = is_event && self.calendar.selected_event.as_deref() == Some(item.note_id);
        let marker = if is_event { ACCENT } else { SCHEDULED_TASK };
        div()
            .id(SharedString::from(format!(
                "calendar-entry-{day}-{note_id}"
            )))
            .tab_index(0)
            .cursor_pointer()
            .overflow_hidden()
            .rounded_sm()
            .px(px(6.0))
            .border_l_2()
            .border_color(rgb(marker))
            .bg(rgb(if selected { PANEL } else { ACTIVE }))
            .hover(|style| style.bg(rgb(HOVER)))
            .focus(|style| style.bg(rgb(HOVER)))
            .on_click(cx.listener(move |this, _, window, cx| {
                if is_event {
                    this.calendar.selected_event = Some(note_id.clone());
                    cx.notify();
                } else {
                    this.navigate(Route::Note(note_id.clone()), cx);
                    this.focus_shell(window);
                }
            }))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(item.title.to_owned()),
            )
            .when(timed, |entry| {
                entry.child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .truncate()
                        .child(item.time()),
                )
            })
    }
}

fn calendar_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .tab_index(0)
        .cursor_pointer()
        .flex()
        .items_center()
        .px_2()
        .py_1()
        .rounded_sm()
        .text_xs()
        .text_color(rgb(if selected {
            ACCENT_HOVER
        } else {
            TEXT_SECONDARY
        }))
        .bg(rgb(if selected { ACTIVE } else { NAV }))
        .hover(|style| style.bg(rgb(HOVER)))
        .focus(|style| style.bg(rgb(HOVER)))
        .child(label.into())
}

fn period_detail(
    library: &AppSnapshot,
    days: &[CalendarDay<'_>],
    view: View,
    anchor: NaiveDate,
    today: NaiveDate,
) -> String {
    if view == View::Year {
        return "12 months".to_owned();
    }
    if view == View::Month {
        let in_month = |date: &str| {
            NaiveDate::parse_from_str(date, "%Y-%m-%d")
                .is_ok_and(|date| date.year() == anchor.year() && date.month() == anchor.month())
        };
        let events = library
            .calendar_events
            .iter()
            .filter(|event| in_month(&event.date))
            .count();
        let tasks = library
            .tasks
            .iter()
            .filter(|task| {
                !task.target_time.is_empty()
                    && task.estimate_minutes > 0
                    && in_month(&task.target_date)
            })
            .count();
        return format_counts(events, tasks);
    }
    let mut events = HashSet::new();
    let mut tasks = HashSet::new();
    for day in days {
        for item in &day.items {
            match item.kind {
                ItemKind::Event => {
                    events.insert(item.note_id);
                }
                ItemKind::Task => {
                    tasks.insert(item.note_id);
                }
            }
        }
    }
    let counts = format_counts(events.len(), tasks.len());
    match view {
        View::Day if anchor == today => format!("Today · {counts}"),
        View::Day if today.succ_opt() == Some(anchor) => format!("Tomorrow · {counts}"),
        View::Day | View::Week => format!("Week {} · {counts}", anchor.iso_week().week()),
        _ => counts,
    }
}

fn format_counts(events: usize, tasks: usize) -> String {
    let events_label = if events == 1 { "event" } else { "events" };
    let tasks_label = if tasks == 1 { "task" } else { "tasks" };
    format!("{events} {events_label} · {tasks} {tasks_label}")
}
