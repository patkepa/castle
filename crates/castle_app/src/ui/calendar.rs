mod form;
pub(super) mod ink;
mod model;
pub(in crate::ui) use model::month_days;
mod month;
mod phone;
mod popover;
mod resize;
mod selection;
mod sidebar;
mod transition;
mod year;

use std::time::Duration;

use castle_runtime::{AppSnapshot, CalendarEvent, CalendarEventKind};
use chrono::{Datelike, Local, NaiveDate, Timelike};
use gpui::{
    AnyElement, Context, Div, FontWeight, MouseButton, Pixels, ScrollHandle, SharedString,
    Stateful, div, point, prelude::*, px, relative, rgb,
};
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
    menu::ContextMenuExt,
    tooltip::Tooltip,
};

use super::{
    CastleApp,
    controls::{compact_button, icon_button},
    form_factor::Policy,
    icons::icon,
    library_context::{castle_link, popup_copy, popup_item},
};
use crate::{route::Route, theme::*};
use ink::Strip;
use model::{DAY_END, Item, ItemKind, View, minutes_label, place, schedule, week_days};
use selection::{Selection, Spot};

const HOUR_HEIGHT: f32 = 56.0;
const TIME_LABEL_WIDTH: f32 = 56.0;
const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
/// Days that belong to the months on either side.
const OUTSIDE_MONTH: u32 = 0x5c5c5c;

/// Keep the exact day for switching views, but give each visible period
/// one tab even if it was reached from different days.
#[derive(Clone, Copy, Debug, Eq)]
pub(super) struct CalendarPeriod {
    anchor: NaiveDate,
    view: View,
}

impl PartialEq for CalendarPeriod {
    fn eq(&self, other: &Self) -> bool {
        self.view == other.view
            && match self.view {
                View::Day => self.anchor == other.anchor,
                View::Week => self.anchor.iso_week() == other.anchor.iso_week(),
                View::Month => self.anchor.with_day(1) == other.anchor.with_day(1),
                View::Year => self.anchor.year() == other.anchor.year(),
            }
    }
}

impl CalendarPeriod {
    pub(super) fn address(self) -> String {
        format!(
            "/calendar?date={}&view={}",
            self.anchor,
            self.view.label().to_ascii_lowercase()
        )
    }

    pub(super) fn from_address(address: &str) -> Option<Self> {
        let (date, view) = address
            .strip_prefix("/calendar?date=")?
            .split_once("&view=")?;
        Some(Self {
            anchor: date.parse().ok()?,
            view: View::ALL
                .into_iter()
                .find(|item| item.label().eq_ignore_ascii_case(view))?,
        })
    }

    pub(super) fn label(self) -> String {
        match self.view {
            View::Day => self.anchor.format("%a %-d %b %Y").to_string(),
            _ => self.view.period_label(self.anchor),
        }
    }
}

pub(super) struct CalendarState {
    /// Where the Calendar app returns after visiting a tab.
    tab_return: Option<CalendarPeriod>,
    anchor: NaiveDate,
    view: View,
    time_scroll: ScrollHandle,
    /// The height the weeks of a month share, measured as they are drawn.
    month_height: f32,
    selected_event: Option<String>,
    popover: popover::EventAnchor,
    open_linked_event: bool,
    clock: Option<gpui::Task<()>>,
    form: Option<form::EventForm>,
    trashed: Option<form::TrashedEvent>,
    loading: bool,
    pub(super) saving: bool,
    error: Option<String>,
    /// What a press or drag on the calendar covers until it is released.
    selection: Option<Selection>,
    /// An event with touch handles on the grid. Unlike `selected_event`, this
    /// doesn't open an inspector or push a screen on the phone.
    touch_event: Option<String>,
    event_drag: Option<Box<resize::EventDrag>>,
    hovered_slot: Option<Spot>,
    browsed: Option<sidebar::BrowsedMonth>,
}

impl CalendarState {
    pub(super) fn period(&self) -> CalendarPeriod {
        CalendarPeriod {
            anchor: self.anchor,
            view: self.view,
        }
    }

    pub(super) fn viewing_tab(&self) -> bool {
        self.tab_return.is_some()
    }

