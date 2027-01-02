use std::collections::HashMap;

use gpui::{Corners, Role, relative};

use super::{
    grid::{DAY_SHARE, day_base},
    model::{busy_days, year_months},
    *,
};
use crate::ui::{
    brick::{CORNER, INK, OUTER_CORNER, Place},
    controls::stone_button,
    elastic::ElasticScrollExt,
    ink::Page,
};

/// Months get narrower than this only when a single one fills the page.
const MONTH_WIDTH: f32 = 206.;
const DAY_HEIGHT: f32 = 26.;

impl CastleApp {
    /// A wall of twelve stones, one for each month.
    pub(super) fn render_calendar_year(
        &self,
        library: &AppSnapshot,
        year: i32,
        sheet: Sheet,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = NaiveDate::from_ymd_opt(year, 1, 1)
            .zip(NaiveDate::from_ymd_opt(year, 12, 31))
            .map(|(first, last)| {
                busy_days(
                    &library.calendar_events,
                    self.connections.events(),
                    &library.tasks,
                    first,
                    last,
                )
            })
            .unwrap_or_default();
        self.beside_ink_tools(Page::Calendar, div())
            .id("calendar-year-grid")
            .debug_selector(|| "calendar-year-grid".into())
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                // Wraps to four, three, two or one month across.
                div()
                    .relative()
                    .min_h_full()
                    .flex()
                    .flex_wrap()
                    .gap(px(GAP))
                    .children(
                        year_months(year).map(|month| self.year_month(month, &busy, sheet, cx)),
                    )
                    .child(self.calendar_ink.overlay(View::Year)),
            )
            .elastic_scroll()
            .into_any_element()
    }

    fn year_month(
        &self,
        month: NaiveDate,
        busy: &HashMap<NaiveDate, Vec<CalendarEventColor>>,
        sheet: Sheet,
        cx: &mut Context<Self>,
    ) -> Div {
        let today = sheet.now.date();
        let this_month = today.with_day(1).unwrap_or(today);
        let base = match () {
            () if month == this_month => day_base(today, today),
            () if month < this_month => day_base(month, today),
            () => 0.,
        };
        let corners = Corners {
            bottom_right: if month.month() == 12 {
                OUTER_CORNER
            } else {
                CORNER
            },
            ..Corners::all(CORNER)
        };
        let title = stone_button(SharedString::from(format!("year-month-{month}")), cx)
            .h(px(26.))
            .px(px(8.))
            .accessibility_label(month.format("%B %Y").to_string())
            .child(
                div()
                    .font_family(HEAD_FONT)
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .text_color(rgb(if month < this_month { QUIET } else { TEXT }))
                    .child(month.format("%B").to_string()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.calendar.browse(month, View::Month);
                cx.notify();
            }));
        let days = month_days(month, true).into_iter().map(|date| {
            let day = div()
                .id(SharedString::from(format!("year-day-{date}")))
                .h(px(DAY_HEIGHT));
            if date.month() != month.month() {
                return day;
            }
            let place = self.waiting_day(date, sheet);
            let on_white = place.as_ref().is_some_and(|place| self.brick.is_on(place));
            let color = match () {
                () if on_white => INK,
                () if date == today => TEXT,
                () if date < today => MUTED,
                () => QUIET,
            };
            // Tab stops at the month names rather than at every day.
            day.debug_selector(move || format!("year-day-{date}"))
                .role(Role::Button)
                .aria_label(date.format("%A %-d %B %Y").to_string())
                .relative()
                .rounded(CORNER)
                .cursor_pointer()
                .hover(|style| style.bg(rgb(HOVER)))
                .child(self.calendar_ink.region(View::Year, Strip::Cell, date))
                .children(place.map(|place: Place| self.brick.spot(place, CORNER)))
                .child(small_day(date, busy.get(&date).map(Vec::as_slice), color))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_calendar_day(date, cx);
                }))
        });
        div()
            .relative()
            .flex_grow(1.)
            .flex_basis(relative(0.24))
            .min_w(px(MONTH_WIDTH))
            .child(
                self.brick
                    .stone(None)
                    .base(base)
                    .share(DAY_SHARE)
                    .corners(corners),
            )
            .child(
                div()
                    .relative()
                    .w_full()
                    .max_w(px(300.))
                    .px(px(12.))
                    .pt(px(12.))
                    .pb(px(6.))
                    .child(
                        div()
                            .relative()
                            .flex()
                            .pb(px(6.))
                            .child(self.calendar_ink.region(View::Year, Strip::Heading, month))
                            .child(title),
                    )
                    .child(
                        div()
                            .grid()
                            .grid_cols(7)
                            .text_size(px(12.))
                            .children(weekday_initials())
                            .children(days),
                    ),
            )
    }
}
