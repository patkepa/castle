use super::*;
use gpui::{
    BackGestureEvent, BackGesturePhase, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, point,
};

#[gpui::test]
fn tablet_targets_lift_return_to_rest_and_respect_reduced_motion(cx: &mut TestAppContext) {
    let (_, cx, fixture) = open_layout(cx, FormFactor::Tablet, |_| {});
    cx.update(|_, cx| cx.set_reduce_motion(false));
    draw_frames(cx, 2);
    let bounds = |cx: &mut VisualTestContext| cx.debug_bounds("app-tasks").unwrap();
    let rest = bounds(cx);
    assert_eq!(rest.size.height, px(44.));
    let next = cx.debug_bounds("app-calendar").unwrap();
    cx.simulate_mouse_move(rest.center(), None, Default::default());
    draw_frames(cx, 18);
    assert!(
        bounds(cx).top() < rest.top(),
        "{rest:?} -> {:?}",
        bounds(cx)
    );
    assert_eq!(cx.debug_bounds("app-calendar").unwrap(), next);
    cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Default::default());
    draw_frames(cx, 22);
    assert_eq!(bounds(cx), rest);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_mouse_move(rest.center(), None, Default::default());
    draw_frames(cx, 3);
    assert_eq!(bounds(cx), rest);
    click(cx, "app-tasks");
    assert!(cx.debug_bounds("new-task").is_some());
    fixture.session.shutdown();
}

#[gpui::test]
fn tablet_swipes_switch_apps_and_drive_the_sidebar_in_split_view(cx: &mut TestAppContext) {
    let (app, cx, fixture) = open_layout(cx, FormFactor::Tablet, |_| {});
    click(cx, "app-tasks");
    let tabs = cx.debug_bounds("app-tasks").unwrap().center();
    let swipe = |cx: &mut VisualTestContext, position, source, phase, dx| {
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(dx), px(0.))),
            touch_phase: phase,
            source,
            ..Default::default()
        });
        cx.run_until_parked();
    };
    for (source, end) in [
        (ScrollSource::Pointer, TouchPhase::Ended),
        (ScrollSource::Touch, TouchPhase::Cancelled),
        (ScrollSource::Touch, TouchPhase::Ended),
    ] {
        assert!(app.read_with(cx, |a, _| a.route.is_tasks()));
        swipe(cx, tabs, source, TouchPhase::Started, -67.);
        swipe(cx, tabs, source, end, 0.);
    }
    assert!(app.read_with(cx, |a, _| matches!(a.route, Route::Calendar { .. })));
    let period = app.read_with(cx, |a, _| a.calendar.period());
    let grid = point(px(560.), px(360.));
    swipe(cx, grid, ScrollSource::Touch, TouchPhase::Started, -74.);
    swipe(cx, grid, ScrollSource::Touch, TouchPhase::Ended, 0.);
    assert!(app.read_with(cx, |a, _| a.calendar.period() != period));
    swipe(cx, grid, ScrollSource::Touch, TouchPhase::Started, 80.);
    swipe(cx, grid, ScrollSource::Touch, TouchPhase::Ended, 0.);
    assert!(app.read_with(cx, |a, _| a.calendar.period() == period));
    let edge = |cx: &mut VisualTestContext, phase, progress| {
        cx.simulate_event(BackGestureEvent {
            start_position: point(px(10.), px(332.)),
            phase,
            progress,
        });
        cx.run_until_parked();
    };
    edge(cx, BackGesturePhase::Started, 0.);
    edge(cx, BackGesturePhase::Committed, 0.6);
    assert!(app.read_with(cx, |a, _| a.route.is_tasks()));
    cx.simulate_resize(size(px(700.), px(900.)));
    cx.update(|_, cx| cx.set_reduce_motion(false));
    draw_frames(cx, 2);
    assert!(cx.debug_bounds("castle-sidebar").is_none());
    edge(cx, BackGesturePhase::Started, 0.);
    edge(cx, BackGesturePhase::Progressed, 0.15);
    draw_frames(cx, 1);
    let partial = cx.debug_bounds("castle-sidebar").unwrap().right();
    assert!(partial > px(0.) && partial < px(240.));
    edge(cx, BackGesturePhase::Cancelled, 0.);
    draw_frames(cx, 32);
    assert!(cx.debug_bounds("castle-sidebar").is_none());
    edge(cx, BackGesturePhase::Started, 0.);
    edge(cx, BackGesturePhase::Progressed, 0.22);
    edge(cx, BackGesturePhase::Committed, 0.6);
    draw_frames(cx, 32);
    let panel = cx.debug_bounds("castle-sidebar").unwrap();
    assert_eq!(panel.left(), px(0.));
    swipe(
        cx,
        panel.center(),
        ScrollSource::Touch,
        TouchPhase::Started,
        -155.,
    );
    draw_frames(cx, 2);
    assert!(cx.debug_bounds("castle-sidebar").unwrap().right() < panel.center().x);
    swipe(
        cx,
        panel.center(),
        ScrollSource::Touch,
        TouchPhase::Ended,
        0.,
    );
    draw_frames(cx, 32);
    assert!(cx.debug_bounds("castle-sidebar").is_none());
    fixture.session.shutdown();
}

#[gpui::test]
fn tablet_toolbar_keeps_search_and_sidebar_reachable_at_narrow_widths(cx: &mut TestAppContext) {
    let (_, cx, fixture) = open_layout(cx, FormFactor::Tablet, |_| {});
    for width in [320., 375., 500., 700., 820., 1024., 1366.] {
        cx.simulate_resize(size(px(width), px(900.)));
        draw_frames(cx, 2);
        let button = |cx: &mut VisualTestContext, id| cx.debug_bounds(id).unwrap();
        let sidebar = button(cx, "sidebar-toggle");
        let chat = button(cx, "top-bar-chat");
        let search = button(cx, "top-bar-search");
        assert_eq!(sidebar.size, size(px(44.), px(44.)));
        assert_eq!(search.size, size(px(44.), px(44.)));
        assert!(sidebar.right() <= chat.left() && chat.right() <= search.left());
        assert!(search.right() <= px(width), "{width} {search:?}");
        if width >= 500. {
            assert!(button(cx, "app-canvas").right() <= chat.left(), "{width}");
        }
    }
    fixture.session.shutdown();
}
