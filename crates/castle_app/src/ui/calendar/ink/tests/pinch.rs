use super::*;
use gpui::{
    PinchEvent,
    TouchPhase::{self, Cancelled, Ended, Moved, Started},
};

impl Page<'_> {
    fn pinch_step(&mut self, phase: TouchPhase, position: Spot, delta: f32) {
        self.cx.simulate_event(PinchEvent {
            phase,
            position,
            delta,
            ..Default::default()
        });
    }

    fn pinch(&mut self, at: Spot, delta: f32) {
        self.pinch_step(Started, at, 0.);
        self.pinch_step(Moved, at, delta);
        self.pinch_step(Ended, at, 0.);
    }
}

#[gpui::test]
fn pinching_a_week_event_keeps_its_time_in_place_and_carries_into_day(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Desktop, 1240., 680., |page| {
        let before = page.review_bounds(23);
        let middle = before.center();
        let grid = page.cx.debug_bounds("calendar-time-grid").unwrap();
        page.pinch(middle, 0.31);
        let zoomed = page.review_bounds(23);
        assert_eq!(zoomed.size.width, before.size.width);
        assert!((zoomed.size.height - before.size.height * 1.31).abs() <= px(1.));
        assert!((zoomed.center().y - middle.y).abs() <= px(1.));
        assert_eq!(page.cx.debug_bounds("calendar-time-grid").unwrap(), grid);
        // A non-integral slot height must still line up hours into the day.
        let slot = page
            .cx
            .debug_bounds("calendar-slot-2026-12-23-600")
            .unwrap();
        assert!((slot.top() - zoomed.top()).abs() <= px(1.));

        page.choose(View::Day);
        let day = page.review_bounds(23);
        assert_eq!(day.size.height, zoomed.size.height);
        page.pinch(day.center(), -0.5);
        let dense = page.review_bounds(23);
        assert!((dense.size.height - zoomed.size.height / 2.).abs() <= px(1.));
        assert!((dense.center().y - day.center().y).abs() <= px(1.));
        page.choose(View::Week);
        assert_eq!(page.review_bounds(23).size.height, dense.size.height);
    });
}

#[gpui::test]
fn only_a_pinch_starting_on_visible_hours_changes_the_grid(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Desktop, 1200., 740., |page| {
        let before = page.review_bounds(23);
        let at = before.center();
        let header = page.cx.debug_bounds("calendar-toolbar").unwrap().center();
        page.pinch_step(Started, header, 0.);
        page.pinch_step(Moved, at, 1.);
        page.pinch_step(Ended, at, 0.);
        assert_eq!(page.review_bounds(23), before);
        page.cx.simulate_click(at, Modifiers::default());
        assert!(page.shows("calendar-event-popover"));
        page.pinch(at, 1.);
        assert_eq!(page.review_bounds(23), before);
        page.cx.simulate_keystrokes("escape");
        for view in [View::Month, View::Year] {
            page.choose(view);
            page.pinch(at, 1.);
        }
        page.choose(View::Week);
        assert_eq!(page.review_bounds(23), before);
    });
}

#[gpui::test]
fn a_compact_quarter_hour_stays_clickable_between_the_grips(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Desktop, 1240., 720., |page| {
        let before = page.review_bounds(23);
        let end = point(before.center().x, before.bottom() - px(2.));
        page.drag(&[end, end - point(px(0.), before.size.height)]);
        page.receive_change();
        let short = page.review_bounds(23);
        page.pinch(short.center(), -0.5);
        let compact = page.review_bounds(23);
        let slot = page
            .cx
            .debug_bounds("calendar-slot-2026-12-23-600")
            .unwrap();
        assert!(compact.size.height < short.size.height);
        assert!((compact.size.height - slot.size.height).abs() <= px(1.));
        page.cx
            .simulate_click(compact.center(), Modifiers::default());
        assert!(page.shows("calendar-event-popover"));
    });
}

#[gpui::test]
fn pinching_stops_at_both_limits_and_never_scrolls_past_midnight(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Phone, 390., 600., |page| {
        let scroll = page
            .app
            .read_with(page.cx, |app, _| app.calendar.time_scroll.clone());
        let at = scroll.bounds().center();
        page.pinch(at, 10.);
        let large = page.review_bounds(23).size.height;
        page.pinch(at, 1.);
        assert_eq!(page.review_bounds(23).size.height, large);
        scroll.scroll_to_bottom();
        page.app.update(page.cx, |_, cx| cx.notify());
        page.cx.run_until_parked();
        page.pinch(at, -0.99);
        let small = page.review_bounds(23).size.height;
        assert!(small < px(2. * DEFAULT_HOUR_HEIGHT));
        assert_eq!(scroll.offset().y, -scroll.max_offset().y);
        page.pinch_step(Started, at, -0.5);
        page.pinch_step(Cancelled, at, 0.);
        page.pinch_step(Moved, at, 1.);
        assert_eq!(page.review_bounds(23).size.height, small);
    });
}

#[gpui::test]
fn phone_pinch_follows_the_midpoint_and_preserves_quarter_hour_resizing(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Phone, 390., 844., |page| {
        let at = page.review_bounds(23).center();
        let shifted = at + point(px(0.), px(30.));
        page.pinch_step(Started, at, 0.);
        page.pinch_step(Moved, shifted, 1.);
        page.pinch_step(Ended, at, 0.);
        let zoomed = page.review_bounds(23);
        assert_eq!(zoomed.center(), shifted);
        assert_eq!(zoomed.size.height, px(DEFAULT_HOUR_HEIGHT * 4.));
        let edge = point(at.x, zoomed.bottom() - px(3.));
        let later = edge + point(px(0.), zoomed.size.height / 8.);
        page.hold(edge);
        page.touch(Moved, later);
        page.touch(Ended, later);
        page.receive_change();
        let event = page.review().0;
        assert_eq!(event.start_time, "10:00");
        assert_eq!(event.end_time.as_deref(), Some("12:15"));
    });
}

#[gpui::test]
fn a_pinch_leaves_saved_ink_at_its_time_and_drops_an_unfinished_stroke(cx: &mut TestAppContext) {
    Project::new().open(cx, FormFactor::Tablet, 1194., 834., |page| {
        page.click("calendar-draw");
        let line = [page.slot(22, 780, 0.3), page.slot(22, 780, 0.7)];
        page.draw(&line);
        let saved = page.strokes();
        let at = page.slot(22, 600, 0.5);
        page.touch(Started, at);
        page.touch(Moved, at + point(px(20.), px(0.)));
        page.pinch(at, 1.);
        page.touch(Cancelled, at);
        let there = page.slot(22, 780, 0.5);
        assert!(there.y > line[0].y + px(100.));
        assert_eq!(page.strokes(), saved);
        assert!(page.erases(there));
    });
}
