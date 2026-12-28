use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
};

use super::*;

const NUMBER_HEIGHT: f32 = 32.;
const ENTRY_HEIGHT: f32 = 22.;
const DAY_BOTTOM: f32 = 4.;
/// Room for the day's number and two lines, below which the month scrolls.
const MIN_WEEK_HEIGHT: f32 = NUMBER_HEIGHT + 2. * ENTRY_HEIGHT + DAY_BOTTOM;

/// How many entries a day lists in `room` lines. A day with more gives its
/// last line to the count of the rest.
fn entries_shown(total: usize, room: usize) -> usize {
    if total <= room {
        total
    } else {
        room.saturating_sub(1)
    }
}

impl CastleApp {
    pub(super) fn render_month(
        &self,
        days: Vec<CalendarDay<'_>>,
        month: u32,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let weeks = days.len().div_ceil(7).max(1);
        let height = (self.calendar.month_height / weeks as f32)
            .floor()
            .max(MIN_WEEK_HEIGHT);
        let app = cx.weak_entity();
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .grid()
                    .grid_cols(7)
                    .children(WEEKDAYS.map(|label| {
                        div()
                            .px(px(10.))
                            .py_2()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(label)
                    })),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    // The weeks share the height the last frame gave them.
                    .on_children_prepainted(move |bounds, _, cx| {
                        let Some(height) = bounds.first().map(|grid| f32::from(grid.size.height))
                        else {
                            return;
                        };
                        let app = app.clone();
                        cx.defer(move |cx| {
                            let _ = app.update(cx, |this, cx| {
                                if this.calendar.month_height != height {
                                    this.calendar.month_height = height;
                                    cx.notify();
                                }
                            });
                        });
                    })
                    .child(
                        self.ends_selection(div(), cx)
                            .id("calendar-month-grid")
                            .debug_selector(|| "calendar-month-grid".into())
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .grid()
                            .grid_cols(7)
                            .children(
                                days.into_iter()
                                    .map(|day| self.month_day(day, height, month, today, cx)),
                            ),
                    )
                    .child(self.calendar_ink.overlay(View::Month)),
            )
            .into_any_element()
    }

    fn month_day(
        &self,
        mut day: CalendarDay<'_>,
        height: f32,
        month: u32,
        today: NaiveDate,
        cx: &mut Context<Self>,
    ) -> Div {
        let date = day.date;
        let (color, entry_color) = if date.month() == month {
            (TEXT_SECONDARY, TEXT_SECONDARY)
        } else {
            (OUTSIDE_MONTH, MUTED)
        };
        let room = ((height - NUMBER_HEIGHT - DAY_BOTTOM) / ENTRY_HEIGHT) as usize;
        day.items.sort_by_key(|item| item.kind != ItemKind::Draft);
        let total = day.items.len();
        let shown = entries_shown(total, room);
        // Keep the preview visible without moving the row under a still finger.
        if shown > 0
            && let Some(index) = day.items[shown..]
                .iter()
                .position(|item| self.touch_selected(item))
        {
            day.items.swap(shown - 1, shown + index);
        }
        div()
            .relative()
            .min_w_0()
            .h(px(height))
            .overflow_hidden()
            .border_t_1()
            .border_color(rgb(LINE_SOFT))
            .child(self.calendar_ink.region(View::Month, Strip::Cell, date))
            .child({
                // Fills the day beneath its number and entries.
                let area = div()
                    .id(SharedString::from(format!("month-create-{date}")))
                    .debug_selector(move || format!("month-create-{date}"))
                    .absolute()
                    .inset_0()
                    .role(gpui::Role::Button)
                    .aria_label(format!("New event on {}", date.format("%A, %B %-d, %Y")))
                    .tab_index(0)
                    .hover(|style| style.bg(rgb(PANEL)))
                    .focus(|style| style.bg(rgb(HOVER)));
                self.selects_spot(area, Spot::Day(date), cx)
            })
            .child(
                div()
                    .h(px(NUMBER_HEIGHT))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .child(
                        self.covers_spots(div()).child(
                            Button::new(SharedString::from(format!("month-day-{date}")))
                                .debug_selector(move || format!("month-day-{date}"))
                                .ghost()
                                .size(px(24.))
                                .p_0()
                                .rounded_full()
                                .accessibility_label(date.format("%A, %B %-d, %Y").to_string())
                                .child(day_number(date, date == today, color).size(px(24.)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_calendar_day(date, cx);
                                })),
                        ),
                    ),
            )
            .children(
                day.items
                    .into_iter()
                    .take(shown)
                    .map(|item| self.month_entry(item, date, entry_color, cx)),
            )
            .when(shown < total, |cell| {
                cell.child(
                    div().px(px(4.)).flex().child(
                        self.covers_spots(div()).child(
                            Button::new(SharedString::from(format!("month-more-{date}")))
                                .debug_selector(move || format!("month-more-{date}"))
                                .ghost()
                                .xsmall()
                                .h(px(ENTRY_HEIGHT - 2.))
                                .px(px(6.))
                                .text_color(rgb(MUTED))
                                .label(format!("+{} more", total - shown))
                                .accessibility_label(format!(
                                    "Show all {total} entries on {}",
                                    date.format("%A, %B %-d")
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_calendar_day(date, cx);
                                })),
                        ),
                    ),
                )
            })
    }

    fn month_entry(
        &self,
        item: Item<'_>,
        day: NaiveDate,
        color: u32,
        cx: &mut Context<Self>,
    ) -> Div {
        let selected = self.touch_selected(&item);
        let entry = self
            .calendar_entry(item, day, cx)
            .h(px(ENTRY_HEIGHT - 2.))
            .px(px(6.))
            .flex()
            .items_center()
            .gap(px(6.))
            .text_xs()
            .text_color(rgb(color))
            .when(
                item.kind == ItemKind::Draft || self.shows_event(&item),
                |entry| entry.bg(rgb(ACTIVE)),
            )
            .when(selected, |entry| entry.px(px(20.)).text_color(rgb(TEXT)))
            .when(!selected, |entry| {
                entry.child(
                    div()
                        .flex_none()
                        .size(px(6.))
                        .rounded_full()
                        .bg(rgb(item.marker())),
                )
            })
            .child(div().min_w_0().truncate().child(item.heading()));
        div()
            .h(px(ENTRY_HEIGHT))
            .px(px(4.))
            .child(self.calendar_entry_menu(entry, item, day, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::entries_shown;

    #[test]
    fn a_full_day_gives_its_last_line_to_the_rest() {
        assert_eq!(entries_shown(0, 3), 0);
        assert_eq!(entries_shown(3, 3), 3);
        assert_eq!(entries_shown(4, 3), 2);
        assert_eq!(entries_shown(9, 2), 1);
    }
}
