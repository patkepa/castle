//! Renaming a board from its title.

use super::*;
use crate::ui::{document_tabs::Document, top_bar::tests::drag_into_tabs};
use gpui::{MouseDownEvent, MouseUpEvent};

fn double_click(cx: &mut gpui::VisualTestContext, selector: &'static str) {
    cx.run_until_parked();
    let position = cx.debug_bounds(selector).unwrap().center();
    for click_count in 1..=2 {
        cx.simulate_event(MouseDownEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count,
        });
    }
    cx.run_until_parked();
}

fn open_board(app: &Entity<CastleApp>, cx: &mut gpui::VisualTestContext, path: &str) {
    app.update(cx, |app, cx| app.open_managed_canvas(path.into(), cx));
    cx.run_until_parked();
    assert_eq!(open_path(app, cx), path);
}

fn open_path(app: &Entity<CastleApp>, cx: &gpui::VisualTestContext) -> String {
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        active.document.file.relative_path.clone()
    })
}

fn paths(client: &castle_runtime::LibraryClient) -> Vec<String> {
    let files = client.list_canvases().unwrap().into_iter();
    files.map(|file| file.relative_path).collect()
}

fn add_card(app: &Entity<CastleApp>, cx: &mut gpui::VisualTestContext, text: &str) {
    app.update(cx, |app, cx| {
        let active = app.canvas.active.as_mut().unwrap();
        let mut node = CanvasNode {
            id: active.unique_id("card"),
            kind: CanvasNodeKind::Text,
            x: 0,
            y: 0,
            width: 200,
            height: 100,
            properties: Default::default(),
        };
        node.set_text("text", text);
        active.document.data.nodes.push(node);
        app.change_canvas(cx);
    });
}

#[gpui::test]
fn double_clicking_the_board_title_renames_its_file(cx: &mut TestAppContext) {
    let (app, cx, (_dir, session), events) = task_canvas_window(cx);
    let client = session.client();
    client.create_canvas("Roadmap".into()).unwrap();
    open_board(&app, cx, "roadmap.canvas");
    drag_into_tabs(cx, "board-toolbar");
    app.update(cx, |app, _| {
        let mut preferences = app.library_state.preferences().clone();
        preferences.last_opened_canvas = "roadmap.canvas".into();
        app.library_state
            .apply(RuntimeEvent::ViewPreferencesChanged {
                epoch: session.epoch(),
                preferences: Ok(preferences),
            });
    });
    while events.try_recv().is_ok() {}
    // An edit that is not saved yet goes to disk under the old name first.
    add_card(&app, cx, "Before");

    double_click(cx, "canvas-board-title");
    assert!(cx.debug_bounds("canvas-title-editor").is_some());
    // The old title is selected. V, T and K are shortcuts of the board.
    cx.simulate_input("Q3 OKRs vtk");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    let new = "Q3 OKRs vtk.canvas";
    assert!(cx.debug_bounds("canvas-title-editor").is_none());
    assert_eq!(open_path(&app, cx), new);
    assert_eq!(paths(&client), [new]);
    app.read_with(cx, |app, cx| {
        assert!(app.canvas.error.is_none(), "{:?}", app.canvas.error);
        assert_eq!(app.canvas.files.len(), 1);
        assert_eq!(app.canvas.files[0].relative_path, new);
        assert!(app.canvas.active.as_ref().unwrap().tool.is_none());
        assert_eq!(app.selected_document_tab(), Some(0));
        let tab = Document::Canvas(app.current_board().unwrap());
        assert_eq!(tab.label(app, cx).1, "Q3 OKRs vtk");
    });
    let remembered = loop {
        let event = events.recv_timeout(Duration::from_secs(30)).unwrap();
        if let RuntimeEvent::ViewPreferencesChanged { preferences, .. } = event {
            break preferences.unwrap().last_opened_canvas;
        }
    };
    assert_eq!(remembered, new);

    // Later edits reach the renamed file, and the board has the keyboard.
    add_card(&app, cx, "After");
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let saved = client.open_canvas(new.into()).unwrap().data.nodes;
    let texts = saved.iter().map(|node| node.text("text").unwrap());
    assert_eq!(texts.collect::<Vec<_>>(), ["Before", "After"]);
    cx.simulate_keystrokes("t");
    app.read_with(cx, |app, _| {
        assert!(app.canvas.active.as_ref().unwrap().tool.is_some())
    });
}

