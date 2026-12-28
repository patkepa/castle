use super::*;
use crate::ui::phone::PhoneTab;
use gpui::{BackGestureEvent, BackGesturePhase, point};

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
    draw_frames(cx, 3);
    press(cx, "phone-project-search");
    cx.simulate_input("Trip");
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    draw_frames(cx, 3);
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
    cx.update(|window, cx| assert!(app.read(cx).shell_focus.is_focused(window)));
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
            cx.update(|window, _| {
                let search = window.find("phone-project-search").bounds();
                let create = window.find(id).bounds();
                assert!(search.right() <= create.left());
                for bounds in [search, create] {
                    assert!(
                        bounds.left() >= px(0.) && bounds.right() <= px(width),
                        "{bounds:?}"
                    );
                    assert!(bounds.size.width >= px(44.) && bounds.size.height >= px(44.));
                    assert!(bounds.bottom() <= px(640. - 58.));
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
