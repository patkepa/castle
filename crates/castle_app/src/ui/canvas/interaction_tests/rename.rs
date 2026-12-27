//! Canvas titles in the creation dialog, toolbar, tabs and links.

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
    app.update(cx, |app, cx| app.open_canvas(path.into(), cx));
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
fn double_clicking_the_board_title_updates_tabs_and_preferences(cx: &mut TestAppContext) {
    let (app, cx, (_dir, session), events) = task_canvas_window(cx);
    let client = session.client();
    client.create_canvas("roadmap".into()).unwrap();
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
    assert_eq!(paths(&client), [new, "tasks.canvas"]);
    app.read_with(cx, |app, cx| {
        assert!(app.canvas.error.is_none(), "{:?}", app.canvas.error);
        assert_eq!(app.canvas.files.len(), 2);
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
    client.create_canvas("taken".into()).unwrap();
    client.create_canvas("field_visits".into()).unwrap();
    app.update(cx, |app, cx| app.refresh_canvas_catalog(cx));
    cx.run_until_parked();
    open_board(&app, cx, "field_visits.canvas");
    let names = ["field_visits.canvas", "taken.canvas", "tasks.canvas"];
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
    assert_eq!(
        paths(&client),
        ["Field Visits.canvas", "taken.canvas", "tasks.canvas"]
    );
    assert!(app.read_with(cx, |app, _| app.canvas.error.is_none()));
}

#[gpui::test]
fn opening_another_board_waits_for_the_typed_title(cx: &mut TestAppContext) {
    let (app, cx, (_dir, session), _events) = task_canvas_window(cx);
    let client = session.client();
    client.create_canvas("one".into()).unwrap();
    client.create_canvas("two".into()).unwrap();
    open_board(&app, cx, "one.canvas");
    add_card(&app, cx, "Kept");
    double_click(cx, "canvas-board-title");
    cx.simulate_input("First");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.leave_canvas_rename(window, cx);
            app.open_canvas("two.canvas".into(), cx);
        })
    });
    cx.run_until_parked();
    assert_eq!(open_path(&app, cx), "two.canvas");
    assert_eq!(
        paths(&client),
        ["First.canvas", "tasks.canvas", "two.canvas"]
    );
    let first = client.open_canvas("First.canvas".into()).unwrap();
    assert_eq!(first.data.nodes[0].text("text"), Some("Kept"));
}

#[gpui::test]
fn creating_a_canvas_uses_the_title_and_keeps_errors_in_the_dialog(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    cx.run_until_parked();
    let new = cx.debug_bounds("canvas-new").unwrap().center();
    cx.simulate_click(new, Modifiers::default());
    for title in ["   ", "TEST"] {
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input(title);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds("create-canvas-error").is_some());
        assert_eq!(open_path(&app, cx), "test.canvas");
    }
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("  Q3 Résumé  ");
    assert!(cx.debug_bounds("create-canvas-error").is_none());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("confirm-create-canvas").is_none());
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    app.read_with(cx, |app, cx| {
        let board = app.current_board().unwrap();
        assert_eq!(
            Document::Canvas(board.clone()).label(app, cx).1,
            "Q3 Résumé"
        );
        let saved = app.client.as_ref().unwrap().open_canvas(board).unwrap();
        assert_eq!(board_title(&saved.file.name), "Q3 Résumé");
        assert!(
            app.canvas
                .files
                .iter()
                .any(|file| file.relative_path == saved.file.relative_path)
        );
    });
}

#[gpui::test]
fn board_links_show_titles_and_only_web_links_offer_a_url_editor(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    app.update(cx, |app, cx| {
        let board = app.canvas.active.as_mut().unwrap();
        let [internal, web] = &mut board.document.data.nodes[..] else {
            unreachable!()
        };
        internal.kind = CanvasNodeKind::Link;
        internal.set_text(
            "url",
            castle_runtime::canvas_address("plans/Field visits.canvas"),
        );
        web.kind = CanvasNodeKind::Link;
        web.set_text("url", "https://example.com");

        app.select_canvas_node("a", cx);
        let board = app.canvas.active.as_ref().unwrap();
        assert!(board.value.is_none());
        let link = cards::linked_document(board.selected_node().unwrap()).unwrap();
        assert_eq!(link.label(app, cx).1, "Field visits");

        app.select_canvas_node("b", cx);
        let board = app.canvas.active.as_ref().unwrap();
        assert_eq!(
            board.value.as_ref().unwrap().text(cx),
            "https://example.com"
        );
    });
}

#[test]
fn board_titles_keep_names_people_wrote() {
    for (file, title) in [
        ("field_visits.canvas", "Field visits"),
        ("reference-material.canvas", "Reference material"),
        ("roadmap.canvas", "roadmap"),
        ("plans/2026/Roadmap.CANVAS", "Roadmap"),
        ("Pre-launch.canvas", "Pre-launch"),
        ("pre-launch plan.canvas", "pre-launch plan"),
    ] {
        assert_eq!(board_title(file), title);
    }
}
