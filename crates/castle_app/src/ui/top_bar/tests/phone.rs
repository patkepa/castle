use super::*;
use crate::ui::phone::PhoneTab;
use gpui::{BackGestureEvent, BackGesturePhase, point};
use gpui_kit::test::TestQueryExt;

fn press(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn phone_search_opens_the_keyboard_selection_and_returns_to_the_same_list(cx: &mut TestAppContext) {
    let (app, cx, fixture) = open_layout(cx, FormFactor::Phone, |library| {
        fs::write(library.join("notes/trip_home.md"), "# Trip home\n").unwrap();
    });
    cx.simulate_resize(size(px(390.), px(844.)));
    cx.simulate_accessibility_activation();
    draw_frames(cx, 3);
    press(cx, "phone-project-search");
    cx.simulate_input("Trip");
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    draw_frames(cx, 3);
    assert!(cx.debug_bounds("phone-screen-title").is_none());
    let highlighted =
        |cx: &mut VisualTestContext| cx.update(|window, _| crate::ui::brick::tests::white(window));
    let first = highlighted(cx);
    assert_eq!(first.len(), 1);
    cx.simulate_keystrokes("down");
    draw_frames(cx, 3);
    let second = highlighted(cx);
    assert_eq!(second.len(), 1);
    assert!(second[0].top() > first[0].top(), "{first:?} -> {second:?}");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw_frames(cx, 3);
    let route = app.read_with(cx, |app, _| app.route.clone());
    assert!(route.is_note(), "{route:?}");
    assert!(app.read_with(cx, |a, _| a.returning_to_results()));
    assert!(cx.debug_bounds("phone-screen-title").is_some());
    cx.update(|window, _| {
        assert_eq!(
            window.find("phone-top-bar-back").label(),
            Some("Back to Results")
        );
    });
    // A save and the following index refresh can both arrive while
    // the note is open. Neither should reset the highlighted match.
    app.update(cx, |a, cx| {
        a.refresh_phone_results(cx);
        a.refresh_phone_results(cx);
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    for (phase, progress) in [
        (BackGesturePhase::Started, 0.),
        (BackGesturePhase::Progressed, 0.3),
        (BackGesturePhase::Cancelled, 0.3),
    ] {
        cx.simulate_event(BackGestureEvent {
            start_position: point(px(3.), px(295.)),
            phase,
            progress,
        });
        cx.run_until_parked();
    }
    assert_eq!(app.read_with(cx, |a, _| a.route.clone()), route);
    press(cx, "phone-top-bar-back");
    draw_frames(cx, 3);
    assert_eq!(
        app.read_with(cx, |a, _| a.phone.as_ref().unwrap().active),
        PhoneTab::Search
    );
    assert_eq!(highlighted(cx), second);
    cx.update(|window, cx| {
        assert!(app.read(cx).shell_focus.is_focused(window));
        assert_eq!(
            window.find("phone-top-bar-back").label(),
            Some("Back to Todo")
        );
    });
    press(cx, "phone-top-bar-back");
    assert!(app.read_with(cx, |a, _| a.route.is_tasks()));
    fixture.session.shutdown();
}

#[gpui::test]
fn phone_browsing_actions_and_selected_day_are_reachable_at_narrow_widths(cx: &mut TestAppContext) {
    let (app, cx, fixture) = open_layout(cx, FormFactor::Phone, |_| {});
    for width in [320., 390., 430.] {
        cx.simulate_resize(size(px(width), px(640.)));
        for (tab, id) in [
            (PhoneTab::Todo, "phone-new-task"),
            (PhoneTab::Calendar, "phone-new-event"),
            (PhoneTab::Documents, "phone-new-note"),
            (PhoneTab::People, "phone-new-person"),
        ] {
            app.update(cx, |app, cx| app.select_phone_tab(tab, cx));
            draw_frames(cx, 3);
            assert!(cx.debug_bounds("phone-screen-title").is_none());
            assert_eq!(
                cx.debug_bounds("phone-top-bar").unwrap().size.height,
                px(44.)
            );
            cx.update(|window, _| {
                assert!(window.try_find("phone-top-bar-menu").is_none());
                assert!(window.try_find("phone-top-bar-back").is_none());
                let tabs = window.find(("phone-tab", 0usize)).bounds();
                assert_eq!(tabs.size.height, px(44.));
                let search = window.find("phone-project-search").bounds();
                let create = window.find(id).bounds();
                assert!(search.right() <= create.left());
                for bounds in [search, create] {
                    assert!(
                        bounds.left() >= px(0.) && bounds.right() <= px(width),
                        "{bounds:?}"
                    );
                    assert!(bounds.size.width >= px(44.) && bounds.size.height >= px(44.));
                    assert!(bounds.bottom() < tabs.top());
                }
                let controls: &[&str] = match tab {
                    PhoneTab::Todo => &[
                        "phone-task-group",
                        "phone-task-search",
                        "phone-task-options",
                    ],
                    PhoneTab::Calendar => &[
                        "calendar-previous",
                        "calendar-next",
                        "calendar-today",
                        "calendar-connections",
                        "phone-calendar-actions",
                    ],
                    PhoneTab::People => &["phone-people-contacts", "phone-people-graph"],
                    _ => &[],
                };
                let mut right = px(0.);
                for &control in controls {
                    let bounds = window.find(control).bounds();
                    assert_eq!(bounds.top(), px(crate::ui::brick::GAP), "{control}");
                    assert!(
                        bounds.left() >= right && bounds.right() <= px(width),
                        "{control}: {bounds:?}"
                    );
                    assert!(
                        bounds.size.width >= px(44.) && bounds.size.height >= px(44.),
                        "{control}: {bounds:?}"
                    );
                    right = bounds.right();
                }
                if tab == PhoneTab::Calendar {
                    assert_eq!(crate::ui::brick::tests::white(window).len(), 1);
                }
            });
        }
    }
    fixture.session.shutdown();
}

#[gpui::test]
fn bottom_buttons_keep_accessible_names_and_only_show_labels_in_edit(cx: &mut TestAppContext) {
    let (_, cx, fixture) = open_layout(cx, FormFactor::Phone, |_| {});
    cx.simulate_resize(size(px(320.), px(568.)));
    cx.simulate_accessibility_activation();
    let check = |cx: &mut VisualTestContext, editing: bool| {
        draw_frames(cx, 3);
        for label in [
            "phone-tab-label-Todo",
            "phone-tab-label-Calendar",
            "phone-tab-label-Documents",
            "phone-tab-label-People",
            "phone-tab-label-More",
            "phone-project-search-label",
            "phone-new-task-label",
        ] {
            assert_eq!(cx.debug_bounds(label).is_some(), editing, "{label}");
        }
        cx.update(|window, _| {
            let more = window.find_by_label("More");
            assert_eq!(
                window.find(("phone-tab", 2usize)).label(),
                Some("Documents")
            );
            assert_eq!(
                window.find("phone-project-search").label(),
                Some("Search project")
            );
            assert_eq!(window.find("phone-new-task").label(), Some("New task"));
            assert_eq!(
                more.bounds().size.height,
                px(if editing { 58. } else { 44. })
            );
            if editing {
                let done = window.find("phone-more-done").bounds();
                assert!(
                    done.top() >= px(0.)
                        && done.bottom() < window.find("phone-new-task").bounds().top()
                );
            }
        });
    };
    check(cx, false);
    let more = cx.update(|window, _| window.find_by_label("More").bounds().center());
    cx.simulate_click(more, Modifiers::default());
    check(cx, false);
    press(cx, "phone-more-edit");
    check(cx, true);
    press(cx, "phone-more-done");
    check(cx, false);
    fixture.session.shutdown();
}

#[gpui::test]
fn short_phone_pages_yield_at_both_ends_without_moving_the_bars(cx: &mut TestAppContext) {
    use gpui::{TouchEvent, TouchId, TouchPhase};
    let (app, cx, fixture) = open_layout(cx, FormFactor::Phone, |_| {});
    cx.simulate_resize(size(px(390.), px(844.)));
    let drag = |cx: &mut VisualTestContext, phase, y| {
        cx.simulate_event(TouchEvent {
            id: TouchId(1),
            position: point(px(150.), px(y)),
            phase,
            ..Default::default()
        });
        draw_frames(cx, 1);
    };
    for (tab, selector) in [
        (PhoneTab::Documents, "library-page"),
        (PhoneTab::People, "phone-people-list"),
        (PhoneTab::Search, "phone-search-results"),
        (PhoneTab::Settings, "phone-motion"),
    ] {
        app.update(cx, |app, cx| app.select_phone_tab(tab, cx));
        draw_frames(cx, 3);
        let rest = cx.debug_bounds(selector).unwrap();
        let header = cx.debug_bounds("phone-top-bar");
        let tabs = cx.update(|window, _| window.find(("phone-tab", 0usize)).bounds());
        for dy in [72., -72.] {
            drag(cx, TouchPhase::Started, 300.);
            drag(cx, TouchPhase::Moved, 300. + dy);
            let shift = f32::from(cx.debug_bounds(selector).unwrap().top() - rest.top()) / dy;
            assert!(
                (0.2..0.65).contains(&shift),
                "{tab:?} moved {shift} for {dy}"
            );
            assert_eq!(cx.debug_bounds("phone-top-bar"), header);
            cx.update(|window, _| assert_eq!(window.find(("phone-tab", 0usize)).bounds(), tabs));
            drag(cx, TouchPhase::Cancelled, 300. + dy);
            // The test window has Reduce Motion enabled.
            assert_eq!(cx.debug_bounds(selector).unwrap(), rest);
        }
    }
    fixture.session.shutdown();
}

#[gpui::test]
fn a_long_folder_only_stretches_at_the_edge_and_only_for_touch(cx: &mut TestAppContext) {
    use gpui::{ScrollDelta, ScrollEvent, ScrollSource, TouchPhase};
    let (app, cx, fixture) = open_layout(cx, FormFactor::Phone, |library| {
        for index in 0..30 {
            fs::write(
                library.join(format!("notes/n{index}.md")),
                format!("# Note {index}\n"),
            )
            .unwrap();
        }
    });
    cx.simulate_resize(size(px(390.), px(844.)));
    app.update(cx, |a, cx| a.navigate(Route::browse("notes", vec![]), cx));
    draw_frames(cx, 3);
    let handle = app.read_with(cx, |a, _| a.library_scroll.0.borrow().base_handle.clone());
    let rest = cx.debug_bounds("library-page").unwrap();
    let scroll = |cx: &mut VisualTestContext, source, touch_phase, dy| {
        cx.simulate_event(ScrollEvent {
            position: point(px(150.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            touch_phase,
            source,
            ..Default::default()
        });
        draw_frames(cx, 1);
        cx.debug_bounds("library-page").unwrap()
    };
    assert_eq!(
        scroll(cx, ScrollSource::Touch, TouchPhase::Started, -90.),
        rest
    );
    assert!(handle.offset().y < px(0.) && handle.offset().y > -handle.max_offset().y);
    scroll(cx, ScrollSource::Touch, TouchPhase::Ended, 0.);
    handle.set_offset(point(px(0.), -handle.max_offset().y));
    cx.update(|window, _| window.refresh());
    draw_frames(cx, 2);
    assert_eq!(
        scroll(cx, ScrollSource::Pointer, TouchPhase::Moved, -80.),
        rest
    );
    let pulled = scroll(cx, ScrollSource::Touch, TouchPhase::Started, -80.);
    assert!(pulled.top() < rest.top() && pulled.top() > rest.top() - px(80.));
    assert_eq!(handle.offset().y, -handle.max_offset().y);
    assert_eq!(scroll(cx, ScrollSource::Touch, TouchPhase::Ended, 0.), rest);
    fixture.session.shutdown();
}

#[gpui::test]
fn project_search_dismisses_the_keyboard_even_when_pulling_past_the_top(cx: &mut TestAppContext) {
    let (app, cx, fixture) = open_layout(cx, FormFactor::Phone, |_| {});
    cx.simulate_resize(size(px(390.), px(844.)));
    press(cx, "phone-project-search");
    draw_frames(cx, 2);
    let start = cx.debug_bounds("phone-search-results").unwrap().top();
    cx.update(|window, cx| assert!(!app.read(cx).shell_focus.is_focused(window)));
    for (phase, dy) in [
        (gpui::TouchPhase::Started, 70.),
        (gpui::TouchPhase::Ended, 0.),
    ] {
        cx.simulate_event(gpui::ScrollEvent {
            position: point(px(120.), px(200.)),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(dy))),
            touch_phase: phase,
            source: gpui::ScrollSource::Touch,
            ..Default::default()
        });
        draw_frames(cx, 2);
        let top = cx.debug_bounds("phone-search-results").unwrap().top();
        if dy > 0. {
            assert!(top > start);
        } else {
            assert_eq!(top, start);
        }
        cx.update(|window, cx| assert!(app.read(cx).shell_focus.is_focused(window)));
    }
    fixture.session.shutdown();
}

#[gpui::test]
fn phone_motion_and_tab_order_are_available_without_dragging(cx: &mut TestAppContext) {
    let (app, cx, fixture) = open_layout(cx, FormFactor::Phone, |_| {});
    cx.simulate_resize(size(px(390.), px(844.)));
    app.update(cx, |a, cx| a.select_phone_tab(PhoneTab::Settings, cx));
    draw_frames(cx, 3);
    click(cx, "phone-motion");
    draw_frames(cx, 3);
    assert!(cx.debug_bounds("glitch-Low").is_some());
    click(cx, "phone-motion");
    click(cx, "settings-arrange-tabs");
    draw_frames(cx, 3);
    cx.update(|window, cx| window.click(("Move earlier", 1usize), cx));
    app.read_with(cx, |a, _| {
        let p = a.phone.as_ref().unwrap();
        assert_eq!(p.active, PhoneTab::Settings);
        assert_eq!(p.order[0], PhoneTab::Calendar);
    });
    fixture.session.shutdown();
}

#[gpui::test]
#[ignore = "release-mode phone Documents scrolling timing probe"]
fn phone_library_scroll_draw_times(cx: &mut TestAppContext) {
    let (app, cx, fixture) = open_layout(cx, FormFactor::Phone, |library| {
        for index in 1..5000 {
            fs::write(
                library.join(format!("notes/trip_{index}.md")),
                format!("# Trip {index}\n\nTravel plans for the next stop.\n"),
            )
            .unwrap();
        }
    });
    cx.simulate_resize(size(px(390.), px(844.)));
    app.update(cx, |a, cx| a.navigate(Route::browse("notes", vec![]), cx));
    draw_frames(cx, 3);
    let mut times = Vec::new();
    for frame in 0..110 {
        let start = std::time::Instant::now();
        cx.simulate_event(gpui::ScrollEvent {
            position: point(px(180.), px(440.)),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-60.))),
            ..Default::default()
        });
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        if frame >= 10 {
            times.push(start.elapsed().as_micros());
        }
    }
    app.read_with(cx, |a, _| {
        assert_eq!(a.route, Route::browse("notes", vec![]));
        assert!(a.library_scroll.0.borrow().base_handle.offset().y < px(0.));
    });
    times.sort_unstable();
    println!("DOCUMENTS_BENCH p95={} max={} us", times[94], times[99]);
    fixture.session.shutdown();
}
