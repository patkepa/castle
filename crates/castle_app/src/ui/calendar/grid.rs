//! The hours of a day or a week. Every day is a stone, and the part of today
//! that is used up ends in battlements.

use chrono::{NaiveDateTime, Weekday};
use gpui::{Bounds, Corners, canvas, fill, relative, size};

use super::*;
use crate::ui::brick::{self, CORNER, INK, OUTER_CORNER, Place, SOFT_INK};

const HEADING: f32 = 42.;
/// The width of a day's name when there is a single one.
const DAY_NAME: f32 = 110.;
/// How much of a weekday's width a day of the weekend gets in a week.
const WEEKEND: f32 = 0.76;
/// How much of the white's light a day takes. What is in it takes all of it.
pub(super) const DAY_SHARE: f32 = 0.35;
/// The part of today that is used up, and the teeth at its end.
const USED: u32 = 0x0b0b0b;
const TOOTH: f32 = 13.;
const TOOTH_DEPTH: f32 = 5.;
/// Hours that have passed today.
const PASSED: u32 = 0x4c4c4c;
/// The line at the quarter hour that is pointed at.
const RULE: u32 = 0x8a8a8a;
/// The height of an hour's label.
const LABEL: f32 = 16.;

pub(super) fn weekend(date: NaiveDate) -> bool {
    matches!(date.weekday(), Weekday::Sat | Weekday::Sun)
}

/// How bright a day's stone is. Days that have passed lie deeper.
pub(super) fn day_base(date: NaiveDate, today: NaiveDate) -> f32 {
    if date == today {
        9.
    } else if date < today {
        -6.
    } else if weekend(date) {
        -3.
    } else {
        0.
    }
}

fn time_rule(at: Pixels, color: u32) -> Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .top(at)
        .h(px(1.))
        .bg(rgb(color))
}

/// The columns and teeth of today's used-up part, `width` wide. Every other
/// tooth reaches further into the time that is left.
fn teeth(width: f32) -> (usize, f32) {
    let count = ((width / TOOTH).round() as usize).max(7) | 1;
    (count, width / count as f32)
}

/// Darkens the hours of today until now.
fn used_up(until: Pixels) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let used = Bounds::new(bounds.origin, size(bounds.size.width, until));
            window.paint_quad(fill(used, rgb(USED)));
            let (count, width) = teeth(bounds.size.width.into());
            for tooth in (0..count).step_by(2) {
                let corner = used.bottom_left() + point(px(tooth as f32 * width), px(0.));
                let shape = size(px(width), px(TOOTH_DEPTH));
                window.paint_quad(fill(Bounds::new(corner, shape), rgb(USED)));
            }
        },
    )
    .absolute()
    .inset_0()
}

impl CastleApp {
    /// Today has the white while nothing in the calendar is selected.
    pub(super) fn waiting_day(&self, date: NaiveDate, sheet: Sheet) -> Option<Place> {
        let calendar = &self.calendar;
        let selected = calendar.selected_event.is_some()
            || calendar.form.is_some()
            || calendar.selection.is_some();
        (sheet.live && date == sheet.now.date() && !selected).then_some(Place::Day(date))
    }

