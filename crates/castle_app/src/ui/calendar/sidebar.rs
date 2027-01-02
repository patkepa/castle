use chrono::Months;
use gpui::Role;

use super::{
    details::describe_event,
    grid::time_label,
    model::{busy_days, upcoming},
    *,
};
use crate::ui::{
    controls::{focus_ring, panel_button},
    sentence::{ASIDE, capitalized, day_name},
    sidebar::{sidebar_label, sidebar_message},
    tasks::stone::task_mark,
};

/// The days on the page, and today.
const SHOWN: u32 = 0x1d1d1d;
const TODAY: u32 = 0x454545;

/// The month browsed in the sidebar, until the calendar itself moves.
#[derive(Clone, Copy)]
pub(super) struct BrowsedMonth {
    from: NaiveDate,
    month: NaiveDate,
}

impl CalendarState {
    pub(super) fn mini_month(&self) -> NaiveDate {
        self.browsed
            .filter(|browsed| browsed.from == self.anchor)
            .map_or(self.anchor, |browsed| browsed.month)
    }

    fn browse_month(&mut self, forward: bool) {
        let shown = self.mini_month();
        let month = if forward {
            shown.checked_add_months(Months::new(1))
        } else {
            shown.checked_sub_months(Months::new(1))
        };
        self.browsed = month.map(|month| BrowsedMonth {
            from: self.anchor,
            month,
        });
    }
}

impl CastleApp {
    pub(in crate::ui) fn calendar_sidebar(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let now = Local::now().naive_local();
        let days = upcoming(
            &library.calendar_events,
            self.connections.events(),
            &library.tasks,
            now,
        );
        div()
            .child(self.render_mini_month(library, now.date(), cx))
            .children(self.calendar_visibility_list(cx))
            .children(self.render_next_event(library, &days, now.date(), cx))
            .child(self.render_upcoming(days, now.date(), cx))
    }

