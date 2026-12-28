use super::*;

#[gpui::test]
fn header_keeps_the_branch_with_the_title_and_actions_on_the_right(cx: &mut gpui::TestAppContext) {
    use gpui_kit::test::TestWindowExt;
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session, folder) = projects::open_work(cx, temp.path());
    let repo = folder.join("repo");
    fs::write(repo.join("file"), "first\nsecond\n").unwrap();
    fs::write(repo.join("new"), "third\n").unwrap();
    choose_menu_item(cx, "code-project-menu", "repo");
    assert!(cx.debug_bounds("code-pin").is_none());
    assert!(cx.debug_bounds("code-archive").is_none());
    projects::finish_turn(cx, &app, "parser");
    assert!(cx.debug_bounds("code-menu").is_none());
    cx.update(|window, _| {
        assert_eq!(
            window.find("code-changes").label(),
            Some("Changes in 2 files, lines added 3, lines removed 1")
        );
    });
    for width in [1150., 540.] {
        if width == 540. {
            app.update(cx, |app, cx| {
                let t = app.coding.current_mut();
                t.title = Some("Long thread title ".repeat(10));
                t.repo.status.as_mut().unwrap().branch = "feature/long-branch-name".repeat(4);
                cx.notify();
            });
        }
        cx.simulate_resize(size(px(width), px(740.)));
        cx.run_until_parked();
        let header = cx.debug_bounds("code-header").unwrap();
        let title = cx.debug_bounds("code-title").unwrap();
        let branch = cx.debug_bounds("code-branch").unwrap();
        let changes = cx.debug_bounds("code-changes").unwrap();
        let pin = cx.debug_bounds("code-pin").unwrap();
        let archive = cx.debug_bounds("code-archive").unwrap();
        #[cfg(target_os = "macos")]
        {
            let open = cx.debug_bounds("code-open-in").unwrap();
            assert!(branch.right() <= open.left() && open.right() <= changes.left());
            assert_eq!(open.center().y, changes.center().y);
        }
        assert!(title.size.width > px(80.) && branch.size.width > px(30.));
        assert!(title.right() <= branch.left() && branch.left() - title.right() < px(16.));
        assert!(branch.right() <= changes.left() && changes.right() <= pin.left());
        assert!(pin.right() <= archive.left() && archive.right() <= header.right());
        assert!(header.right() - archive.right() < px(20.));
    }
    session.shutdown();
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn open_in_needs_a_folder_and_keeps_the_draft(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = code_window(cx, temp.path());
    assert!(cx.debug_bounds("code-open-in").is_none());
    let folder = temp.path().join("Example");
    click(cx, "code-folder");
    cx.simulate_path_prompt_response(|_| Some(vec![folder.clone()]));
    cx.run_until_parked();
    cx.simulate_input("Keep this draft");
    // The last row is reachable even when many editors are installed.
    click(cx, "code-open-in");
    cx.simulate_keystrokes("up enter");
    cx.run_until_parked();
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        None
    });
    cx.run_until_parked();
    assert!(projects::notice(&app, cx).is_empty());

    click(cx, "code-open-in");
    cx.simulate_keystrokes("up enter");
    cx.run_until_parked();
    cx.simulate_path_prompt_response(|_| Some(vec![folder.join("notes/plan.md")]));
    cx.run_until_parked();
    assert!(projects::notice(&app, cx).contains("Choose a Mac application"));
    app.read_with(cx, |app, cx| {
        assert_eq!(
            app.coding.current().draft.read(cx).value(),
            "Keep this draft"
        );
    });
    session.shutdown();
}

#[gpui::test]
fn header_toggles_the_pin_and_protects_drafts_from_archiving(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    let key = projects::finish_turn(cx, &app, "parser");
    click(cx, "code-pin");
    assert!(cx.debug_bounds("code-pinned").is_some());
    click(cx, "code-pin");
    assert!(cx.debug_bounds("code-pinned").is_none());
    click(cx, "code-composer");
    cx.simulate_input("Keep this draft");
    click(cx, "code-archive");
    app.read_with(cx, |app, _| assert!(!app.coding.current().busy()));
    cx.simulate_keystrokes("cmd-a backspace");
    click(cx, "code-archive");
    app.update(cx, |app, _| {
        assert!(matches!(app.coding.commands.pop(), Some(Action::Archive(k)) if k == key));
    });
    session.shutdown();
}

fn renamed(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> Option<String> {
    cx.run_until_parked();
    app.update(cx, |app, _| match app.coding.commands.pop() {
        Some(Action::Rename { name, .. }) => Some(name),
        _ => None,
    })
}

#[gpui::test]
fn a_thread_is_renamed_where_its_title_is(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    // There is nothing to name before the first message.
    assert!(cx.debug_bounds("code-title").is_none());
    cx.simulate_input("Fix the parser");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        let opened = Update::Opened {
            id: "thread".into(),
            model: "test".into(),
            history: None,
        };
        for update in [opened, Update::Finished(None)] {
            app.coding.event(Event::Thread(key, update), cx);
        }
        app.coding.commands.clear();
    });

    click(cx, "code-title");
    cx.simulate_input("Parser");
    cx.simulate_keystrokes("escape");
    assert_eq!(renamed(&app, cx), None);
    assert!(cx.debug_bounds("code-title-field").is_none());

    click(cx, "code-title");
    cx.simulate_input("Parser");
    cx.simulate_keystrokes("enter");
    assert_eq!(renamed(&app, cx).as_deref(), Some("Parser"));

    // A press elsewhere keeps what was typed, as on a canvas.
    choose_menu_item(cx, "code-thread-menu-0", "Rename…");
    cx.simulate_input("Tokens");
    click(cx, "code-composer");
    assert_eq!(renamed(&app, cx).as_deref(), Some("Tokens"));

    // Typing goes back to the message.
    cx.simulate_input("Next");
    app.update(cx, |app, cx| {
        assert_eq!(app.coding.current().draft.read(cx).value(), "Next");
    });
    session.shutdown();
}

#[gpui::test]
fn agent_chat_tabs_follow_threads_and_keep_drafts(cx: &mut gpui::TestAppContext) {
    use crate::ui::top_bar::tests::drag_into_tabs;

    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |_| {});
    cx.simulate_input("First draft");
    click(cx, "code-new");
    drag_into_tabs(cx, "code-thread-0");
    app.read_with(cx, |app, _| {
        assert_eq!(app.coding.selected, 1);
        assert_eq!(app.selected_document_tab(), None);
    });
    drag_into_tabs(cx, "code-header");
    drag_into_tabs(cx, "app-code");
    assert!(cx.debug_bounds("document-tab-2").is_none());
    click(cx, "document-tab-0");
    app.read_with(cx, |app, cx| {
        assert_eq!(app.selected_document_tab(), Some(0));
        assert_eq!(app.coding.current().draft.read(cx).value(), "First draft");
    });
    app.update(cx, |app, cx| app.navigate(Route::library_root(), cx));
    click(cx, "document-tab-1");
    cx.simulate_input("Second draft");
    click(cx, "close-document-1");
    app.read_with(cx, |app, cx| {
        assert_eq!(app.route, Route::Code);
        assert_eq!(app.coding.selected, 0);
        assert_eq!(app.coding.threads[1].draft.read(cx).value(), "Second draft");
    });
    app.update(cx, |app, cx| {
        app.coding.current_mut().archived = true;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("document-tab-0").is_none());
    session.shutdown();
}
