use super::*;
use gpui::TouchPhase::{Cancelled, Ended, Moved, Started};

impl Page<'_> {
    pub(super) fn hold(&mut self, position: Spot) {
        self.touch(gpui::TouchPhase::Started, position);
        crate::ui::motion::advance_frame(self.cx, 550);
    }

    pub(super) fn review_bounds(&mut self, day: u32) -> gpui::Bounds<Pixels> {
        self.cx.run_until_parked();
        let id = format!("calendar-entry-2026-12-{day}-{}", self.note()).leak();
        self.cx.debug_bounds(id).unwrap()
    }
}

#[gpui::test]
fn tablet_year_ink_scrolls_with_its_month(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Tablet, 820., 680., |page| {
        page.choose(View::Year);
        page.click("calendar-draw");
        let area = page.cx.debug_bounds("calendar-ink-area").unwrap();
        let grid = page.cx.debug_bounds("calendar-year-grid").unwrap();
        let tools = page.cx.debug_bounds("calendar-ink").unwrap();
        assert!(grid.right() <= tools.left());
        let scroll = |dy| gpui::ScrollEvent {
            position: area.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            ..Default::default()
        };
        page.cx.simulate_event(scroll(-2000.));
        let start = page.year_day("2026-12-09");
        let end = page.year_day("2026-12-10");
        assert!(area.contains(&start));
        page.touch(Started, start);
        page.touch(Moved, end);
        page.touch(Ended, end);
        let strokes = page.strokes();
        assert_eq!(strokes.len(), 1);
        assert_eq!(strokes[0]["pin"]["date"], "2026-12-09");

        page.cx.simulate_event(scroll(52.));
        let moved = page.year_day("2026-12-09");
        assert!(moved.y > start.y);
        assert!(!page.erases(start));
        assert!(page.erases(moved));
    });
}

#[gpui::test]
fn tablet_hold_draws_a_calendar_range_and_respects_cancellation(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Tablet, 1240., 1700., |page| {
        let start = page.slot(23, 780, 0.5);
        let end = page.slot(23, 870, 0.5);
        for phase in [Cancelled, Ended] {
            page.hold(start);
            page.touch(Moved, end);
            page.app.read_with(page.cx, |app, _| {
                let fields = app.calendar.selection.unwrap().fields();
                assert_eq!(fields.start_time, "13:00");
                assert_eq!(fields.end_time, "14:45");
            });
            page.touch(phase, end);
            page.app.read_with(page.cx, |app, _| {
                assert!(app.calendar.selection.is_none());
                assert_eq!(app.calendar.form.is_some(), phase == Ended);
            });
        }
    });
}

#[gpui::test]
fn tablet_hold_moves_an_event_across_week_columns_without_opening_it(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Tablet, 1194., 834., |page| {
        let from = page.review_bounds(23).center();
        let to = point(
            page.slot(24, 705, 0.5).x,
            from.y + px(DEFAULT_HOUR_HEIGHT * 0.75),
        );
        page.hold(from);
        assert!(page.shows("calendar-resize-start"));
        assert!(page.shows("calendar-resize-end"));
        page.touch(Moved, to);
        assert_eq!(page.review_bounds(24).center(), to);
        assert_eq!(page.review().0.date, "2026-12-23");
        page.touch(Ended, to);
        page.cx.run_until_parked();
        page.receive_change();
        let event = page.review().0;
        assert_eq!(event.date, "2026-12-24");
        assert_eq!(event.start_time, "10:45");
        assert_eq!(event.end_time.as_deref(), Some("12:45"));
        assert!(!page.shows("calendar-date"));
        assert!(page.shows("calendar-resize-start"));
    });
}

#[gpui::test]
fn phone_hold_leaves_handles_for_resizing_both_ends_and_moving_again(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Phone, 390., 844., |page| {
        let original = page.review_bounds(23);
        page.hold(original.center());
        page.touch(Ended, original.center());
        assert!(page.shows("calendar-resize-start"));
        assert!(!page.shows("calendar-date"));
        for (handle, shift, start, end) in [
            ("calendar-resize-start", -28., "09:30", "12:00"),
            ("calendar-resize-end", 14., "09:30", "12:15"),
        ] {
            let grip = page.cx.debug_bounds(handle).unwrap().center();
            let target = grip + point(px(0.), px(shift));
            page.hold(grip);
            page.touch(Moved, target);
            page.touch(Ended, target);
            page.cx.run_until_parked();
            page.receive_change();
            let event = page.review().0;
            assert_eq!(event.start_time, start);
            assert_eq!(event.end_time.as_deref(), Some(end));
        }
        let center = page.review_bounds(23).center();
        let later = center + point(px(0.), px(DEFAULT_HOUR_HEIGHT));
        page.touch(Started, center);
        page.touch(Moved, later);
        page.touch(Ended, later);
        page.cx.run_until_parked();
        page.receive_change();
        let event = page.review().0;
        assert_eq!(event.start_time, "10:30");
        assert_eq!(event.end_time.as_deref(), Some("13:15"));
        let blank = page.slot(23, 840, 0.5);
        page.touch(Started, blank);
        page.touch(Ended, blank);
        assert!(!page.shows("calendar-resize-end"));
        assert!(!page.shows("calendar-date"));
    });
}