    fn render_mini_month(
        &self,
        library: &AppSnapshot,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> Div {
        let month = self.calendar.mini_month();
        let anchor = self.calendar.anchor;
        let dates = month_days(month, true);
        let busy = dates
            .first()
            .zip(dates.last())
            .map(|(first, last)| {
                busy_days(
                    &library.calendar_events,
                    self.connections.events(),
                    &library.tasks,
                    *first,
                    *last,
                )
            })
            .unwrap_or_default();
        let arrow = |id: &'static str, icon_name, label: &'static str, forward| {
            panel_button(id, icon_name, label, cx)
                .size(px(24.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.calendar.browse_month(forward);
                    cx.notify();
                }))
        };
        let shows_week = self.calendar.view == View::Week;
        let week = |dates: &[NaiveDate]| {
            let shown = shows_week && dates.contains(&anchor);
            div()
                .flex()
                .mb(px(2.))
                .rounded(px(5.))
                .when(shown, |week| week.bg(rgb(SHOWN)))
                .children(dates.iter().map(|date| {
                    let date = *date;
                    let selected = date == anchor;
                    let color = match () {
                        () if date == today => 0xffffff,
                        () if date.month() != month.month() => OUTSIDE_MONTH,
                        () if shown || selected => TEXT,
                        () => QUIET,
                    };
                    div()
                        .id(SharedString::from(format!("mini-day-{date}")))
                        .debug_selector(move || format!("mini-day-{date}"))
                        .role(Role::Button)
                        .aria_label(date.format("%A %-d %B %Y").to_string())
                        .tab_index(0)
                        .when(selected, |day| {
                            day.track_focus(&self.focus_regions.sidebar_selected)
                        })
                        .when(!selected && date == month, |day| {
                            day.track_focus(&self.focus_regions.sidebar_first)
                        })
                        .flex_1()
                        .h(px(26.))
                        .rounded(px(5.))
                        .cursor_pointer()
                        .when(selected && !shown, |day| day.bg(rgb(SHOWN)))
                        .when(date == today, |day| {
                            day.bg(rgb(TODAY)).font_weight(FontWeight::SEMIBOLD)
                        })
                        .hover(|day| day.bg(rgb(if date == today { TODAY } else { LINK_POINTED })))
                        .focus_visible(|day| day.shadow(focus_ring()))
                        .child(small_day(date, busy.get(&date).map(Vec::as_slice), color))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.calendar.browse(date, this.calendar.view);
                            this.calendar.browsed = None;
                            cx.notify();
                        }))
                }))
        };
        div()
            .pt(px(14.))
            .child(
                div()
                    .pl(px(10.))
                    .pr(px(4.))
                    .pb(px(8.))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .font_family(HEAD_FONT)
                            .text_size(px(15.))
                            .line_height(px(20.))
                            .child(month.format("%B %Y").to_string()),
                    )
                    .child(arrow(
                        "mini-month-previous",
                        "chevron-left",
                        "Previous month",
                        false,
                    ))
                    .child(arrow(
                        "mini-month-next",
                        "chevron-right",
                        "Next month",
                        true,
                    )),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .child(
                        div()
                            .flex()
                            .text_size(px(12.))
                            .children(weekday_initials().map(|day| day.flex_1())),
                    )
                    .children(dates.chunks(7).map(week)),
            )
    }

    /// The next event, told like the selected one is.
    fn render_next_event(
        &self,
        library: &AppSnapshot,
        days: &[(NaiveDate, Vec<Item<'_>>)],
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let (date, item) = next_event(days)?;
        let about = if let Some(external) = item.external {
            external.about(today)
        } else {
            let event = library
                .calendar_events
                .iter()
                .find(|event| event.note_id == item.note_id)?;
            describe_event(event, date, today)
        };
        let note_id = item.note_id.to_owned();
        Some(
            div()
                .px(px(10.))
                .pt(px(22.))
                .child(
                    div()
                        .id("next-event")
                        .debug_selector(|| "next-event".into())
                        .role(Role::Button)
                        .aria_label(item.label(date))
                        .tab_index(0)
                        .mx(px(-6.))
                        .px(px(6.))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|title| title.bg(rgb(HOVER)))
                        .focus_visible(|title| title.shadow(focus_ring()))
                        .font_family(HEAD_FONT)
                        .text_size(px(18.))
                        .line_height(px(24.))
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .children(item.color.map(|c| color::mark(c).mt(px(7.))))
                        .child(div().min_w_0().flex_1().child(item.title.to_owned()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_upcoming(note_id.clone(), true, date, window, cx);
                        })),
                )
                .child(
                    self.sentence("next-event-about", &about, ASIDE, cx)
                        .mt(px(8.)),
                ),
        )
    }

    fn open_upcoming(
        &mut self,
        note_id: String,
        is_event: bool,
        date: NaiveDate,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.calendar.busy() {
            return;
        }
        self.calendar.browse(date, self.calendar.view);
        if is_event {
            self.edit_calendar_event(note_id, date, window, cx);
        } else {
            self.show_task_in_tasks(&note_id, window, cx);
        }
    }

    /// What comes in the next days, without the event told above.
    fn render_upcoming(
        &self,
        days: Vec<(NaiveDate, Vec<Item<'_>>)>,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> Div {
        if days.is_empty() {
            return div()
                .child(sidebar_label("Upcoming"))
                .child(sidebar_message("Nothing in the next 7 days"));
        }
        let told = next_event(&days).map(|(date, item)| (date, item.note_id.to_owned()));
        let days = days.into_iter().filter_map(|(date, items)| {
            let mut rows = items
                .into_iter()
                .filter(|item| {
                    told.as_ref()
                        .is_none_or(|(day, id)| *day != date || id != item.note_id)
                })
                .map(|item| self.upcoming_row(date, item, cx))
                .peekable();
            rows.peek()?;
            Some(
                div()
                    .child(sidebar_label(capitalized(&day_name(date, today))))
                    .children(rows),
            )
        });
        div().pt(px(6.)).children(days.collect::<Vec<_>>())
    }

    fn upcoming_row(
        &self,
        date: NaiveDate,
        item: Item<'_>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let note_id = item.note_id.to_owned();
        let is_event = item.kind == ItemKind::Event;
        let time = match item.kind {
            ItemKind::AllDayTask => String::new(),
            ItemKind::Event if item.all_day() => "All day".into(),
            ItemKind::Deadline => "Deadline".into(),
            _ => time_label(item.start),
        };
        let id = SharedString::from(format!("upcoming-{date}-{note_id}"));
        let mark = item
            .task
            .map(|task| task_mark(task, false).into_any_element())
            .or_else(|| item.color.map(|c| color::mark(c).into_any_element()));
        self.sidebar_row(id, mark, item.title.to_owned(), false)
            .aria_label(item.label(date))
            .child(
                div()
                    .flex_none()
                    .figures()
                    .text_color(rgb(MUTED))
                    .child(time),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_upcoming(note_id.clone(), is_event, date, window, cx);
            }))
    }
}

/// The first event among what comes, and its day.
fn next_event<'a, 'b>(days: &'b [(NaiveDate, Vec<Item<'a>>)]) -> Option<(NaiveDate, &'b Item<'a>)> {
    days.iter().find_map(|(date, items)| {
        let event = items.iter().find(|item| item.kind == ItemKind::Event)?;
        Some((*date, event))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mini_month_browses_alone_and_follows_the_calendar() {
        let date = |value| NaiveDate::parse_from_str(value, "%Y-%m-%d").unwrap();
        let mut state = CalendarState::new(Some(date("2026-12-22")), View::Week);
        state.browse_month(true);
        state.browse_month(true);
        assert_eq!(state.mini_month(), date("2027-02-22"));
        assert_eq!(state.anchor, date("2026-12-22"));
        state.anchor = date("2026-10-05");
        assert_eq!(state.mini_month(), date("2026-10-05"));
    }
}
