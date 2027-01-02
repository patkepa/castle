mod color;
mod details;
mod entry;
mod external;
pub(super) use external::Connections;
mod form;
pub(super) use form::AfterEdit;
mod grid;
pub(super) mod ink;
mod model;
pub(in crate::ui) use model::month_days;
mod month;
mod phone;
mod pinch;
mod popover;
mod resize;
mod selection;
mod sidebar;
mod transition;
mod year;

use std::time::Duration;

use castle_runtime::{AppSnapshot, CalendarEvent, CalendarEventColor, CalendarEventKind};
use chrono::{Datelike, Local, NaiveDate, Timelike};
use gpui::{
    AnyElement, Context, Div, FontWeight, MouseButton, Pixels, ScrollHandle, SharedString,
    Stateful, div, point, prelude::*, px, relative, rgb,
};
use gpui_kit::component::{button::Button, menu::ContextMenuExt, tooltip::Tooltip};

use super::{
    CastleApp,
    brick::GAP,
    controls::{choice_button, compact_button, glyph_button, words},
    form_factor::Policy,
    library_context::{castle_link, popup_copy, popup_item},
};
use crate::{route::Route, theme::*};
use grid::Sheet;
use ink::Strip;
use model::{DAY_END, Item, ItemKind, View, minutes_label, place, schedule, week_days};
use selection::{Selection, Spot};

const DEFAULT_HOUR_HEIGHT: f32 = 56.;
const TIME_LABEL_WIDTH: f32 = 50.0;
const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
/// Days that belong to the months on either side.
const OUTSIDE_MONTH: u32 = 0x505050;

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
    hour_height: f32,
    /// Time under the fingers at the start of a pinch, in fractional hours.
    pinched_hour: Option<f32>,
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

/// The next event of a day, or the one that is on.
#[derive(Clone, Debug)]
pub(super) struct Coming {
    pub note_id: String,
    pub title: String,
    /// In minutes since midnight.
    pub start: u32,
    pub end: u32,
    pub all_day: bool,
}

