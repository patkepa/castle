use super::*;
use std::process::Command;

fn lines(changed: &[(usize, &str)]) -> String {
    (1..=40)
        .map(|n| match changed.iter().find(|(line, _)| *line == n) {
            Some((_, text)) => format!("{text}\n"),
            None => format!("line {n}\n"),
        })
        .collect()
}

/// Two committed files, each edited since. `a.rs` has two separate hunks.
fn repository(root: &Path) {
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(root)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=t@example.org",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    fs::create_dir_all(root.join("src")).unwrap();
    for file in ["src/a.rs", "src/b.rs"] {
        fs::write(root.join(file), lines(&[])).unwrap();
    }
    git(&["init", "-b", "main"]);
    git(&["add", "."]);
    git(&["commit", "-m", "base"]);
    fs::write(root.join("src/a.rs"), lines(&[(5, "one"), (30, "two")])).unwrap();
    fs::write(root.join("src/b.rs"), lines(&[(20, "three")])).unwrap();
}

/// Sends a first message and finishes its turn, so there is a conversation.
fn finish_a_turn(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> Key {
    cx.simulate_input("Go");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let key = app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        let opened = Update::Opened {
            id: "thread".into(),
            model: "test".into(),
            history: None,
        };
        app.coding.event(Event::Thread(key, opened), cx);
        app.coding
            .event(Event::Thread(key, Update::Finished(None)), cx);
        app.coding.commands.clear();
        key
    });
    cx.run_until_parked();
    key
}

fn sent(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> String {
    cx.run_until_parked();
    app.update(cx, |app, _| match app.coding.commands.pop() {
        Some(Action::Send { prompt, .. }) => prompt,
        other => panic!("expected a message, got {other:?}"),
    })
}

fn comments(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> Vec<String> {
    app.update(cx, |app, _| {
        let comments = &app.coding.current().review.comments;
        comments.iter().map(|c| c.text.clone()).collect()
    })
}

#[gpui::test]
fn changes_sit_beside_the_conversation_when_there_is_room(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), repository);
    finish_a_turn(&app, cx);
    click(cx, "code-changes");
    for width in [1150., 1600.] {
        cx.simulate_resize(size(px(width), px(740.)));
        cx.run_until_parked();
        let page = cx.debug_bounds("code-page").unwrap();
        let transcript = cx.debug_bounds("code-transcript").unwrap();
        let composer = cx.debug_bounds("code-composer").unwrap();
        let send = cx.debug_bounds("code-send").unwrap();
        let panel = cx.debug_bounds("code-panel").unwrap();
        assert!(transcript.right() <= panel.left(), "{width}");
        assert!(composer.right() <= panel.left(), "{width}");
        assert!(send.right() <= composer.right(), "{width}");
        assert!(panel.right() <= page.right(), "{width}");
    }
    // Typing goes to the message, not the diff.
    cx.simulate_input("Continue");
    cx.simulate_keystrokes("enter");
    assert_eq!(sent(&app, cx), "Continue");
    assert!(cx.debug_bounds("code-panel").is_some());

    cx.simulate_resize(size(px(640.), px(740.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-panel").is_some());
    assert!(cx.debug_bounds("code-transcript").is_none());
    session.shutdown();
}

#[gpui::test]
fn sends_comments_from_several_files_in_one_message(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), repository);
    finish_a_turn(&app, cx);
    cx.simulate_input("Please fix these.");
    click(cx, "code-changes");
    click(cx, "code-file-0");
    click(cx, "code-hunk-1");
    cx.simulate_input("Use a constant");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(comments(&app, cx), ["Use a constant"]);
    // The file stays open, ready for another comment.
    assert!(cx.debug_bounds("code-hunk-1").is_some());
    click(cx, "code-back-files");
    click(cx, "code-file-1");
    click(cx, "code-comment");
    cx.simulate_input("Split this file");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert_eq!(
            app.coding.current().draft.read(cx).value(),
            "Please fix these."
        );
        assert!(app.coding.commands.is_empty());
    });
    // Sending includes the comment still being typed.
    click(cx, "code-send");
    assert_eq!(
        sent(&app, cx),
        "Please fix these.\n\n\
         Review comments\n\n\
         src/a.rs, lines 2–8\nUse a constant\n\n\
         src/b.rs\nSplit this file"
    );
    assert!(comments(&app, cx).is_empty());
    assert!(cx.debug_bounds("code-comment-editor").is_none());
    session.shutdown();
}

#[gpui::test]
fn comments_can_be_sent_without_a_note(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), repository);
    let key = finish_a_turn(&app, cx);
    click(cx, "code-changes");
    click(cx, "code-file-0");
    click(cx, "code-hunk-1");
    cx.simulate_input("Rename it");
    cx.simulate_keystrokes("enter");
    click(cx, "code-send");
    let expected = "Review comments\n\nsrc/a.rs, lines 2–8\nRename it";
    assert_eq!(sent(&app, cx), expected);

    // The diff stays open. During a turn, comments queue like any follow-up.
    click(cx, "code-hunk-1");
    cx.simulate_input("And test it");
    cx.simulate_keystrokes("enter");
    click(cx, "code-queue");
    app.update(cx, |app, cx| {
        assert_eq!(app.coding.current().queue.len(), 1);
        app.coding
            .event(Event::Thread(key, Update::Finished(None)), cx);
    });
    assert!(sent(&app, cx).ends_with("And test it"));
    session.shutdown();
}