#[gpui::test]
fn a_board_title_is_kept_unless_a_usable_one_is_typed(cx: &mut TestAppContext) {
    let (app, cx, (_dir, session), _events) = task_canvas_window(cx);
    let client = session.client();
    client.create_canvas("Taken".into()).unwrap();
    client.create_canvas("Field visits".into()).unwrap();
    app.update(cx, |app, cx| app.refresh_canvas_catalog(cx));
    cx.run_until_parked();
    open_board(&app, cx, "field_visits.canvas");
    let names = ["field_visits.canvas", "taken.canvas"];
    let editing = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        cx.debug_bounds("canvas-title-editor").is_some()
    };

    let title = cx.debug_bounds("canvas-board-title").unwrap().center();
    cx.simulate_click(title, Modifiers::default());
    assert!(!editing(cx));
    for keys in ["enter", "x escape", "backspace enter"] {
        double_click(cx, "canvas-board-title");
        assert!(editing(cx));
        cx.simulate_keystrokes(keys);
        assert!(!editing(cx), "{keys}");
        assert_eq!(paths(&client), names, "{keys}");
    }

    // A name that can't be used can be corrected in place.
    double_click(cx, "canvas-board-title");
    for name in ["TAKEN", "a/b"] {
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input(name);
        assert!(cx.debug_bounds("canvas-title-error").is_none());
        cx.simulate_keystrokes("enter");
        assert!(editing(cx));
        assert!(cx.debug_bounds("canvas-title-error").is_some(), "{name}");
    }
    // Pressing the board leaves the title, and says why it was not used.
    let board = cx.debug_bounds("canvas-scroll").unwrap().center();
    cx.simulate_click(board, Modifiers::default());
    assert!(!editing(cx));
    assert!(app.read_with(cx, |app, _| app.canvas.error.is_some()));
    assert_eq!(paths(&client), names);

    double_click(cx, "canvas-board-title");
    cx.simulate_input("Field Visits");
    let board = cx.debug_bounds("canvas-scroll").unwrap().center();
    cx.simulate_click(board, Modifiers::default());
    assert!(!editing(cx));
    assert_eq!(paths(&client), ["Field Visits.canvas", "taken.canvas"]);
    assert!(app.read_with(cx, |app, _| app.canvas.error.is_none()));
}

#[gpui::test]
fn opening_another_board_waits_for_the_typed_title(cx: &mut TestAppContext) {
    let (app, cx, (_dir, session), _events) = task_canvas_window(cx);
    let client = session.client();
    client.create_canvas("One".into()).unwrap();
    client.create_canvas("Two".into()).unwrap();
    open_board(&app, cx, "one.canvas");
    add_card(&app, cx, "Kept");
    double_click(cx, "canvas-board-title");
    cx.simulate_input("First");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.leave_canvas_rename(window, cx);
            app.open_managed_canvas("two.canvas".into(), cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(open_path(&app, cx), "two.canvas");
    assert_eq!(paths(&client), ["First.canvas", "two.canvas"]);
    let first = client.open_canvas("First.canvas".into()).unwrap();
    assert_eq!(first.data.nodes[0].text("text"), Some("Kept"));
}

#[gpui::test]
fn a_canvas_outside_the_library_keeps_its_name(cx: &mut TestAppContext) {
    let (_app, cx, _dir) = canvas_window(cx);
    double_click(cx, "canvas-board-title");
    assert!(cx.debug_bounds("canvas-title-editor").is_none());
}

#[test]
fn board_titles_keep_names_people_wrote() {
    for (file, title) in [
        ("field_visits.canvas", "Field visits"),
        ("reference-material.canvas", "Reference material"),
        ("roadmap.canvas", "roadmap"),
        ("Pre-launch.canvas", "Pre-launch"),
        ("pre-launch plan.canvas", "pre-launch plan"),
    ] {
        assert_eq!(board_title(file), title);
    }
}