impl CastleApp {
    pub(super) fn next_event(
        &self,
        library: &AppSnapshot,
        now: chrono::NaiveDateTime,
    ) -> Option<Coming> {
        let minute = now.hour() * 60 + now.minute();
        let days = model::upcoming(&library.calendar_events, &[], &[], now);
        let (_, items) = days.into_iter().find(|(day, _)| *day == now.date())?;
        let next = items.iter().find(|item| item.start >= minute);
        let item = next.or_else(|| items.first())?;
        Some(Coming {
            note_id: item.note_id.to_owned(),
            title: item.title.to_owned(),
            start: item.start,
            end: item.end,
            all_day: item.all_day() || (item.start == 0 && item.end >= model::DAY_END),
        })
    }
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
        // The first hour is whole, with its label.
        let top = (first_hour as f32 * DEFAULT_HOUR_HEIGHT - 12.).max(0.);
        time_scroll.set_offset(point(px(0.), px(-top)));
        Self {
            tab_return: None,
            anchor,
            view,
            time_scroll,
            hour_height: DEFAULT_HOUR_HEIGHT,
            pinched_hour: None,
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
                if this
                    .update(&mut *cx, |app, cx| {
                        app.connections.invalidate();
                        cx.notify();
                    })
                    .is_err()
                {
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
        self.pinched_hour = None;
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
            (
                form::FORM_WIDTH,
                Some(self.render_calendar_form(library, form, cx)),
            )
        } else {
            (
                details::DETAILS_WIDTH,
                self.selected_event_details(library, cx),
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
            .gap(px(GAP))
            .child(self.render_calendar_toolbar(cx))
            .children(self.calendar_notice(cx));
        let row = div().flex().flex_1().min_h_0().child(body);
        let feedback = self.render_calendar_feedback(cx);
        if floating {
            calendar
                .child(row)
                .children(feedback)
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
                .children(feedback)
        }
    }

    fn calendar_body(
        &self,
        library: &AppSnapshot,
        view: View,
        anchor: NaiveDate,
        live: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sheet = Sheet {
            now: Local::now().naive_local(),
            live,
        };
        let dates = match view {
            View::Day => vec![anchor],
            View::Week => week_days(anchor),
            View::Month => month_days(anchor, false),
            View::Year => Vec::new(),
        };
        let draft = self.calendar_draft(cx);
        let edited = self
            .calendar
            .form
            .as_ref()
            .and_then(|form| form.preview(cx));
        let preview = self
            .calendar
            .event_drag
            .as_ref()
            .map(|drag| &drag.preview)
            .or(edited.as_ref());
        let events = library.calendar_events.iter().map(|event| {
            preview
                .filter(|p| p.note_id == event.note_id)
                .unwrap_or(event)
        });
        let days = schedule(
            events,
            self.connections.events(),
            &library.tasks,
            draft.as_ref(),
            dates,
        );
        match view {
            View::Day | View::Week => {
                // The fading grid must not change the live scroll bounds.
                let scroll = if live {
                    self.calendar.time_scroll.clone()
                } else {
                    let old = ScrollHandle::new();
                    old.set_offset(self.calendar.time_scroll.offset());
                    old
                };
                self.render_time_grid(days, sheet, &scroll, cx)
            }
            View::Month => self.render_month(days, anchor.month(), sheet, cx),
            View::Year => self.render_calendar_year(library, anchor.year(), sheet, cx),
        }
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
        if self.finish_calendar_form(cx) {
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

    fn render_calendar_toolbar(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let view = self.calendar.view;
        let (previous, next) = match view {
            View::Day => ("Previous day", "Next day"),
            View::Week => ("Previous week", "Next week"),
            View::Month => ("Previous month", "Next month"),
            View::Year => ("Previous year", "Next year"),
        };
        let toolbar = div()
            .id("calendar-toolbar")
            .debug_selector(|| "calendar-toolbar".into());
        let step = |id, glyph, label, forward, cx: &mut Context<Self>| {
            let button = glyph_button(id, glyph, label, false, cx)
                .on_click(cx.listener(move |this, _, _, cx| this.step_calendar(forward, cx)));
            self.on_stone(self.lift((id, 0_usize), button))
        };
        self.document_drag_source(toolbar, cx)
            .flex_none()
            .flex()
            .flex_wrap()
            .gap(px(GAP))
            .child(step(
                "calendar-previous",
                "chevron-left",
                previous,
                false,
                cx,
            ))
            .child(step("calendar-next", "chevron-right", next, true, cx))
            .child(
                self.on_stone(
                    words(view.period_label(self.calendar.anchor))
                        .figures()
                        .truncate(),
                )
                .flex_1()
                .min_w(px(190.))
                .px(px(15.)),
            )
            .child(
                self.on_stone(
                    choice_button("calendar-today", "Today", false, cx)
                        .on_click(cx.listener(|this, _, _, cx| this.show_calendar_today(cx)))
                        .map(|button| self.lift("calendar-today-target", button)),
                ),
            )
            .child(super::controls::view_switcher(
                self,
                "calendar-view-selection",
                View::ALL
                    .iter()
                    .position(|candidate| *candidate == view)
                    .unwrap_or_default(),
                View::ALL.map(|candidate| {
                    choice_button(candidate.label(), candidate.label(), candidate == view, cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.calendar.browse(this.calendar.anchor, candidate);
                            cx.notify();
                        }))
                }),
            ))
            .when(external::SUPPORTED, |bar| {
                bar.child(self.on_stone(self.calendars_button(cx)))
            })
            .child(self.on_stone(self.calendar_create_button(cx)))
            .child(self.on_stone(
                glyph_button("calendar-actions", "more", "Calendar actions", false, cx).on_click(
                    cx.listener(|this, _, window, cx| this.show_page_actions(window, cx)),
                ),
            ))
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
        choice_button("calendar-create-event", "New event", true, cx)
            .debug_selector(|| "calendar-create-event".into())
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

    fn touch_selected(&self, item: &Item<'_>) -> bool {
        item.editable_event() && self.calendar.touch_event.as_deref() == Some(item.note_id)
    }

    fn calendar_button(
        &self,
        id: impl Into<gpui::ElementId>,
        label: impl Into<SharedString>,
        highlighted: bool,
    ) -> Button {
        compact_button(id, label, highlighted)
            .h(self.metrics().task_relation_row)
            .px(px(11.))
    }
}

/// Split a busy day's dash between its event colors.
fn small_day(date: NaiveDate, busy: Option<&[CalendarEventColor]>, color: u32) -> Div {
    div()
        .relative()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .figures()
        .text_color(rgb(color))
        .child(date.day().to_string())
        .when_some(busy, |day, colors| {
            let dash = |ink| {
                let width = (15. / colors.len().max(1) as f32).min(9.);
                div().w(px(width)).h(px(2.)).rounded(px(1.)).bg(rgb(ink))
            };
            day.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(2.))
                    .flex()
                    .justify_center()
                    .gap(px(1.))
                    .when(colors.is_empty(), |row| row.child(dash(color)))
                    .children(
                        colors
                            .iter()
                            .map(|&c| dash(color::ink(c, color == super::brick::INK))),
                    ),
            )
        })
}

fn weekday_initials() -> [Div; 7] {
    WEEKDAYS.map(|day| {
        div()
            .pb(px(4.))
            .text_center()
            .text_color(rgb(MUTED))
            .child(day[..1].to_owned())
    })
}
