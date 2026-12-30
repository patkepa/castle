use super::*;
use gpui_kit::component::diff::{DiffLineRange, DiffSide};
use std::process::Command;

#[gpui::test]
fn brackets_toggle_sidebars_outside_the_draft(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let cx = &mut native_text(cx);
    let (app, cx, session) = open_example(cx, temp.path(), |_| {});
    cx.simulate_keystrokes("[ ]");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            assert_eq!(app.coding.current().draft.read(cx).value(), "[]");
            assert!(app.coding.current().panel == Panel::None);
            app.focus_shell(window, cx);
        });
    });
    let visible = app.update(cx, |app, _| app.sidebar_visible());
    for expected in [!visible, visible] {
        cx.simulate_keystrokes("[");
        assert_eq!(app.update(cx, |app, _| app.sidebar_visible()), expected);
    }
    for panel in [Panel::Changes, Panel::None] {
        cx.simulate_keystrokes("]");
        app.update(cx, |app, cx| {
            assert!(app.coding.current().panel == panel);
            assert_eq!(app.coding.current().draft.read(cx).value(), "[]");
        });
    }
    session.shutdown();
}

fn lines(changed: &[(usize, &str)]) -> String {
    (1..=40)
        .map(|n| match changed.iter().find(|(line, _)| *line == n) {
            Some((_, text)) => format!("{text}\n"),
            None => format!("line {n}\n"),
        })
        .collect()
}

fn clean_repository(root: &Path) {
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
}

/// Two committed files, each edited since. `a.rs` has two separate hunks.
fn repository(root: &Path) {
    clean_repository(root);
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

/// Comments on lines of a changed file, as choosing them in the diff does.
pub(super) fn comment(
    app: &Entity<CastleApp>,
    cx: &mut VisualTestContext,
    path: &'static str,
    lines: (usize, usize),
) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        let range = DiffLineRange::new(path, DiffSide::Modified, lines.0, lines.1);
        app.update(cx, |app, cx| app.comment_on_lines(&range, window, cx));
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-comment-editor").is_some());
}

fn sent(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> String {
    cx.run_until_parked();
    app.update(cx, |app, _| match app.coding.commands.pop() {
        Some(Action::Send { prompt, .. }) => prompt,
        other => panic!("expected a message, got {other:?}"),
    })
}

pub(super) fn comments(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> Vec<String> {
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
    comment(&app, cx, "src/a.rs", (2, 8));
    cx.simulate_input("Use a constant");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(comments(&app, cx), ["Use a constant"]);
    // It stays under its lines, and every other file is still at hand.
    assert!(cx.debug_bounds("code-comment-0").is_some());
    click(cx, "code-comment-file-1");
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
    comment(&app, cx, "src/a.rs", (2, 8));
    cx.simulate_input("Rename it");
    cx.simulate_keystrokes("enter");
    click(cx, "code-send");
    let expected = "Review comments\n\nsrc/a.rs, lines 2–8\nRename it";
    assert_eq!(sent(&app, cx), expected);

    // The diff stays open. During a turn, comments queue like any follow-up.
    comment(&app, cx, "src/a.rs", (2, 8));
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
    comment(&app, cx, "src/a.rs", (2, 8));
    cx.simulate_input("First");
    cx.simulate_keystrokes("enter");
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
    comment(&app, cx, "src/a.rs", (2, 8));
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
    let (app, cx, session) = open_example(&mut cx, temp.path(), repository);
    cx.simulate_resize(size(px(1150.), px(460.)));
    click(cx, "code-changes");
    comment(&app, cx, "src/b.rs", (20, 20));
    cx.simulate_input("Rename it");
    cx.simulate_keystrokes("enter");
    // From elsewhere in the diff, and with the panel closed.
    app.update(cx, |app, cx| {
        let diff = app.coding.current().review.diff.clone();
        diff.update(cx, |diff, cx| diff.scroll_to_file("src/a.rs", cx));
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-comment-0").is_none());
    click(cx, "code-panel-close");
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
    comment(&app, cx, "src/a.rs", (2, 8));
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
    let source = temp.path().join("Example/src/a.rs");
    let shown = |app: &Entity<CastleApp>, cx: &mut VisualTestContext| {
        cx.run_until_parked();
        app.update(cx, |app, _| {
            let mut patches = app.coding.current().repo.patches.iter();
            let patch = patches.find(|patch| patch.path == "src/a.rs");
            patch.map(|patch| patch.text.clone().unwrap())
        })
    };
    assert!(shown(&app, cx).unwrap().contains("+one"));
    let patches = |cx: &mut VisualTestContext| {
        app.update(cx, |app, _| app.coding.current().repo.patches.clone())
    };
    let before = patches(cx);

    // A finished edit refreshes the diff while the turn is still running.
    cx.simulate_input("Again");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    fs::write(&source, lines(&[(5, "edited")])).unwrap();
    app.update(cx, |app, cx| {
        let edit = Item {
            id: "edit".into(),
            content: Content::Activity {
                kind: castle_runtime::coding::StepKind::Edit,
                label: "Done · src/a.rs".into(),
                detail: "+edited".into(),
                diff: true,
            },
        };
        app.coding.event(Event::Thread(key, Update::Item(edit)), cx);
    });
    assert!(shown(&app, cx).unwrap().contains("+edited"));
    let after = patches(cx);
    assert!(!std::sync::Arc::ptr_eq(&before[0], &after[0]));
    assert!(std::sync::Arc::ptr_eq(&before[1], &after[1]));

    // A file with nothing left to show leaves the others in place.
    fs::write(&source, lines(&[])).unwrap();
    app.update(cx, |app, cx| {
        app.coding
            .event(Event::Thread(key, Update::Finished(None)), cx);
    });
    assert_eq!(shown(&app, cx), None);
    assert!(cx.debug_bounds("code-file-0").is_some());
    session.shutdown();
}

#[gpui::test]
fn a_press_beside_a_line_comments_on_it(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), repository);
    click(cx, "code-changes");
    cx.run_until_parked();
    // The first line below the file's name is line 2, after a divider.
    let file = cx.debug_bounds("code-file-0").unwrap();
    let diff = cx.debug_bounds("code-diff").unwrap();
    let mut found = false;
    for x in 20..110 {
        let point = gpui::point(diff.left() + px(x as f32), file.bottom() + px(18.));
        cx.simulate_mouse_move(point, None, Modifiers::default());
        cx.simulate_click(point, Modifiers::default());
        cx.run_until_parked();
        if cx.debug_bounds("code-comment-editor").is_some() {
            found = true;
            break;
        }
    }
    assert!(found, "no way to comment beside a line");
    cx.simulate_input("Why?");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        let text = app.coding.current().message_text(cx);
        assert_eq!(text, "Review comments\n\nsrc/a.rs, line 2\nWhy?");
    });
    session.shutdown();
}

