use gpui::Corners;

use super::{
    grid::{DAY_SHARE, day_base},
    *,
};
use crate::ui::{
    brick::{CORNER, INK, OUTER_CORNER, pointed},
    controls::{focus_ring, stone_button},
    elastic::ElasticScrollExt,
};

const NUMBER_HEIGHT: f32 = 34.;
const ENTRY_HEIGHT: f32 = 23.;
const DAY_BOTTOM: f32 = 3.;
/// Room for the day's number and two lines, below which the month scrolls.
const MIN_WEEK_HEIGHT: f32 = NUMBER_HEIGHT + 2. * ENTRY_HEIGHT + DAY_BOTTOM;
/// How much deeper the days of other months lie.
const OUTSIDE: f32 = -7.;

/// How many entries a day lists in `room` lines. A day with more gives its
/// last line to the count of the rest.
fn entries_shown(total: usize, room: usize) -> usize {
    if total <= room {
        total
    } else {
        room.saturating_sub(1)
    }
}

/// The height of each of `weeks` that share the page with the gaps between
/// them.
fn week_height(page: f32, weeks: usize) -> f32 {
    let gaps = GAP * weeks.saturating_sub(1) as f32;
    ((page - gaps) / weeks.max(1) as f32)
        .floor()
        .max(MIN_WEEK_HEIGHT)
}

impl CastleApp {
    pub(super) fn render_month(
        &self,
        days: Vec<CalendarDay<'_>>,
        month: u32,
        sheet: Sheet,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let height = week_height(self.calendar.month_height, days.len().div_ceil(7));
        let last = days.last().map(|day| day.date);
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
                    .h(px(30.))
                    .grid()
                    .grid_cols(7)
                    .gap(px(GAP))
                    .items_center()
                    .text_size(px(12.5))
                    .text_color(rgb(MUTED))
                    .children(WEEKDAYS.map(|label| div().px(px(11.)).child(label))),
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
                            .grid()
                            .grid_cols(7)
                            .gap(px(GAP))
                            .children(days.into_iter().map(|day| {
                                let corners = Corners {
                                    bottom_right: if last == Some(day.date) {
                                        OUTER_CORNER
                                    } else {
                                        CORNER
                                    },
                                    ..Corners::all(CORNER)
                                };
                                let outside = day.date.month() != month;
                                self.month_day(day, height, outside, corners, sheet, cx)
                            }))
                            .elastic_scroll(),
                    )
                    .child(self.calendar_ink.overlay(View::Month)),
            )
            .into_any_element()
    }

    fn month_day(
        &self,
        mut day: CalendarDay<'_>,
        height: f32,
        outside: bool,
        corners: Corners<Pixels>,
        sheet: Sheet,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let date = day.date;
        let today = sheet.now.date();
        let base = if outside {
            OUTSIDE
        } else {
            day_base(date, today)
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
            .id(SharedString::from(format!("month-cell-{date}")))
            .group("month-cell")
            .relative()
            .min_w_0()
            .h(px(height))
            .overflow_hidden()
            .child(
                self.brick
                    .stone(None)
                    .base(base)
                    .share(DAY_SHARE)
                    .corners(corners),
            )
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
                    .rounded(CORNER)
                    .focus_visible(|style| style.shadow(focus_ring()))
                    .child(pointed("month-cell", corners));
                self.selects_spot(area, Spot::Day(date), cx)
            })
            .child(self.month_number(date, outside, sheet, cx))
            .children(day.items.into_iter().take(shown).map(|item| {
                div()
                    .px(px(GAP))
                    .child(self.month_note(item, date, ENTRY_HEIGHT, sheet, cx))
            }))
            .when(shown < total, |cell| {
                let rest = total - shown;
                cell.child(
                    div().px(px(GAP)).flex().child(
                        self.covers_spots(div()).child(
                            stone_button(SharedString::from(format!("month-more-{date}")), cx)
                                .debug_selector(move || format!("month-more-{date}"))
                                .h(px(ENTRY_HEIGHT - GAP))
                                .px(px(7.))
                                .accessibility_label(format!(
                                    "Show all {total} entries on {}",
                                    date.format("%A, %B %-d")
                                ))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(rgb(MUTED))
                                        .child(format!("{rest} more")),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open_calendar_day(date, cx);
                                })),
                        ),
                    ),
                )
            })
    }

    /// A day's number, which opens the day. The first of a month names it.
    fn month_number(
        &self,
        date: NaiveDate,
        outside: bool,
        sheet: Sheet,
        cx: &mut Context<Self>,
    ) -> Div {
        let today = sheet.now.date();
        let place = self.waiting_day(date, sheet);
        let on_white = place.as_ref().is_some_and(|place| self.brick.is_on(place));
        let color = match () {
            () if on_white => INK,
            () if date == today => TEXT,
            () if outside => OUTSIDE_MONTH,
            () if date < today => MUTED,
            () => QUIET,
        };
        let name = match date.day() {
            1 => date.format("%-d %b").to_string(),
            day => day.to_string(),
        };
        div()
            .relative()
            .h(px(NUMBER_HEIGHT))
            .px(px(5.))
            .flex()
            .items_center()
            .child(
                self.covers_spots(div())
                    .relative()
                    .children(place.map(|place| self.brick.spot(place, CORNER)))
                    .child(
                        stone_button(SharedString::from(format!("month-day-{date}")), cx)
                            .debug_selector(move || format!("month-day-{date}"))
                            .h(px(22.))
                            .min_w(px(22.))
                            .px(px(5.))
                            .accessibility_label(date.format("%A, %B %-d, %Y").to_string())
                            .child(
                                div()
                                    .figures()
                                    .text_size(px(UI_SIZE))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(color))
                                    .child(name),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_calendar_day(date, cx);
                            })),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_day_gives_its_last_line_to_the_rest() {
        assert_eq!(entries_shown(0, 3), 0);
        assert_eq!(entries_shown(3, 3), 3);
        assert_eq!(entries_shown(4, 3), 2);
        assert_eq!(entries_shown(9, 2), 1);
    }

    #[test]
    fn weeks_and_the_gaps_between_them_fill_the_page() {
        assert_eq!(week_height(712., 5), 140.);
        assert_eq!(week_height(120., 5), MIN_WEEK_HEIGHT);
    }
}
