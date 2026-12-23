mod form;
mod model;
pub(in crate::ui) use model::month_days;
mod phone;
mod sidebar;

use std::{collections::HashSet, time::Duration};

use castle_runtime::{AppSnapshot, CalendarEvent, CalendarEventKind};
use chrono::{Datelike, Local, NaiveDate, Timelike};
use gpui::{
    AnyElement, Context, Div, FontWeight, MouseButton, Pixels, ScrollHandle, SharedString,
    Stateful, div, point, prelude::*, px, relative, rgb,
};
use gpui_kit::component::{button::Button, menu::ContextMenuExt, tooltip::Tooltip};

use super::{
    CastleApp,
    controls::{compact_button, outlined_button},
    form_factor::Policy,
    icons::icon,
    library_context::{castle_link, popup_copy, popup_item},
};
use crate::{route::Route, theme::*};
use model::{DAY_END, Item, ItemKind, View, minutes_label, place, scheduled_items, week_days};

const HOUR_HEIGHT: f32 = 56.0;
const TIME_LABEL_WIDTH: f32 = 56.0;
const SLOT_MINUTES: u32 = 15;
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
    open_linked_event: bool,
    clock: Option<gpui::Task<()>>,
    form: Option<form::EventForm>,
    trashed: Option<form::TrashedEvent>,
    loading: bool,
    pub(super) saving: bool,
    error: Option<String>,
    selection: Option<TimeSelection>,
    browsed: Option<sidebar::BrowsedMonth>,
}

impl CalendarState {
    pub(super) fn busy(&self) -> bool {
        self.loading || self.saving
    }

    fn new(date: Option<NaiveDate>, view: View) -> Self {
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
            view,
            time_scroll,
            selected_event: None,
            open_linked_event: false,
            clock: None,
            form: None,
            trashed: None,
            loading: false,
            saving: false,
            error: None,
            selection: None,
            browsed: None,
        }
    }

    pub(super) fn live(
        date: Option<NaiveDate>,
        event: Option<String>,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        Self::open(date, event, View::Week, cx)
    }

    fn open(
        date: Option<NaiveDate>,
        event: Option<String>,
        view: View,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        let mut state = Self::new(date, view);
        state.open_linked_event = event.is_some();
        state.selected_event = event;
        state.start_clock(cx);
        state
    }

    pub(super) fn start_clock(&mut self, cx: &mut Context<CastleApp>) {
        let background = cx.background_executor().clone();
        self.clock = Some(cx.spawn(async move |this, cx| {
            loop {
                background
                    .timer(Duration::from_secs(u64::from(60 - Local::now().second())))
                    .await;
                if this.update(&mut *cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        }));
    }

    /// Resume the previous period and scroll position without reopening a
    /// transient event sheet. Direct links still choose their own date.
    pub(super) fn resume(&mut self, cx: &mut Context<CastleApp>) {
        self.form = None;
        self.selection = None;
        self.open_linked_event = false;
        self.selected_event = None;
        self.error = None;
        self.start_clock(cx);
    }

    pub(super) fn stop_clock(&mut self) {
        self.clock = None;
    }
}

impl CalendarState {
    pub(super) fn for_layout(policy: &Policy) -> Self {
        let view = if policy.starts_on_today {
            View::Day
        } else {
            View::Week
        };
        Self::new(None, view)
    }
}

#[derive(Clone, Copy)]
struct TimeSelection {
    date: NaiveDate,
    anchor: u32,
    minute: u32,
}

impl TimeSelection {
    fn contains(self, date: NaiveDate, minute: u32) -> bool {
        self.date == date
            && (self.anchor.min(self.minute)..=self.anchor.max(self.minute)).contains(&minute)
    }
}

struct CalendarDay<'a> {
    date: NaiveDate,
    items: Vec<Item<'a>>,
}