#[gpui::test]
fn large_files_start_collapsed_and_stay_as_they_are_left(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |root| {
        repository(root);
        fs::write(root.join("src/new.rs"), "line\n".repeat(600)).unwrap();
    });
    let collapsed = |cx: &mut VisualTestContext, path: &str| {
        cx.run_until_parked();
        app.update(cx, |app, cx| {
            let diff = app.coding.current().review.diff.read(cx);
            assert_eq!(diff.files().len(), 3);
            diff.is_file_collapsed(path)
        })
    };
    click(cx, "code-changes");
    assert!(collapsed(cx, "src/new.rs"));
    assert!(!collapsed(cx, "src/a.rs"));
    click(cx, "code-collapse");
    assert!(collapsed(cx, "src/a.rs"));
    click(cx, "code-collapse");
    assert!(!collapsed(cx, "src/new.rs"));

    fs::write(temp.path().join("Example/src/b.rs"), lines(&[(20, "four")])).unwrap();
    assert!(cx.debug_bounds("code-refresh").is_none());
    click(cx, "code-panel-close");
    click(cx, "code-changes");
    assert!(!collapsed(cx, "src/new.rs"));
    session.shutdown();
}

#[gpui::test]
fn undoing_a_turns_edits_asks_first(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), clean_repository);
    let root = temp.path().join("Example");
    let file = root.join("src/a.rs");
    cx.simulate_input("Go");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    fs::write(&file, lines(&[(5, "one")])).unwrap();
    let diff = Command::new("git")
        .current_dir(&root)
        .args(["diff", "HEAD"])
        .output()
        .unwrap();
    app.update(cx, |app, cx| {
        let key = app.coding.current().key();
        for update in [
            Update::Diff(String::from_utf8(diff.stdout).unwrap()),
            Update::Finished(None),
        ] {
            app.coding.event(Event::Thread(key, update), cx);
        }
    });
    click(cx, "code-changes");
    choose_menu_item(cx, "code-file-menu-0", "Undo this turn’s edits…");
    assert_eq!(fs::read_to_string(&file).unwrap(), lines(&[(5, "one")]));
    click(cx, "code-undo-confirm");
    assert_eq!(fs::read_to_string(&file).unwrap(), lines(&[]));
    assert!(cx.debug_bounds("code-file-0").is_none());
    session.shutdown();
}

#[gpui::test]
fn a_file_opens_at_the_line_a_link_names(cx: &mut gpui::TestAppContext) {
    let root = tempfile::tempdir().unwrap();
    let (app, cx, session) = open_example(cx, root.path(), |root| {
        repository(root);
        let text: String = (1..=900).map(|n| format!("line {n}\n")).collect();
        fs::write(root.join("src/long.rs"), text).unwrap();
    });
    finish_a_turn(&app, cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_code_source("src/long.rs".into(), Some(700), window, cx);
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("code-source").is_some());
    app.read_with(cx, |app, cx| {
        let source = app.coding.current().repo.source.as_ref().unwrap();
        let editor = source.editor.read(cx);
        assert_eq!(editor.value().lines().count(), 900);
        let visible = editor.visible_row_range().unwrap();
        assert!(visible.contains(&699), "{visible:?}");
    });
    session.shutdown();
}

