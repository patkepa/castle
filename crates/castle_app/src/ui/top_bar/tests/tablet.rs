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
    assert_eq!(panel.left(), px(GAP));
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
fn sync_is_reachable_from_the_project_icon_in_split_view(cx: &mut TestAppContext) {
    let (app, cx, fixture) = open_layout(cx, FormFactor::Tablet, |_| {});
    cx.simulate_resize(size(px(320.), px(800.)));
    app.update(cx, |app, cx| {
        app.project_cloud.simulate_offline(true);
        cx.notify();
    });
    click(cx, "castle-settings");
    let row = cx.debug_bounds("view-cloud").unwrap();
    assert!(row.left() >= px(0.) && row.right() <= px(320.));
    assert_eq!(row.size.height, px(44.));
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("view-cloud").description(),
            Some("Offline · saved on device")
        );
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("live-peers").is_none());
    fixture.session.shutdown();
}

#[gpui::test]
fn tablet_toolbar_keeps_search_and_sidebar_reachable_at_narrow_widths(cx: &mut TestAppContext) {
    let (_, cx, fixture) = open_layout(cx, FormFactor::Tablet, |_| {});
    for width in [
        320., 375., 452., 500., 700., 799., 800., 801., 820., 1024., 1366.,
    ] {
        cx.simulate_resize(size(px(width), px(900.)));
        draw_frames(cx, 2);
        let button = |cx: &mut VisualTestContext, id| cx.debug_bounds(id).unwrap();
        let sidebar = button(cx, "sidebar-toggle");
        let search = button(cx, "top-bar-search");
        assert_eq!(sidebar.size, size(px(44.), px(44.)));
        assert!(search.size.width >= px(44.) && search.size.height == px(44.));
        assert!(sidebar.right() <= search.left());
        assert!(search.right() <= px(width), "{width} {search:?}");
        if width >= 452. {
            assert!(button(cx, "app-canvas").right() <= search.left(), "{width}");
        }
    }
    fixture.session.shutdown();
}

#[gpui::test]
fn three_finger_swipe_moves_the_workspace_and_springs_back_on_cancel(cx: &mut TestAppContext) {
    let (app, cx, fixture) = open_layout(cx, FormFactor::Tablet, |_| {});
    click(cx, "app-tasks");
    cx.update(|_, cx| cx.set_reduce_motion(false));
    cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Default::default());
    draw_frames(cx, 24);
    let tabs = cx.debug_bounds("app-tasks").unwrap();
    let sidebar = |cx: &mut VisualTestContext| cx.debug_bounds("castle-sidebar").unwrap();
    let home = sidebar(cx);
    let swipe = |cx: &mut VisualTestContext, phase, dx| {
        app.update_in(cx, |a, window, cx| {
            a.swipe_workspace(phase, dx, 0., window, cx)
        });
        draw_frames(cx, 1);
    };
    swipe(cx, TouchPhase::Started, -14.);
    swipe(cx, TouchPhase::Moved, -150.);
    assert!(app.read_with(cx, |a, _| a.route.is_tasks()));
    assert_eq!(cx.debug_bounds("app-tasks").unwrap(), tabs);
    let dragged = sidebar(cx);
    assert_eq!(dragged.size, home.size);
    assert!(dragged.left() < home.left() - px(100.));
    let peek = cx.debug_bounds("app-swipe-preview").unwrap();
    assert!((peek.right() - px(1240.)).abs() <= px(1.));
    swipe(cx, TouchPhase::Cancelled, -150.);
    draw_frames(cx, 4);
    assert!(sidebar(cx).left() > dragged.left() && sidebar(cx).left() < home.left());
    draw_frames(cx, 24);
    assert_eq!(sidebar(cx), home);
    assert!(cx.debug_bounds("app-swipe-preview").is_none());
    assert!(app.read_with(cx, |a, _| a.route.is_tasks()));

    swipe(cx, TouchPhase::Started, -14.);
    swipe(cx, TouchPhase::Ended, -150.);
    assert!(app.read_with(cx, |a, _| matches!(a.route, Route::Calendar { .. })));
    assert!(sidebar(cx).left() > home.left());
    draw_frames(cx, 32);
    assert_eq!(sidebar(cx).left(), home.left());
    assert!(cx.debug_bounds("app-swipe-preview").is_none());
    fixture.session.shutdown();
}

#[gpui::test]
fn three_finger_swipe_respects_motion_preferences_and_shell_navigation(cx: &mut TestAppContext) {
    let (app, cx, fixture) = open_layout(cx, FormFactor::Tablet, |_| {});
    click(cx, "app-library");
    let swipe = |cx: &mut VisualTestContext, dx, speed| {
        app.update_in(cx, |a, window, cx| {
            a.swipe_workspace(TouchPhase::Started, dx, 0., window, cx);
        });
        draw_frames(cx, 1);
        assert!(cx.debug_bounds("app-swipe-preview").is_none());
        app.update_in(cx, |a, window, cx| {
            a.swipe_workspace(TouchPhase::Ended, dx, speed, window, cx);
        });
        draw_frames(cx, 1);
    };
    swipe(cx, 40., 100.);
    swipe(cx, 160., -500.);
    assert!(app.read_with(cx, |a, _| a.route.is_library()));
    swipe(cx, 40., 850.);
    assert!(app.read_with(cx, |a, _| a.route == Route::Code));
    swipe(cx, -140., 0.);
    assert!(app.read_with(cx, |a, _| a.route.is_library()));
    click(cx, "top-bar-search");
    assert!(!app.read_with(cx, |a, _| a.can_swipe_apps()));
    swipe(cx, -260., -1200.);
    assert!(app.read_with(cx, |a, _| a.route.is_library()));
    fixture.session.shutdown();
}

#[gpui::test]
fn tablet_sidebar_returns_keyboard_focus_and_retains_the_document_across_the_breakpoint(
    cx: &mut TestAppContext,
) {
    let (app, cx, fixture) = open_layout(cx, FormFactor::Tablet, |_| {});
    let route = Route::Note("notes/trip".into());
    app.update(cx, |a, cx| a.navigate(route.clone(), cx));
    for width in [801., 800., 799.] {
        cx.simulate_resize(size(px(width), px(900.)));
        draw_frames(cx, 3);
        app.read_with(cx, |a, _| {
            assert_eq!(a.route, route);
            assert_eq!(a.view_settings.narrow, width < 800.);
            assert!(a.phone.is_none());
        });
    }
    cx.update(|window, cx| app.update(cx, |a, cx| a.focus_shell(window, cx)));
    click(cx, "sidebar-toggle");
    draw_frames(cx, 3);
    assert!(cx.debug_bounds("sidebar-backdrop").is_some());
    cx.simulate_click(point(px(655.), px(375.)), Default::default());
    draw_frames(cx, 3);
    cx.update(|window, cx| {
        let a = app.read(cx);
        assert_eq!(a.route, route);
        assert!(a.shell_focus.is_focused(window));
        assert!(!a.sidebar_visible());
    });
    cx.simulate_resize(size(px(800.), px(900.)));
    draw_frames(cx, 3);
    assert!(cx.debug_bounds("sidebar-backdrop").is_none());
    assert_eq!(app.read_with(cx, |a, _| a.route.clone()), route);
    fixture.session.shutdown();
}