    pub(super) fn render_time_grid(
        &self,
        days: Vec<CalendarDay<'_>>,
        sheet: Sheet,
        scroll: &ScrollHandle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let week = days.len() == 7;
        let view = if week { View::Week } else { View::Day };
        let height_of = |minutes: u32| px(minutes as f32 * self.calendar.hour_height / 60.);
        let ink = |strip, date| self.calendar_ink.region(view, strip, date);
        let (today, minute) = (sheet.now.date(), sheet.minute());
        let shows_today = days.iter().any(|day| day.date == today);
        let selected_slot = self.calendar.selection.map(Selection::pointer);
        let pointed = match selected_slot.or(self.calendar.hovered_slot) {
            Some(Spot::Slot(date, minute)) => Some((date, minute)),
            _ => None,
        };
        let column = |date: NaiveDate| {
            div()
                .flex_basis(px(0.))
                .flex_grow(if week && weekend(date) { WEEKEND } else { 1. })
                .min_w_0()
        };
        let row = || div().flex().gap(px(GAP));
        let margin = || div().flex_none().w(px(TIME_LABEL_WIDTH));

        // The hours scroll over the stones of their days.
        let last = days.last().map(|day| day.date);
        let stones = row()
            .absolute()
            .inset_0()
            .child(margin())
            .children(days.iter().map(|day| {
                let corners = Corners {
                    bottom_right: if last == Some(day.date) {
                        OUTER_CORNER
                    } else {
                        CORNER
                    },
                    ..Corners::all(CORNER)
                };
                let stone = self.brick.stone(None).share(DAY_SHARE).corners(corners);
                column(day.date)
                    .relative()
                    .child(stone.base(day_base(day.date, today)))
            }));
        let used = |cell: Div, date: NaiveDate, top: bool| {
            cell.when(date == today, |cell| {
                cell.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(rgb(USED))
                        .when(top, |ground| ground.rounded_t(CORNER)),
                )
            })
        };
        let headings = row()
            .flex_none()
            .h(px(HEADING))
            .child(margin())
            .children(days.iter().map(|day| {
                let date = day.date;
                let place = self
                    .waiting_day(date, sheet)
                    .filter(|_| !self.on_phone() || week);
                let on_white = place.as_ref().is_some_and(|place| self.brick.is_on(place));
                let is_pointed = pointed.is_some_and(|(pointed, _)| pointed == date);
                let (name, number) = match () {
                    () if on_white => (SOFT_INK, INK),
                    () if is_pointed || date == today => (TEXT, TEXT),
                    () if date < today => (MUTED, MUTED),
                    () => (MUTED, QUIET),
                };
                // The name of a single day is no wider than in a week.
                let words = div()
                    .when(date == today, |day| {
                        day.debug_selector(|| "calendar-today-heading".into())
                    })
                    .relative()
                    .h_full()
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(UI_SIZE))
                    .font_weight(FontWeight::MEDIUM)
                    .when(!week, |words| words.flex_none().min_w(px(DAY_NAME)))
                    .when(week, |words| words.w_full())
                    .children(place.map(|place| self.brick.spot(place, CORNER)))
                    .child(
                        div()
                            .text_color(rgb(name))
                            .child(date.format("%a").to_string()),
                    )
                    .child(
                        div()
                            .figures()
                            .text_color(rgb(number))
                            .child(date.day().to_string()),
                    );
                used(column(date).relative(), date, true)
                    .flex()
                    .overflow_hidden()
                    .child(words)
                    .child(ink(Strip::Heading, date))
            }));
        let all_day = days
            .iter()
            .any(|day| {
                day.items.iter().any(Item::all_day)
                    // The row stays for its ink when its last entry has gone.
                    || self.calendar_ink.holds(view, Strip::AllDay, day.date)
            })
            .then(|| {
                row()
                    .id("calendar-all-day")
                    .debug_selector(|| "calendar-all-day".into())
                    .flex_none()
                    .max_h(px(112.))
                    .overflow_y_scroll()
                    .child(
                        margin()
                            .pr(px(8.))
                            .text_right()
                            .text_size(px(12.5))
                            .line_height(px(27.))
                            .text_color(rgb(MUTED))
                            .child("All day"),
                    )
                    .children(days.iter().map(|day| {
                        let items = day.items.iter().filter(|item| item.all_day());
                        let items =
                            items.map(|item| self.calendar_note(*item, day.date, None, sheet, cx));
                        used(column(day.date).relative(), day.date, false)
                            .child(ink(Strip::AllDay, day.date))
                            .child(div().px(px(GAP)).children(items))
                    }))
            });

        let label = |minute: u32| {
            div()
                .absolute()
                .right(px(8.))
                .top(height_of(minute) - px(LABEL / 2.))
        };
        // Leave room for the clock and the quarter hour under the pointer,
        // even when an hour is only a little taller than its label.
        let apart = |a: u32, b: u32| height_of(a.abs_diff(b)) >= px(LABEL + GAP);
        let clear_of_now = |at| !shows_today || apart(at, minute);
        let pointer = pointed.map(|(_, at)| at).filter(|&at| clear_of_now(at));
        let is_clear = |at| clear_of_now(at) && pointer.is_none_or(|other| apart(at, other));
        let interval = [model::SLOT_MINUTES, 30]
            .into_iter()
            .find(|&step| height_of(step) >= self.metrics().course)
            .unwrap_or(60);
        let ticks = (interval..DAY_END)
            .step_by(interval as usize)
            .filter(|&at| is_clear(at));
        let hours = margin()
            .relative()
            .h(height_of(DAY_END))
            .figures()
            .text_size(px(12.5))
            .line_height(px(LABEL))
            .text_color(rgb(MUTED))
            .children(ticks.map(|at| {
                label(at)
                    .when(shows_today && at < minute, |label| {
                        label.text_color(rgb(PASSED))
                    })
                    .child(if interval == 60 {
                        (at / 60).to_string()
                    } else {
                        time_label(at)
                    })
            }))
            .when(shows_today, |hours| {
                hours.child(
                    label(minute)
                        .debug_selector(|| "calendar-now-label".into())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(TEXT))
                        .child(time_label(minute)),
                )
            })
            .children(pointer.map(|at| {
                label(at)
                    .pl(px(6.))
                    .bg(rgb(brick::GROUND))
                    .text_color(rgb(TEXT))
                    .child(time_label(at))
            }));
        let dragging = self.calendar.selection.is_some() || self.calendar.event_drag.is_some();
        let show_headings = !self.on_phone()
            || week
            || self.calendar_ink.on()
            || days
                .iter()
                .any(|d| self.calendar_ink.holds(view, Strip::Heading, d.date));
        let tracks = self
            .ends_selection(row().relative(), cx)
            .when(sheet.live, |tracks| tracks.child(self.hour_gestures(cx)))
            .child(hours)
            .children(days.into_iter().map(|day| {
                let date = day.date;
                let rule = pointed
                    .filter(|(pointed, _)| *pointed == date && selected_slot.is_none())
                    .map(|(_, at)| time_rule(height_of(at), RULE));
                let mut placements = place(
                    day.items
                        .into_iter()
                        .filter(|item| !item.all_day())
                        .collect(),
                );
                // Keep touch handles above adjacent entries without changing lanes.
                if self.calendar.touch_event.is_some() {
                    placements.sort_by_key(|placed| self.touch_selected(&placed.item));
                }
                let entries = placements
                    .into_iter()
                    .map(|placed| {
                        let width = 1. / placed.lanes as f32;
                        let item = placed.item;
                        let height = height_of(item.end - item.start);
                        div()
                            .absolute()
                            .top(height_of(item.start))
                            .left(relative(placed.lane as f32 * width))
                            .w(relative(width))
                            .pr(px(GAP))
                            .child(self.calendar_note(item, date, Some(height), sheet, cx))
                    })
                    .collect::<Vec<_>>();
                let track = self
                    .event_track(date, cx)
                    .id(SharedString::from(format!("calendar-track-{date}")))
                    .relative()
                    .h(height_of(DAY_END))
                    .when(date == today, |track| {
                        track.child(used_up(height_of(minute)))
                    })
                    .children(
                        Spot::slots(date).map(|(_, spot)| self.calendar_slot(spot, dragging, cx)),
                    )
                    .children(rule)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(GAP))
                            .right_0()
                            .children(entries),
                    )
                    // Keep the current time visible over events in progress.
                    .when(date == today, |track| {
                        track.child(
                            time_rule(height_of(minute), TEXT_SECONDARY)
                                .debug_selector(|| "calendar-now-line".into())
                                .flex()
                                .items_center()
                                .child(div().size(px(7.)).rounded_full().bg(rgb(TEXT))),
                        )
                    });
                column(date).child(track.child(ink(Strip::Hours, date)))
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
                    // Keep the names of the days readable in narrow windows.
                    .min_w(px(if week {
                        TIME_LABEL_WIDTH + 7. * 80.
                    } else {
                        300.
                    }))
                    .child(stones)
                    // On iPhone the date is already between Previous and Next.
                    // Keep the ink strip when it has marks or is in use.
                    .when(show_headings, |grid| grid.child(headings))
                    .children(all_day)
                    .child(
                        div()
                            .id("calendar-hours")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(scroll)
                            .child(tracks),
                    )
                    .child(self.calendar_ink.overlay(view)),
            )
            .into_any_element()
    }

    /// A quarter hour that can start an event.
    fn calendar_slot(&self, spot: Spot, dragging: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let Spot::Slot(date, time) = spot else {
            unreachable!("only quarter hours are laid out in a grid of hours");
        };
        let full_hour = time % 60 == 0;
        let label = format!("{} {}", date.format("%a"), time_label(time));
        let slot = div()
            .id(("calendar-slot", time as usize))
            .debug_selector(move || format!("calendar-slot-{date}-{time}"))
            // A rounded pixel height would accumulate error over 96 slots.
            .h(relative(model::SLOT_MINUTES as f32 / DAY_END as f32))
            .when(!dragging, |slot| {
                slot.on_hover(cx.listener(move |this, over: &bool, _, cx| {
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
            // Tab stops at the hours, and names the one it is on.
            .when(full_hour, |slot| {
                slot.tab_index(0)
                    .px(px(6.))
                    .rounded(px(3.))
                    .text_size(px(11.))
                    .line_height(px(self.calendar.hour_height / 4.))
                    .text_color(gpui::transparent_black())
                    .focus_visible(|slot| slot.bg(rgb(ACTIVE)).text_color(rgb(TEXT)))
                    .aria_label(label.clone())
                    .child(label)
            });
        self.selects_spot(slot, spot, cx)
    }
}

/// A time the way it is written beside the hours, such as "9:30".
pub(super) fn time_label(minutes: u32) -> String {
    format!("{}:{:02}", minutes / 60, minutes % 60)
}

/// What a page of the calendar is drawn for.
#[derive(Clone, Copy)]
pub(super) struct Sheet {
    pub now: NaiveDateTime,
    /// Whether this is the page itself and not one that fades away.
    pub live: bool,
}

impl Sheet {
    pub(super) fn minute(self) -> u32 {
        self.now.hour() * 60 + self.now.minute()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todays_used_up_part_starts_and_ends_with_a_long_tooth() {
        for width in [60., 150., 198.4, 1_100.] {
            let (count, tooth) = teeth(width);
            assert_eq!(count % 2, 1);
            assert!((count as f32 * tooth - width).abs() < 0.01);
            assert!(
                count >= 7 && tooth < TOOTH * 1.2,
                "{count} teeth of {tooth}"
            );
        }
    }

    #[test]
    fn days_sink_once_they_have_passed_and_today_stands_out() {
        let day = |value: &str| value.parse::<NaiveDate>().unwrap();
        let today = day("2026-12-24");
        let base = |value| day_base(day(value), today);
        assert!(base("2026-12-24") > base("2026-12-25"));
        assert!(base("2026-12-25") > base("2026-12-26"), "a Saturday");
        assert!(base("2026-12-26") > base("2026-12-23"));
    }
}