#[gpui::test]
fn dragging_in_changes_copies_only_source_text(cx: &mut gpui::TestAppContext) {
    use gpui_kit::test::TestWindowExt;
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |root| {
        clean_repository(root);
        fs::write(root.join("added.rs"), "  let café = 1;\n\tconsume(café);\n").unwrap();
    });
    finish_a_turn(&app, cx);
    cx.simulate_input("Keep my draft");
    click(cx, "code-changes");
    let rows = cx.update(|window, _| window.find_all("source"));
    let first = rows[0].bounds();
    let second = rows[1].bounds();
    // Press right on the first character, just beyond the comment action.
    let copied = drag_copy(
        cx,
        gpui::point(first.left() + px(1.), first.center().y),
        gpui::point(second.left() + px(176.), second.center().y),
    );
    assert_eq!(copied, "  let café = 1;\n\tconsume(café);");
    choose_menu_item(cx, "code-file-menu-0", "Open file");
    assert!(cx.debug_bounds("code-show-preview").is_none());
    let source = cx.debug_bounds("code-source").unwrap();
    cx.simulate_click(source.center(), Modifiers::default());
    cx.simulate_keystrokes("cmd-a cmd-c");
    assert_eq!(
        cx.read_from_clipboard().unwrap().text().unwrap(),
        "  let café = 1;\n\tconsume(café);\n"
    );
    cx.simulate_input("No edits");
    app.read_with(cx, |app, cx| {
        let t = app.coding.current();
        assert_eq!(t.draft.read(cx).value(), "Keep my draft");
        assert_eq!(
            t.repo.source.as_ref().unwrap().editor.read(cx).value(),
            "  let café = 1;\n\tconsume(café);\n"
        );
    });
    session.shutdown();
}

#[gpui::test]
fn changes_preview_untracked_and_staged_images_and_refresh_replacements(
    cx: &mut gpui::TestAppContext,
) {
    // Both versions exceed the text preview budget, so their Git errors match.
    let write_image = |path: &Path, width: u32, height: u32| {
        use image::{
            ImageEncoder,
            codecs::png::{CompressionType, FilterType, PngEncoder},
        };
        let file = fs::File::create(path).unwrap();
        PngEncoder::new_with_quality(file, CompressionType::Uncompressed, FilterType::NoFilter)
            .write_image(
                &vec![255; (width * height * 4) as usize],
                width,
                height,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        assert!(path.metadata().unwrap().len() > 512 * 1024);
    };
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |root| {
        clean_repository(root);
        write_image(&root.join("New photo.PNG"), 500, 400);
    });
    let key = finish_a_turn(&app, cx);
    click(cx, "code-changes");
    let file = temp.path().join("Example/New photo.PNG");
    let first = cx.debug_bounds("code-change-image").unwrap();
    assert!(
        cx.debug_bounds("code-diff")
            .unwrap()
            .contains(&first.center())
    );
    assert!(cx.debug_bounds("code-image-error").is_none());
    write_image(&file, 1200, 128);
    app.update(cx, |app, cx| {
        let folder = app.coding.current().place().unwrap().clone();
        app.refresh_code_git(key, folder, cx);
    });
    cx.run_until_parked();
    let second = cx.debug_bounds("code-change-image").unwrap();
    assert!(second.size.height < first.size.height);
    click(cx, "code-change-image");
    assert!(cx.debug_bounds("chat-media-image").is_some());
    click(cx, "chat-media-close");
    let git = Command::new("git")
        .current_dir(file.parent().unwrap())
        .args(["add", "--", "New photo.PNG"])
        .output()
        .unwrap();
    assert!(git.status.success());
    click(cx, "code-changes");
    assert!(cx.debug_bounds("code-change-image").is_some());
    choose_menu_item(cx, "code-file-menu-0", "Open file");
    assert!(cx.debug_bounds("chat-media-image").is_some());
    session.shutdown();
}

#[gpui::test]
fn an_svg_keeps_its_diff_and_a_broken_image_has_a_fallback(cx: &mut gpui::TestAppContext) {
    use gpui_kit::test::TestWindowExt;
    let temp = tempfile::tempdir().unwrap();
    let mut cx = native_text(cx);
    let (app, cx, session) = open_example(&mut cx, temp.path(), |root| {
        clean_repository(root);
        fs::write(root.join("bad.png"), [0, 1, 2]).unwrap();
        fs::write(root.join("dot.svg"), r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><circle cx="16" cy="16" r="12" fill="red"/></svg>"#).unwrap();
    });
    finish_a_turn(&app, cx);
    click(cx, "code-changes");
    assert!(cx.debug_bounds("code-image-error").is_some());
    assert!(cx.debug_bounds("code-change-image").is_some());
    assert!(!cx.update(|window, _| window.find_all("source")).is_empty());
    click(cx, "code-collapse");
    assert!(cx.debug_bounds("code-change-image").is_none());
    assert!(cx.debug_bounds("code-image-error").is_none());
    session.shutdown();
}