    pub(super) fn mark_tab(&mut self) {
        self.tab_return.get_or_insert(self.period());
    }

    pub(super) fn show_period(
        &mut self,
        period: CalendarPeriod,
        in_tab: bool,
        cx: &mut Context<CastleApp>,
    ) {
        if in_tab {
            self.mark_tab();
        } else {
            self.tab_return = None;
        }
        self.anchor = period.anchor;
        self.view = period.view;
        self.browsed = None;
        self.resume(cx);
    }

    pub(super) fn return_to_calendar(&mut self, cx: &mut Context<CastleApp>) {
        if let Some(period) = self.tab_return.take() {
            self.anchor = period.anchor;
            self.view = period.view;
            self.browsed = None;
            self.resume(cx);
        }
    }

    fn browse(&mut self, anchor: NaiveDate, view: View) {
        self.clear_selection();
        if self.period() != (CalendarPeriod { anchor, view }) {
            self.tab_return = None;
        }
        self.anchor = anchor;
        self.view = view;
    }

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
            tab_return: None,
            anchor,
            view,
            time_scroll,
            month_height: 600.,
            selected_event: None,
            popover: popover::EventAnchor::new(anchor),
            open_linked_event: false,
            clock: None,
            form: None,
            trashed: None,
            loading: false,
            saving: false,
            error: None,
            selection: None,
            touch_event: None,
            event_drag: None,
            hovered_slot: None,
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
        self.clear_selection();
        self.hovered_slot = None;
        self.open_linked_event = false;
        self.selected_event = None;
        self.error = None;
        self.start_clock(cx);
    }

    pub(super) fn stop_clock(&mut self) {
        self.clear_selection();
        self.clock = None;
    }

    fn clear_selection(&mut self) {
        self.selection = None;
        self.touch_event = None;
        if !self.saving {
            self.event_drag = None;
        }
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
                    this.edit_calendar_event(note_id, this.calendar.anchor, window, cx);
                }
            });
        }
    }

    pub(super) fn render_calendar(
        &self,
        library: &AppSnapshot,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let body = self.calendar_transition(library, window, cx);
        let (width, panel) = if let Some(form) = &self.calendar.form {
            (332., Some(self.render_calendar_form(library, form, cx)))
        } else {
            (
                272.,
                self.selected_calendar_event(library)
                    .map(|event| self.render_event_details(event, cx)),
            )
        };
        let floating = self.calendar.uses_popover();
        let calendar = self
            .draws_on_calendar(div(), cx)
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .bg(rgb(CANVAS))
            .child(self.render_calendar_toolbar(window, cx));
        let row = div().flex().flex_1().min_h_0().child(body);
        let feedback = self.render_calendar_feedback(cx);
        if floating {
            calendar
                .child(row)
                .child(feedback)
                .when_some(panel, |calendar, panel| {
                    calendar.child(self.event_popover(panel, cx))
                })
        } else {
            calendar
                .child(row.child(super::motion::inspector(
                    "calendar-panel",
                    width,
                    NAV,
                    panel,
                )))
                .child(feedback)
        }
    }

    fn calendar_body(
        &self,
        library: &AppSnapshot,
        view: View,
        anchor: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let now = Local::now();
        let today = now.date_naive();
        let dates = match view {
            View::Day => vec![anchor],
            View::Week => week_days(anchor),
            View::Month => month_days(anchor, false),
            View::Year => Vec::new(),
        };
        let draft = self.calendar_draft(cx);
        let events = library
            .calendar_events
            .iter()
            .map(|event| match &self.calendar.event_drag {
                Some(drag) if drag.original.note_id == event.note_id => &drag.preview,
                _ => event,
            });
        let days = schedule(events, &library.tasks, draft.as_ref(), dates);
        match view {
            View::Day | View::Week => {
                // The fading grid must not change the live scroll bounds.
                let scroll = if view == self.calendar.view {
                    self.calendar.time_scroll.clone()
                } else {
                    let old = ScrollHandle::new();
                    old.set_offset(self.calendar.time_scroll.offset());
                    old
                };
                self.render_time_grid(days, today, now.hour() * 60 + now.minute(), &scroll, cx)
            }
            View::Month => self.render_month(days, anchor.month(), today, cx),
            View::Year => self.render_calendar_year(library, anchor.year(), today, cx),
        }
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
                panel.child(self.render_description(&event.description, &event.note_id, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        calendar_button("calendar-edit-event", "Edit event", false).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.edit_calendar_event(
                                    form_id.clone(),
                                    this.calendar.popover.day,
                                    window,
                                    cx,
                                );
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
        if self.cancel_calendar_selection(cx) || self.calendar.busy() {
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

    fn render_calendar_toolbar(
        &self,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        const ONE_ROW_MIN_WIDTH: f32 = 760.;
        let view = self.calendar.view;
        // Room for the longest title, so the arrows stay under the pointer.
        let title_width = match view {
            View::Day | View::Week => 250.,
            View::Month => 156.,
            View::Year => 56.,
        };
        let (previous, next) = match view {
            View::Day => ("Previous day", "Next day"),
            View::Week => ("Previous week", "Next week"),
            View::Month => ("Previous month", "Next month"),
            View::Year => ("Previous year", "Next year"),
        };
        let toolbar = div()
            .id("calendar-toolbar")
            .debug_selector(|| "calendar-toolbar".into());
        self.document_drag_source(toolbar, cx)
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(LINE))
            .bg(rgb(NAV))
            .child(
                div()
                    .when(self.page_width(window) >= ONE_ROW_MIN_WIDTH, |title| {
                        title.min_w(px(title_width))
                    })
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(view.period_label(self.calendar.anchor)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        icon_button("calendar-previous", "chevron-left", previous, false)
                            .on_click(cx.listener(|this, _, _, cx| this.step_calendar(false, cx)))
                            .when(self.on_tablet(), |button| button.min_w(px(44.)).h(px(44.)))
                            .map(|button| self.lift("calendar-previous-target", button)),
                    )
                    .child(
                        Button::new("calendar-today")
                            .ghost()
                            .small()
                            .label("Today")
                            .on_click(cx.listener(|this, _, _, cx| this.show_calendar_today(cx)))
                            .when(self.on_tablet(), |button| button.min_w(px(44.)).h(px(44.)))
                            .map(|button| self.lift("calendar-today-target", button)),
                    )
                    .child(
                        icon_button("calendar-next", "chevron-right", next, false)
                            .on_click(cx.listener(|this, _, _, cx| this.step_calendar(true, cx)))
                            .when(self.on_tablet(), |button| button.min_w(px(44.)).h(px(44.)))
                            .map(|button| self.lift("calendar-next-target", button)),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(super::controls::view_switcher(
                        self,
                        "calendar-view-selection",
                        View::ALL
                            .iter()
                            .position(|candidate| *candidate == view)
                            .unwrap_or_default(),
                        View::ALL.map(|candidate| {
                            super::controls::toolbar_button(candidate.label())
                                .label(candidate.label())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.calendar.browse(this.calendar.anchor, candidate);
                                    cx.notify();
                                }))
                        }),
                    ))
                    .child(div().ml_1().child(self.calendar_create_button(cx))),
            )
            .when(view != View::Year, |bar| {
                bar.child(
                    icon_button("calendar-actions", "more", "Calendar actions", false).on_click(
                        cx.listener(|this, _, window, cx| this.show_page_actions(window, cx)),
                    ),
                )
            })
    }

    fn step_calendar(&mut self, forward: bool, cx: &mut Context<Self>) {
        let next = self.calendar.view.shift(self.calendar.anchor, forward);
        self.calendar.browse(next, self.calendar.view);
        cx.notify();
    }

    fn show_calendar_today(&mut self, cx: &mut Context<Self>) {
        self.calendar
            .browse(Local::now().date_naive(), self.calendar.view);
        cx.notify();
    }

    fn open_calendar_day(&mut self, date: NaiveDate, cx: &mut Context<Self>) {
        self.calendar.browse(date, View::Day);
        cx.notify();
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
        self.new_calendar_event(Selection::at(Spot::Slot(date, minute)), window, cx);
    }

    fn render_time_grid(
        &self,
        days: Vec<CalendarDay<'_>>,
        today: NaiveDate,
        now_minute: u32,
        scroll: &ScrollHandle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Seven columns need less drawn around them than one.
        let week = days.len() == 7;
        let view = if week { View::Week } else { View::Day };
        let ink = |strip, date| self.calendar_ink.region(view, strip, date);
        let selected_slot = self.calendar.selection.map(Selection::pointer);
        let preview = selected_slot.or(self.calendar.hovered_slot);
        let (line, margin) = if week {
            (LINE_SOFT, CANVAS)
        } else {
            (LINE, NAV)
        };
        let column = |column: Div| {
            column
                .flex_1()
                .min_w_0()
                .when(!week, |column| column.border_l_1().border_color(rgb(line)))
        };
        let labels = div()
            .w(px(TIME_LABEL_WIDTH))
            .flex_none()
            .bg(rgb(margin))
            .children((0..24).map(|hour| {
                div()
                    .h(px(HOUR_HEIGHT))
                    .px_2()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgb(line))
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(minutes_label(hour * 60))
            }));
        let headings = div()
            .flex()
            .flex_none()
            .h(px(42.0))
            .bg(rgb(margin))
            .border_b_1()
            .border_color(rgb(line))
            .child(div().w(px(TIME_LABEL_WIDTH)).flex_none())
            .children(days.iter().map(|day| {
                let active = matches!(preview, Some(Spot::Slot(date, _)) if date == day.date);
                let heading = column(div())
                    .relative()
                    .child(ink(Strip::Heading, day.date))
                    .flex()
                    .items_center()
                    .px_2()
                    .text_sm()
                    .when(active, |heading| heading.bg(rgb(ACTIVE)));
                if week {
                    return heading
                        .gap(px(6.))
                        .child(
                            div()
                                .text_color(rgb(if active { ACCENT_HOVER } else { MUTED }))
                                .child(day.date.format("%a").to_string()),
                        )
                        .child(day_number(day.date, day.date == today, TEXT).size(px(26.)));
                }
                heading
                    .text_color(rgb(if day.date == today {
                        ACCENT_HOVER
                    } else {
                        TEXT
                    }))
                    .child(day.date.format("%a %-d").to_string())
            }));
        let all_day = days
            .iter()
            .any(|day| {
                day.items.iter().any(Item::all_day)
                    // The row stays for its ink when its last entry has gone.
                    || self.calendar_ink.holds(view, Strip::AllDay, day.date)
            })
            .then(|| {
                div()
                    .id("calendar-all-day")
                    .debug_selector(|| "calendar-all-day".into())
                    .flex()
                    .flex_none()
                    .max_h(px(112.))
                    .overflow_y_scroll()
                    .border_b_1()
                    .border_color(rgb(line))
                    .bg(rgb(margin))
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
                        column(div())
                            .relative()
                            .flex()
                            .flex_col()
                            .p_1()
                            .gap_1()
                            .child(ink(Strip::AllDay, day.date))
                            .children(
                                day.items
                                    .iter()
                                    .filter(|item| item.all_day())
                                    .map(|item| self.calendar_note(*item, day.date, None, cx)),
                            )
                    }))
            });
        let dragging = self.calendar.selection.is_some() || self.calendar.event_drag.is_some();
        let tracks = self
            .ends_selection(div(), cx)
            .flex()
            .child(labels)
            .children(days.into_iter().map(|day| {
                let is_today = day.date == today;
                let date = day.date;
                let weekday = date.format("%a").to_string();
                let mut timeline = self
                    .event_track(date, cx)
                    .id(SharedString::from(format!("calendar-track-{date}")))
                    .relative()
                    .h(px(HOUR_HEIGHT * 24.0))
                    .children(Spot::slots(date).map(|(time, spot)| {
                        let highlighted = preview == Some(spot);
                        let slot = div()
                            .id(("calendar-slot", time as usize))
                            .debug_selector(move || format!("calendar-slot-{date}-{time}"))
                            .h(px(HOUR_HEIGHT / 4.0))
                            .when(time % 60 == 0, |row| {
                                row.tab_index(0).border_t_1().border_color(rgb(line))
                            })
                            .when(!dragging, |row| {
                                row.on_hover(cx.listener(move |this, over: &bool, _, cx| {
                                    if *over {
                                        this.calendar.hovered_slot = Some(spot);
                                    } else if this.calendar.hovered_slot == Some(spot) {
                                        this.calendar.hovered_slot = None;
                                    } else {
                                        return;
                                    }
                                    cx.notify();
                                }))
                            })
                            .when(highlighted || time % 60 == 0, |row| {
                                let label = format!("{weekday} {:02}:{:02}", time / 60, time % 60);
                                row.px_1()
                                    .text_size(px(11.))
                                    .line_height(px(HOUR_HEIGHT / 4.))
                                    .text_color(gpui::transparent_black())
                                    .when(!highlighted, |row| {
                                        row.focus(|row| {
                                            row.bg(rgb(ACTIVE)).text_color(rgb(ACCENT_HOVER))
                                        })
                                    })
                                    .when(highlighted, |row| row.bg(rgb(ACTIVE)))
                                    .when(selected_slot == Some(spot), |row| {
                                        row.text_color(rgb(ACCENT_HOVER))
                                    })
                                    .aria_label(label.clone())
                                    .child(label)
                            });
                        self.selects_spot(slot, spot, cx)
                    }));
                let mut placements = place(
                    day.items
                        .into_iter()
                        .filter(|item| !item.all_day())
                        .collect(),
                );
                // Draw the handles above adjacent entries without changing lanes.
                if self.calendar.touch_event.is_some() {
                    placements.sort_by_key(|placed| self.touch_selected(&placed.item));
                }
                for placed in placements {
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
                column(div()).child(timeline.child(ink(Strip::Hours, date)))
            }));
        div()
            .id("calendar-time-grid")
            .debug_selector(|| "calendar-time-grid".into())
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_x_scroll()
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .h_full()
                    // Keep weekday labels readable in narrow windows.
                    .min_w(px(if week {
                        TIME_LABEL_WIDTH + 7. * 80.
                    } else {
                        300.
                    }))
                    .child(headings)
                    .children(all_day)
                    .child(
                        div()
                            .id("calendar-hours")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(scroll)
                            .pb(self.scroll_clearance())
                            .child(tracks),
                    )
                    .child(self.calendar_ink.overlay(view)),
            )
            .into_any_element()
    }

    fn shows_event(&self, item: &Item<'_>) -> bool {
        item.kind == ItemKind::Event
            && self.calendar.selected_event.as_deref() == Some(item.note_id)
    }

    fn touch_selected(&self, item: &Item<'_>) -> bool {
        item.kind == ItemKind::Event && self.calendar.touch_event.as_deref() == Some(item.note_id)
    }

    /// Keeps presses on what lies over a day from starting an event beneath
    /// it. A drag already under way passes through.
    fn covers_spots<E: InteractiveElement>(&self, element: E) -> E {
        if self.calendar.selection.is_some() || self.calendar.event_drag.is_some() {
            element
        } else {
            element.block_mouse_except_scroll()
        }
    }

    /// An entry that opens its event or task, or a draft, which does nothing.
    /// Each view adds its own look.
    fn calendar_entry(
        &self,
        item: Item<'_>,
        day: NaiveDate,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let note_id = item.note_id.to_owned();
        let is_event = item.kind == ItemKind::Event;
        let label = SharedString::from(item.label(day));
        let id = SharedString::from(format!("calendar-entry-{day}-{note_id}"));
        let entry = self
            .covers_spots(div())
            .id(id.clone())
            .debug_selector(move || id.to_string())
            .w_full()
            .overflow_hidden()
            .rounded_sm()
            .when(
                self.calendar.uses_popover()
                    && day == self.calendar.popover.day
                    && (item.kind == ItemKind::Draft || self.shows_event(&item)),
                |entry| entry.relative().child(self.calendar.popover.measure()),
            );
        if item.kind == ItemKind::Draft
            || self
                .calendar
                .event_drag
                .as_ref()
                .is_some_and(|drag| !drag.pending_click())
        {
            return entry;
        }
        entry
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .tab_index(0)
            .cursor_pointer()
            .when(!self.touch_selected(&item), |entry| {
                entry
                    .hover(|style| style.bg(rgb(HOVER)))
                    .focus(|style| style.bg(rgb(HOVER)))
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if is_event {
                    if let Some(drag) = &this.calendar.event_drag {
                        if !drag.pending_click() {
                            return;
                        }
                        this.calendar.event_drag = None;
                    }
                    this.edit_calendar_event(note_id.clone(), day, window, cx);
                } else {
                    this.show_task_in_tasks(&note_id, window, cx);
                }
            }))
    }

    fn calendar_note(
        &self,
        item: Item<'_>,
        day: NaiveDate,
        height: Option<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dragging = self
            .calendar
            .event_drag
            .as_ref()
            .is_some_and(|drag| drag.original.note_id == item.note_id);
        let short = height.is_some_and(|height| height < px(38.));
        let selected = self.touch_selected(&item);
        let entry = self
            .calendar_entry(item, day, cx)
            .when_some(height, |entry, height| entry.h(height.max(px(14.))))
            .when(short, |entry| entry.flex().flex_col().justify_center())
            .px(px(6.0))
            .border_l_2()
            .border_color(rgb(item.marker()))
            .bg(rgb(if self.shows_event(&item) {
                PANEL
            } else {
                ACTIVE
            }))
            .when(selected && !short, |entry| entry.pt(px(4.)))
            .when(selected && height.is_some_and(|h| h < px(24.)), |entry| {
                entry.px(px(20.))
            })
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .line_height(px(14.))
                    .child(if short && selected && self.calendar.view == View::Week {
                        item.time()
                    } else if short && (item.kind == ItemKind::Draft || dragging || selected) {
                        format!("{} · {}", item.time(), item.title)
                    } else if short {
                        format!("{} · {}", minutes_label(item.start), item.title)
                    } else {
                        item.heading()
                    }),
            )
            .when(height.is_some() && !short, |entry| {
                entry.child(
                    div()
                        .text_xs()
                        .text_color(rgb(if selected { TEXT_SECONDARY } else { MUTED }))
                        .truncate()
                        .child(item.time()),
                )
            });
        let entry = if let Some(height) = height
            && item.kind == ItemKind::Event
        {
            self.event_drag_targets(entry, item, day, height, cx)
        } else {
            entry
        };
        self.calendar_entry_menu(entry, item, day, cx)
    }

    /// Add the event menu and touch controls to both timed and Month entries.
    fn calendar_entry_menu(
        &self,
        entry: Stateful<Div>,
        item: Item<'_>,
        day: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if item.kind != ItemKind::Event {
            return entry.into_any_element();
        }
        let entry = entry.when(self.touch_selected(&item), |entry| {
            entry
                .aria_selected(true)
                .bg(rgb(ACTIVE).blend(rgb(ACCENT).opacity(0.28)))
        });
        let note_id = item.note_id.to_owned();
        let app = cx.weak_entity();
        let entry = entry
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
            .into_any_element();
        if self.policy().hold_to_move_events && !self.calendar_ink.on() {
            self.touch_calendar_entry(entry, item, day, cx)
        } else {
            entry
        }
    }
}

fn calendar_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    highlighted: bool,
) -> Button {
    compact_button(id, label, highlighted).h(px(34.)).px_3()
}

/// A day's number, in a filled circle when it is today. The caller sizes it.
fn day_number(date: NaiveDate, today: bool, color: u32) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_full()
        .text_color(rgb(if today { CANVAS } else { color }))
        .when(today, |number| {
            number.bg(rgb(ACCENT)).font_weight(FontWeight::SEMIBOLD)
        })
        .child(date.day().to_string())
}

/// A day in a small month: its number above a dot when it has entries.
fn small_day(date: NaiveDate, today: bool, busy: bool, color: u32) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(2.))
        .child(day_number(date, today, color).size(px(20.)))
        .child(
            div()
                .size(px(3.))
                .rounded_full()
                .when(busy, |dot| dot.bg(rgb(ACCENT))),
        )
}

fn weekday_initials() -> [Div; 7] {
    WEEKDAYS.map(|day| {
        div()
            .pb_1()
            .text_center()
            .text_color(rgb(MUTED))
            .child(day[..1].to_owned())
    })
}