#[gpui::test]
fn a_quarter_hour_event_still_has_room_to_move_between_the_handles(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Tablet, 1024., 768., |page| {
        let bounds = page.review_bounds(23);
        let end = point(bounds.center().x, bounds.bottom() - px(4.));
        page.hold(end);
        page.touch(Ended, end - point(px(0.), bounds.size.height));
        page.cx.run_until_parked();
        page.receive_change();
        let short = page.review_bounds(23);
        assert_eq!(short.size.height, px(14.));
        let later = short.center() + point(px(0.), px(DEFAULT_HOUR_HEIGHT));
        page.touch(Started, short.center());
        page.touch(Moved, later);
        assert_eq!(page.review_bounds(23).center(), later);
        page.touch(Ended, later);
        page.cx.run_until_parked();
        page.receive_change();
        let saved = page.review().0;
        assert_eq!(saved.start_time, "11:00");
        assert_eq!(saved.end_time.as_deref(), Some("11:15"));
        page.cx.simulate_keystrokes("escape");
        assert!(!page.shows("calendar-resize-end"));
    });
}

#[gpui::test]
fn phone_cancels_an_edge_hold_and_still_opens_the_event_on_tap(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Phone, 390., 844., |page| {
        let original = page.review_bounds(23);
        let top = point(original.center().x, original.top() + px(8.));
        let later = top + point(px(0.), px(28.));
        page.hold(top);
        page.touch(Moved, later);
        let preview = page.review_bounds(23);
        assert_eq!(preview.top(), original.top() + px(28.));
        assert_eq!(preview.bottom(), original.bottom());
        page.touch(Cancelled, later);
        assert_eq!(page.review_bounds(23), original);
        assert!(!page.shows("calendar-resize-start"));
        assert_eq!(page.review().0.start_time, "10:00");
        page.touch(Started, original.center());
        page.touch(Ended, original.center());
        assert!(page.shows("calendar-date"));
    });
}

#[gpui::test]
fn a_swipe_before_the_hold_scrolls_past_the_event(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Phone, 390., 844., |page| {
        let center = page.review_bounds(23).center();
        let up = center - point(px(0.), px(60.));
        page.touch(Started, center);
        page.touch(Moved, up);
        crate::ui::motion::advance_frame(page.cx, 550);
        page.touch(Ended, up);
        assert!(page.review_bounds(23).center().y < center.y);
        assert!(!page.shows("calendar-resize-start"));
        assert!(!page.shows("calendar-date"));
        assert_eq!(page.review().0.start_time, "10:00");
    });
}

#[gpui::test]
fn dragging_near_the_edge_scrolls_until_the_event_is_dropped_outside(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Phone, 390., 844., |page| {
        let scroll = page
            .app
            .read_with(page.cx, |app, _| app.calendar.time_scroll.clone());
        let from = page.review_bounds(23).center();
        let edge = point(from.x, scroll.bounds().top() + px(8.));
        let before = scroll.offset();
        page.hold(from);
        page.touch(Moved, edge);
        for _ in 0..5 {
            crate::ui::motion::advance_frame(page.cx, 32);
        }
        let after = scroll.offset();
        assert!(after.y > before.y + px(14.));
        assert!((page.review_bounds(23).center().y - edge.y).abs() <= px(7.));
        page.touch(Ended, edge - point(px(0.), px(32.)));
        crate::ui::motion::advance_frame(page.cx, 32);
        assert_eq!(scroll.offset(), after);
        assert!(!page.shows("calendar-resize-start"));
        assert_eq!(page.review().0.start_time, "10:00");
    });
}

#[gpui::test]
fn tablet_month_moves_an_event_by_date_without_changing_the_hours(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Tablet, 1194., 834., |page| {
        page.choose(View::Month);
        let from = page.review_bounds(23).center();
        let to = page.cell("2026-12-29", 0.5, 48.);
        page.hold(from);
        page.touch(Moved, to);
        assert!(page.shows("calendar-resize-end"));
        page.touch(Ended, to);
        page.cx.run_until_parked();
        page.receive_change();
        let event = page.review().0;
        assert_eq!(event.date, "2026-12-29");
        assert_eq!(event.start_time, "10:00");
        assert_eq!(event.end_time.as_deref(), Some("12:00"));
        let handle = page
            .cx
            .debug_bounds("calendar-resize-end")
            .unwrap()
            .center();
        assert!(page.review_bounds(29).contains(&handle));
        let to = page.cell("2026-12-31", 0.5, 48.);
        page.hold(handle);
        let before = page.cell("2026-12-28", 0.5, 48.);
        page.touch(Moved, before);
        page.app.read_with(page.cx, |app, _| {
            assert_eq!(app.calendar.event_drag.as_ref().unwrap().preview, event);
        });
        page.touch(Moved, to);
        page.touch(Ended, to);
        page.cx.run_until_parked();
        page.receive_change();
        let event = page.review().0;
        assert_eq!(event.date, "2026-12-29");
        assert_eq!(event.end_date.as_deref(), Some("2026-12-31"));
        assert_eq!(event.end_time.as_deref(), Some("12:00"));
    });
}
