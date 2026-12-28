use super::{input::Command::*, *};
use crate::{route::Route, ui::library::layout_tests::open};
use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt;

#[gpui::test]
fn steam_controller_browses_the_library_and_respects_search_and_text_focus(
    cx: &mut TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let notes = temp.path().join("library/notes");
    fs::create_dir_all(&notes).unwrap();
    fs::write(notes.join("one.md"), "# One").unwrap();
    fs::write(notes.join("two.md"), "# Two").unwrap();
    let (app, cx, session) = open(cx, temp.path());
    let folder = Route::browse("notes", vec![]);
    cx.update(|window, cx| {
        window.activate_window();
        cx.set_reduce_motion(true);
        app.update(cx, |app, cx| {
            app.navigate(folder.clone(), cx);
            app.focus_shell(window, cx);
        });
        window.render_frame(cx);
    });
    cx.run_until_parked();
    let press = |cx: &mut VisualTestContext, command| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.controller_command(command, window, cx));
            window.render_frame(cx);
        });
        cx.run_until_parked();
    };
    // As with the arrow keys, the first press picks the first entry.
    press(cx, Right);
    assert_eq!(app.read_with(cx, |app, _| app.library_selection), Some(0));
    press(cx, Right);
    let selected = app.read_with(cx, |app, cx| {
        assert_eq!(app.library_selection, Some(1));
        app.selected_library_route(cx).unwrap()
    });
    press(cx, Open);
    assert_eq!(app.read_with(cx, |app, _| app.route.clone()), selected);
    press(cx, Back);
    assert_eq!(app.read_with(cx, |app, _| app.route.clone()), folder);
    press(cx, Search);
    press(cx, NextApp);
    app.read_with(cx, |app, _| {
        assert!(app.search_palette.is_some());
        assert_eq!(app.route, folder);
    });
    press(cx, Back);
    assert!(app.read_with(cx, |app, _| app.search_palette.is_none()));
    cx.simulate_keystrokes("cmd-f");
    cx.run_until_parked();
    press(cx, Open);
    press(cx, NextApp);
    assert_eq!(app.read_with(cx, |app, _| app.route.clone()), folder);
    press(cx, Back);
    press(cx, NextApp);
    assert_eq!(
        app.read_with(cx, |app, _| app.route.clone()),
        Route::RelationshipGraph
    );
    press(cx, NextApp);
    assert_eq!(app.read_with(cx, |app, _| app.route.clone()), Route::Tasks);
    press(
        cx,
        Pointer {
            dx: 0.,
            dy: 0.,
            click: false,
        },
    );
    let cursor = cx.debug_bounds("controller-cursor").unwrap().center();
    let target = cx.debug_bounds("top-bar-search").unwrap().center();
    press(
        cx,
        Pointer {
            dx: (target.x - cursor.x).into(),
            dy: (target.y - cursor.y).into(),
            click: false,
        },
    );
    assert_eq!(
        cx.debug_bounds("controller-cursor").unwrap().center(),
        target
    );
    press(
        cx,
        Pointer {
            dx: 0.,
            dy: 0.,
            click: true,
        },
    );
    assert!(app.read_with(cx, |app, _| app.search_palette.is_some()));
    press(cx, Back);
    assert!(cx.debug_bounds("controller-cursor").is_none());
    session.shutdown();
}

#[test]
fn steam_controller_input_requires_a_saved_opt_in() {
    let root = tempfile::tempdir().unwrap();
    assert!(!Controller::new(root.path()).enabled);
    for (saved, enabled) in [("true", true), ("false", false), ("corrupt", false)] {
        fs::write(root.path().join(PREFERENCE), saved).unwrap();
        assert_eq!(Controller::new(root.path()).enabled, enabled);
    }
}