#[gpui::test]
fn comments_can_be_edited_and_deleted_before_sending(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), repository);
    click(cx, "code-changes");
    click(cx, "code-file-0");
    click(cx, "code-hunk-1");
    cx.simulate_input("First");
    cx.simulate_keystrokes("enter");
    click(cx, "code-back-files");
    click(cx, "code-comment-chip-0");
    cx.simulate_input(" thought");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(comments(&app, cx), ["First thought"]);

    // Escape abandons the edit, then closes the panel.
    click(cx, "code-comment-chip-0");
    cx.simulate_input(" discarded");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(comments(&app, cx), ["First thought"]);
    assert!(cx.debug_bounds("code-panel").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-panel").is_none());

    // A chip leads back to its comment from anywhere.
    click(cx, "code-comment-chip-0");
    click(cx, "code-comment-delete");
    assert!(comments(&app, cx).is_empty());
    assert!(cx.debug_bounds("code-comment-chip-0").is_none());
    session.shutdown();
}

#[gpui::test]
fn leaving_changes_keeps_a_comment_being_typed(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), repository);
    click(cx, "code-changes");
    click(cx, "code-file-0");
    click(cx, "code-hunk-1");
    cx.simulate_input("Half");
    // Escape in the message box closes the panel and leaves the comment.
    click(cx, "code-composer");
    cx.simulate_input("Note");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-panel").is_none());
    assert_eq!(comments(&app, cx), ["Half"]);
    app.update(cx, |app, cx| {
        assert_eq!(app.coding.current().draft.read(cx).value(), "Note");
    });

    // So does moving to another panel.
    click(cx, "code-comment-chip-0");
    cx.simulate_input(" done");
    cx.simulate_keystrokes("cmd-f");
    cx.run_until_parked();
    assert_eq!(comments(&app, cx), ["Half done"]);
    session.shutdown();
}

#[gpui::test]
fn opening_a_comment_scrolls_to_it(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (_, cx, session) = open_example(&mut cx, temp.path(), repository);
    cx.simulate_resize(size(px(1150.), px(740.)));
    click(cx, "code-changes");
    click(cx, "code-file-0");
    click(cx, "code-hunk-2");
    cx.simulate_input("Rename it");
    cx.simulate_keystrokes("enter");
    click(cx, "code-back-files");
    cx.simulate_resize(size(px(1150.), px(460.)));
    click(cx, "code-comment-chip-0");
    cx.run_until_parked();
    let panel = cx.debug_bounds("code-panel").unwrap();
    let editor = cx.debug_bounds("code-comment-editor").unwrap();
    assert!(editor.top() >= panel.top(), "{editor:?} in {panel:?}");
    assert!(editor.bottom() <= panel.bottom(), "{editor:?} in {panel:?}");
    session.shutdown();
}

#[gpui::test]
fn unsent_comments_survive_closing_castle(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), repository);
    finish_a_turn(&app, cx);
    click(cx, "code-changes");
    click(cx, "code-file-0");
    click(cx, "code-hunk-1");
    cx.simulate_input("Keep this");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        assert!(app.coding.current().has_draft(cx));
        app.flush_code(cx);
        let saved = fs::read_to_string(app.coding.codex.cache.as_ref().unwrap()).unwrap();
        let saved: recovery::Preferences = serde_json::from_str(&saved).unwrap();
        assert_eq!(
            saved.drafts[0].message.prompt,
            "Review comments\n\nsrc/a.rs, lines 2–8\nKeep this"
        );
    });
    session.shutdown();
}

#[gpui::test]
fn an_open_diff_follows_the_files_on_disk(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), repository);
    let key = finish_a_turn(&app, cx);
    click(cx, "code-changes");
    click(cx, "code-file-0");
    let source = temp.path().join("Example/src/a.rs");
    let shown = |app: &Entity<CastleApp>, cx: &mut VisualTestContext| {
        cx.run_until_parked();
        app.update(cx, |app, _| {
            let preview = &app.coding.current().repo.preview;
            preview.as_ref().map(|p| p.text.clone())
        })
    };
    assert!(shown(&app, cx).unwrap().contains("+one"));

    // A finished edit refreshes the diff while the turn is still running.
    cx.simulate_input("Again");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    fs::write(&source, lines(&[(5, "edited")])).unwrap();
    app.update(cx, |app, cx| {
        let edit = Item {
            id: "edit".into(),
            content: Content::Activity {
                label: "Done · src/a.rs".into(),
                detail: "+edited".into(),
                diff: true,
            },
        };
        app.coding.event(Event::Thread(key, Update::Item(edit)), cx);
    });
    assert!(shown(&app, cx).unwrap().contains("+edited"));

    // With nothing left to show, the panel returns to the file list.
    fs::write(&source, lines(&[])).unwrap();
    app.update(cx, |app, cx| {
        app.coding
            .event(Event::Thread(key, Update::Finished(None)), cx);
    });
    assert_eq!(shown(&app, cx), None);
    assert!(cx.debug_bounds("code-file-0").is_some());
    session.shutdown();
}