impl CastleApp {
    pub(super) fn open_linked_calendar_event(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.route, Route::Calendar { .. })
            || !self.calendar.open_linked_event
            || self.library_chooser_visible
            || self.search_palette.is_some()
        {
            return;
        }
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        self.calendar.open_linked_event = false;
        let selected = self.calendar.selected_event.as_ref().and_then(|id| {
            library
                .calendar_events
                .iter()
                .find(|event| &event.id == id || &event.note_id == id)
        });
        if let Some(event) = selected {
            let note_id = event.note_id.clone();
            cx.defer_in(window, move |this, window, cx| {
                if matches!(this.route, Route::Calendar { .. }) {
                    this.edit_calendar_event(note_id, window, cx);
                }
            });
        }
    }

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
        let selected = self.selected_calendar_event(library);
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
                    .when_some(self.calendar.form.as_ref(), |row, form| {
                        row.child(self.render_calendar_form(library, form, cx))
                    })
                    .when(self.calendar.form.is_none(), |row| {
                        row.when_some(selected, |row, event| {
                            row.child(self.render_event_details(event, cx))
                        })
                    }),
            )
            .child(self.render_calendar_feedback(cx))
    }

    fn selected_calendar_event<'a>(&self, library: &'a AppSnapshot) -> Option<&'a CalendarEvent> {
        self.calendar.selected_event.as_ref().and_then(|id| {
            library
                .calendar_events
                .iter()
                .find(|event| &event.note_id == id || &event.id == id)
        })
    }

    fn render_event_details(&self, event: &CalendarEvent, cx: &mut Context<Self>) -> Stateful<Div> {
        let note_id = event.note_id.clone();
        let edit_id = note_id.clone();
        let form_id = note_id.clone();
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
                    // On iPhone the top bar's back button closes the details.
                    .when(!self.on_phone(), |row| {
                        row.child(
                            calendar_button("close-calendar-details", "Close", false).on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.close_calendar_details(window, cx);
                                }),
                            ),
                        )
                    }),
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
                        calendar_button("calendar-edit-event", "Edit event", false).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.edit_calendar_event(form_id.clone(), window, cx);
                            }),
                        ),
                    )
                    .child(
                        calendar_button("calendar-event-note", "Open note", false).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.navigate(Route::Note(note_id.clone()), cx);
                                this.focus_shell(window, cx);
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
        if !matches!(self.route, Route::Calendar { .. }) {
            return false;
        }
        if self.calendar.busy() {
            return true;
        }
        if self.confirm_calendar_discard(cx) {
            return true;
        }
        self.dismiss_calendar_details(window, cx)
    }

    fn dismiss_calendar_details(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let closed_form = self.calendar.form.take().is_some();
        let cleared_selection = self.calendar.selected_event.take().is_some();
        if closed_form || cleared_selection {
            self.calendar.error = None;
            if matches!(self.route, Route::Calendar { .. }) {
                self.focus_shell(window, cx);
            }
            cx.notify();
            return true;
        }
        false
    }

    fn render_calendar_toolbar(&self, detail: String, cx: &mut Context<Self>) -> Div {
        let view = self.calendar.view;
        calendar_toolbar()
            .px_3()
            .py_2()
            .children(self.sidebar_toggle(cx))
            .child(self.calendar_date_controls(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(200.))
                    .gap_1()
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(view.period_label(self.calendar.anchor)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(detail),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_1()
                    .children(View::ALL.into_iter().map(|candidate| {
                        calendar_button(candidate.label(), candidate.label(), view == candidate)
                            .toggled(view == candidate)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.calendar.view = candidate;
                                cx.notify();
                            }))
                    })),
            )
            .child(self.calendar_create_button(cx))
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
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.calendar.anchor =
                            this.calendar.view.shift(this.calendar.anchor, false);
                        cx.notify();
                    })),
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
                outlined_button("calendar-next", false)
                    .h(px(34.))
                    .tooltip(format!(
                        "Next {}",
                        self.calendar.view.label().to_lowercase()
                    ))
                    .child(icon("chevron-right", 16, TEXT_SECONDARY))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.calendar.anchor = this.calendar.view.shift(this.calendar.anchor, true);
                        cx.notify();
                    })),
            )
    }

    fn calendar_create_button(&self, cx: &mut Context<Self>) -> Button {
        super::controls::primary_action("calendar-create-event", "New event", cx)
            .icon(gpui_kit::component::Icon::default().path("16/small-plus"))
            .on_click(
                cx.listener(|this, _, window, cx| this.new_calendar_event_at_anchor(window, cx)),
            )
    }

    /// Starts a new event on the shown day: at the next quarter hour today,
    /// or at 9:00 on any other day.
    pub(in crate::ui) fn new_calendar_event_at_anchor(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let date = self.calendar.anchor;
        let now = Local::now();
        let minute = if date == now.date_naive() {
            ((now.hour() * 60 + now.minute()).div_ceil(15) * 15).min(23 * 60 + 45)
        } else {
            9 * 60
        };
        self.new_calendar_event(date, minute, None, window, cx);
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
        let all_day = days
            .iter()
            .any(|day| day.items.iter().any(Item::all_day))
            .then(|| {
                div()
                    .id("calendar-all-day")
                    .flex()
                    .flex_none()
                    .max_h(px(112.))
                    .overflow_y_scroll()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(NAV))
                    .child(
                        div()
                            .w(px(TIME_LABEL_WIDTH))
                            .flex_none()
                            .p_1()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child("All day"),
                    )
                    .children(days.iter().map(|day| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .p_1()
                            .gap_1()
                            .border_l_1()
                            .border_color(rgb(LINE))
                            .children(
                                day.items
                                    .iter()
                                    .filter(|item| item.all_day())
                                    .map(|item| self.calendar_note(*item, day.date, None, cx)),
                            )
                    }))
            });
        let tracks = div()
            .flex()
            .child(labels)
            .children(days.into_iter().map(|day| {
                let is_today = day.date == today;
                let date = day.date;
                let mut timeline = div()
                    .id(SharedString::from(format!("calendar-track-{date}")))
                    .relative()
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            let Some(selection) = this.calendar.selection.take() else {
                                return;
                            };
                            let start = selection.anchor.min(selection.minute);
                            let end = (selection.anchor != selection.minute)
                                .then(|| selection.anchor.max(selection.minute) + SLOT_MINUTES);
                            this.new_calendar_event(selection.date, start, end, window, cx);
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if this
                                .calendar
                                .selection
                                .is_some_and(|selection| selection.date == date)
                            {
                                this.calendar.selection = None;
                                cx.notify();
                            }
                        }),
                    )
                    .h(px(HOUR_HEIGHT * 24.0))
                    .children((0..DAY_END / SLOT_MINUTES).map(|slot| {
                        let time = slot * SLOT_MINUTES;
                        let selected = self
                            .calendar
                            .selection
                            .is_some_and(|range| range.contains(date, time));
                        div()
                            .id(SharedString::from(format!("calendar-slot-{date}-{time}")))
                            .h(px(HOUR_HEIGHT / 4.0))
                            .when(slot % 4 == 0, |row| {
                                row.tab_index(0).border_t_1().border_color(rgb(LINE))
                            })
                            .when(selected, |row| row.bg(rgb(ACTIVE)))
                            .cursor_pointer()
                            .hover(|row| row.bg(rgb(HOVER)))
                            .focus(|row| row.bg(rgb(HOVER)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if !this.calendar.busy() {
                                        this.calendar.selection = Some(TimeSelection {
                                            date,
                                            anchor: time,
                                            minute: time,
                                        });
                                        cx.notify();
                                    }
                                }),
                            )
                            .on_mouse_move(cx.listener(
                                move |this, event: &gpui::MouseMoveEvent, _, cx| {
                                    if event.pressed_button == Some(MouseButton::Left)
                                        && let Some(selection) = &mut this.calendar.selection
                                        && selection.date == date
                                        && selection.minute != time
                                    {
                                        selection.minute = time;
                                        cx.notify();
                                    }
                                },
                            ))
                            .on_click(cx.listener(
                                move |this, event: &gpui::ClickEvent, window, cx| {
                                    if matches!(event, gpui::ClickEvent::Keyboard(_)) {
                                        this.new_calendar_event(date, time, None, window, cx);
                                    }
                                },
                            ))
                    }));
                for placed in place(
                    day.items
                        .into_iter()
                        .filter(|item| !item.all_day())
                        .collect(),
                ) {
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
                            .child(self.calendar_note(placed.item, day.date, Some(px(height)), cx)),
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
                    .children(all_day)
                    .child(
                        div()
                            .id("calendar-hours")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.calendar.time_scroll)
                            .pb(self.scroll_clearance())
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
                                        div()
                                            .w_full()
                                            .flex()
                                            .justify_between()
                                            .child(
                                                calendar_button(
                                                    SharedString::from(format!("month-day-{date}")),
                                                    date.day().to_string(),
                                                    date == today,
                                                )
                                                .accessibility_label(
                                                    date.format("%A, %B %-d, %Y").to_string(),
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.calendar.anchor = date;
                                                    this.calendar.view = View::Day;
                                                    cx.notify();
                                                })),
                                            )
                                            .child(
                                                outlined_button(
                                                    SharedString::from(format!(
                                                        "month-create-{date}"
                                                    )),
                                                    false,
                                                )
                                                .h(px(34.))
                                                .tooltip(format!(
                                                    "New event on {}",
                                                    date.format("%B %-d, %Y")
                                                ))
                                                .child(icon("plus", 12, TEXT_SECONDARY))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.new_calendar_event(
                                                            date,
                                                            9 * 60,
                                                            None,
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                )),
                                            ),
                                    )
                                    .children(
                                        day.items
                                            .into_iter()
                                            .map(|item| self.calendar_note(item, date, None, cx)),
                                    )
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
                            let title = format!(
                                "{} / {}",
                                date.format("%B"),
                                POLISH_MONTHS[date.month0() as usize]
                            );
                            let current =
                                date.month() == today.month() && date.year() == today.year();
                            gpui_kit::base::Button::new(SharedString::from(format!(
                                "year-month-{date}"
                            )))
                            .accessibility_label(title.clone())
                            .rounded(px(2.))
                            .bg(rgb(if current { 0x172433 } else { NAV }))
                            .text_size(px(10.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(if current { TEXT } else { TEXT_SECONDARY }))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(HOVER)))
                            .focus(|style| style.border_color(rgb(ACCENT_HOVER)))
                            .child(title)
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
        height: Option<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let note_id = item.note_id.to_owned();
        let is_event = item.kind == ItemKind::Event;
        let selected = is_event && self.calendar.selected_event.as_deref() == Some(item.note_id);
        let marker = if is_event { ACCENT } else { SCHEDULED_TASK };
        let short = height.is_some_and(|height| height < px(38.));
        let label = SharedString::from(item.label(day));
        let entry = div()
            .id(SharedString::from(format!(
                "calendar-entry-{day}-{note_id}"
            )))
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .tab_index(0)
            .w_full()
            .when_some(height, |entry, height| entry.h(height.max(px(14.))))
            .when(short, |entry| entry.flex().flex_col().justify_center())
            .block_mouse_except_scroll()
            .cursor_pointer()
            .overflow_hidden()
            .rounded_sm()
            .px(px(6.0))
            .border_l_2()
            .border_color(rgb(marker))
            .bg(rgb(if selected { PANEL } else { ACTIVE }))
            .hover(|style| style.bg(rgb(HOVER)))
            .focus(|style| style.bg(rgb(HOVER)))
            .on_click(cx.listener({
                let note_id = note_id.clone();
                move |this, _, window, cx| {
                    if is_event {
                        this.edit_calendar_event(note_id.clone(), window, cx);
                    } else {
                        this.show_task_in_tasks(&note_id, window, cx);
                    }
                }
            }))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .line_height(px(14.))
                    .child(if short {
                        format!("{} · {}", minutes_label(item.start), item.title)
                    } else if item.kind == ItemKind::Deadline {
                        format!("Deadline · {}", item.title)
                    } else {
                        item.title.to_owned()
                    }),
            )
            .when(height.is_some() && !short, |entry| {
                entry.child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .truncate()
                        .child(item.time()),
                )
            });
        if !is_event {
            return entry.into_any_element();
        }
        let app = cx.weak_entity();
        entry
            .key_context("CastleCalendarEntry")
            .context_menu(move |menu, _, cx| {
                let Some(app) = app.upgrade() else {
                    return menu;
                };
                let Some(event) = app.read(cx).library_state.snapshot().and_then(|library| {
                    library
                        .calendar_events
                        .iter()
                        .find(|event| event.note_id == note_id)
                }) else {
                    return menu;
                };
                let note = event.note_id.clone();
                let mut details = format!("{}\n{} · {}", event.title, event.date, event.start_time);
                if let Some(end) = &event.end_time {
                    details.push('–');
                    details.push_str(end);
                }
                if !event.description.is_empty() {
                    details.push('\n');
                    details.push_str(&event.description);
                }
                menu.item(popup_item(&app, cx, "Open", move |view, window, cx| {
                    view.follow_reader_route(Route::Note(note.clone()), None, window, cx);
                }))
                .separator()
                .item(popup_copy(
                    &app,
                    cx,
                    "Copy Castle link",
                    castle_link(&event.route),
                    "Castle link copied",
                ))
                .item(popup_copy(
                    &app,
                    cx,
                    "Copy event details",
                    details,
                    "Event details copied",
                ))
                .item(popup_copy(
                    &app,
                    cx,
                    "Copy record ID",
                    event.id.clone(),
                    "Event ID copied",
                ))
            })
            .into_any_element()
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

fn calendar_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    highlighted: bool,
) -> Button {
    compact_button(id, label, highlighted).h(px(34.)).px_3()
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
                in_month(&task.target_date)
                    || super::tasks::deadline_date(task).is_some_and(|date| {
                        date.year() == anchor.year() && date.month() == anchor.month()
                    })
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
                ItemKind::Task
                | ItemKind::TaskStart
                | ItemKind::AllDayTask
                | ItemKind::Deadline => {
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
