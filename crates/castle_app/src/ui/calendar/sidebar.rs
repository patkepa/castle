use chrono::Months;
use gpui::Role;
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
};

use super::{
    model::{has_items, upcoming},
    *,
};
use crate::ui::sidebar::{sidebar_label, sidebar_message};

/// The month browsed in the sidebar, until the calendar itself moves.
#[derive(Clone, Copy)]
pub(super) struct BrowsedMonth {
    from: NaiveDate,
    month: NaiveDate,
}

impl CalendarState {
    fn mini_month(&self) -> NaiveDate {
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
        div()
            .child(self.render_mini_month(library, now.date(), cx))
            .child(sidebar_label("Upcoming"))
            .child(self.render_upcoming(library, now, cx))
    }

    fn render_mini_month(
        &self,
        library: &AppSnapshot,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> Div {
        let month = self.calendar.mini_month();
        let anchor = self.calendar.anchor;
        let arrow = |id: &'static str, icon_name, label: &'static str, forward| {
            Button::new(id)
                .debug_selector(move || id.into())
                .ghost()
                .xsmall()
                .accessibility_label(label)
                .tooltip(label)
                .child(icon(icon_name, 14, MUTED))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.calendar.browse_month(forward);
                    cx.notify();
                }))
        };
        div()
            .pt_3()
            .child(
                div()
                    .px_2()
                    .pb_2()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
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
                    .grid()
                    .grid_cols(7)
                    .text_size(px(11.))
                    .children(WEEKDAYS.map(|day| {
                        div()
                            .pb_1()
                            .text_center()
                            .text_color(rgb(MUTED))
                            .child(day[..1].to_owned())
                    }))
                    .children(month_days(month, true).into_iter().map(|date| {
                        let selected = date == anchor;
                        let in_month = date.month() == month.month();
                        let busy = has_items(&library.calendar_events, &library.tasks, date);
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
                            .h(px(30.))
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .rounded_md()
                            .cursor_pointer()
                            .text_color(rgb(if date == today {
                                ACCENT_HOVER
                            } else if in_month {
                                TEXT_SECONDARY
                            } else {
                                0x5c5c5c
                            }))
                            .when(date == today, |day| day.font_weight(FontWeight::BOLD))
                            .when(selected, |day| day.bg(rgb(ACTIVE)))
                            .hover(|style| style.bg(rgb(HOVER)))
                            .focus(|style| style.bg(rgb(LINE)))
                            .child(date.day().to_string())
                            .child(
                                div()
                                    .size(px(3.))
                                    .rounded_full()
                                    .when(busy, |dot| dot.bg(rgb(ACCENT))),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.calendar.anchor = date;
                                this.calendar.browsed = None;
                                cx.notify();
                            }))
                    })),
            )
    }

    fn render_upcoming(
        &self,
        library: &AppSnapshot,
        now: chrono::NaiveDateTime,
        cx: &mut Context<Self>,
    ) -> Div {
        let days = upcoming(&library.calendar_events, &library.tasks, now);
        div()
            .when(days.is_empty(), |list| {
                list.child(sidebar_message("Nothing in the next 7 days"))
            })
            .children(days.into_iter().map(|(date, items)| {
                let heading = match (date - now.date()).num_days() {
                    0 => "Today".to_owned(),
                    1 => "Tomorrow".to_owned(),
                    _ => date.format("%A %-d %B").to_string(),
                };
                div()
                    .pb_2()
                    .child(sidebar_message(heading))
                    .children(items.into_iter().map(|item| {
                        let note_id = item.note_id.to_owned();
                        let is_event = item.kind == ItemKind::Event;
                        div()
                            .id(SharedString::from(format!("upcoming-{date}-{note_id}")))
                            .role(Role::Button)
                            .aria_label(item.label(date))
                            .tab_index(0)
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(HOVER)))
                            .focus(|style| style.bg(rgb(LINE)))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.))
                                    .text_color(rgb(TEXT_SECONDARY))
                                    .child(item.title.to_owned()),
                            )
                            .child(div().text_xs().text_color(rgb(MUTED)).child(if is_event {
                                item.time()
                            } else {
                                format!("Task · {}", item.time())
                            }))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if this.calendar.busy() {
                                    return;
                                }
                                this.calendar.anchor = date;
                                if is_event {
                                    this.edit_calendar_event(note_id.clone(), window, cx);
                                } else {
                                    this.show_task_in_tasks(&note_id, window, cx);
                                }
                            }))
                    }))
            }))
    }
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
