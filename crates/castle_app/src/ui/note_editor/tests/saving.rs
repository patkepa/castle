//! Saving notes, and what happens to their files meanwhile.

use std::{os::unix::fs::PermissionsExt, path::PathBuf, time::Duration};

use castle_runtime::{Content, DeleteSourceInput, DrawingChange, NoteDocument, SourceDocument};
use gpui::{EntityInputHandler, Focusable, Modifiers, TestAppContext, VisualTestContext};

use super::{
    Library,
    input::{click, place, point_at, shown},
    open_in_app,
};
use crate::{
    route::Route,
    ui::{
        note_editor::{
            saving::{SaveError, Saving},
            session::write_note,
        },
        note_placement::PlacementKind,
    },
};

const WALK: &str = "---\ntags: [a]\n---\n# Walk\n\nTo   the harbor\n\n*  one\n*  two\n";

/// Puts the caret into the open note and types there.
fn type_at(library: &Library, place_: &str, text: &str, cx: &mut VisualTestContext) {
    let editor = library.editor(cx);
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&editor.focus_handle(cx), cx);
    });
    place(&editor, place_, cx);
    cx.simulate_input(text);
}

fn wait(library: &Library, milliseconds: u64, cx: &mut VisualTestContext) {
    cx.executor()
        .advance_clock(Duration::from_millis(milliseconds));
    library.settle(cx);
}

#[gpui::test]
fn typing_is_saved_after_a_pause(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    type_at(&library, "harbor|", "!", cx);
    wait(&library, 900, cx);
    assert_eq!(library.read("notes/walk.md", cx), WALK);
    wait(&library, 200, cx);
    let saved = WALK.replace("To   the harbor", "To   the harbor!");
    assert_eq!(library.read("notes/walk.md", cx), saved);
    library.app.read_with(cx, |app, _| {
        let library = app.library_state.snapshot().unwrap();
        let content = &library.note_content("notes/walk").unwrap().content;
        assert!(content.contains("harbor!"));
    });
}

#[gpui::test]
fn opening_a_note_writes_nothing(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    let path = library.path("notes/walk.md", cx);
    let before = path.metadata().unwrap().modified().unwrap();
    let editor = library.editor(cx);
    let at = point_at(&editor, "harbor", cx);
    click(at, 1, Modifiers::default(), cx);
    cx.simulate_keystrokes("cmd-s");
    wait(&library, 20_000, cx);
    assert_eq!(library.read("notes/walk.md", cx), WALK);
    assert_eq!(path.metadata().unwrap().modified().unwrap(), before);
}

#[gpui::test]
fn cmd_s_saves_at_once(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    type_at(&library, "harbor|", "!", cx);
    cx.simulate_keystrokes("cmd-s");
    library.settle(cx);
    assert!(library.read("notes/walk.md", cx).contains("harbor!"));
}

#[gpui::test]
fn losing_focus_saves_at_once(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    type_at(&library, "harbor|", "!", cx);
    cx.deactivate_window();
    library.settle(cx);
    assert!(library.read("notes/walk.md", cx).contains("harbor!"));
}

#[gpui::test]
fn typing_goes_on_during_a_save(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    let editor = library.editor(cx);
    type_at(&library, "harbor|", " a", cx);
    // The save is on its way, and its result has not arrived.
    library.app.update(cx, |app, cx| app.save_open_note(cx));
    cx.simulate_input("b");
    library.settle(cx);
    assert_eq!(shown(&editor, cx), "To   the harbor ab|");
    cx.simulate_input("c");
    wait(&library, 1_100, cx);
    assert!(library.read("notes/walk.md", cx).contains("harbor abc\n"));
    assert_eq!(library.editor(cx), editor);
    assert_eq!(shown(&editor, cx), "To   the harbor abc|");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(shown(&editor, cx), "To   the harbor|");
    wait(&library, 1_100, cx);
    assert_eq!(library.read("notes/walk.md", cx), WALK);
}

#[gpui::test]
fn a_note_that_would_read_back_differently_is_not_saved(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    let client = library.session.client();
    let source: SourceDocument = client.read_source("notes/walk").unwrap();
    let mut document = NoteDocument::read(&source.markdown);
    // No fence can name a language that has two lines.
    let content = Content::Code {
        language: "a\nb".into(),
        info: String::new(),
        code: "c".into(),
    };
    document.insert(1, Vec::new(), content);
    let mut saving = Saving::new(&source);
    let now = std::time::Instant::now();
    saving.edited(now);
    let ticket = saving.begin(now).unwrap();
    let ink = DrawingChange::default();
    let result = write_note(&client, "notes/walk".into(), &ticket, &document, &ink).text;
    assert_eq!(result, Err(SaveError::Unfaithful));
    assert_eq!(library.read("notes/walk.md", cx), WALK);
    saving.finish(ticket, result);
    saving.save_anyway();
    let ticket = saving.begin(now).unwrap();
    let result = write_note(&client, "notes/walk".into(), &ticket, &document, &ink).text;
    assert!(result.is_ok());
    assert!(
        library
            .read("notes/walk.md", cx)
            .contains("To   the harbor")
    );
}

/// Nothing can be written into the folder until this is dropped.
struct Locked(PathBuf);

impl Locked {
    fn new(library: &Library, cx: &mut VisualTestContext) -> Self {
        let folder = library.path("notes", cx);
        let locked = std::fs::Permissions::from_mode(0o555);
        std::fs::set_permissions(&folder, locked).unwrap();
        Self(folder)
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        let open = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&self.0, open).unwrap();
    }
}

fn go_to(library: &Library, note: &str, cx: &mut VisualTestContext) {
    let route = Route::Note(note.into());
    library
        .app
        .update(cx, |app, cx| app.navigate(route.clone(), cx));
}

fn route(library: &Library, cx: &mut VisualTestContext) -> Route {
    library.app.read_with(cx, |app, _| app.route.clone())
}

#[gpui::test]
fn leaving_a_note_saves_it_first(cx: &mut TestAppContext) {
    let source = "# Walk\n\nTo the [[harbor]] and on\n";
    let (library, cx) = open_in_app(source, cx);
    type_at(&library, "and on|", "!", cx);
    let editor = library.editor(cx);
    let link = point_at(&editor, "\u{fffc}", cx);
    click(link, 1, Modifiers::default(), cx);
    library.settle(cx);
    assert_eq!(route(&library, cx), Route::Note("notes/harbor".into()));
    assert_eq!(
        library.read("notes/walk.md", cx),
        "# Walk\n\nTo the [[harbor]] and on!\n"
    );
    // On desktop the destination takes the keyboard from the previous editor.
    let harbor = library.editor(cx);
    cx.update(|window, cx| {
        assert!(!editor.focus_handle(cx).is_focused(window));
        assert!(harbor.focus_handle(cx).is_focused(window));
    });
}

#[gpui::test]
fn leaving_during_a_save_saves_the_rest_too_and_the_last_destination_wins(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    type_at(&library, "harbor|", " a", cx);
    library.app.update(cx, |app, cx| {
        app.save_open_note(cx);
    });
    cx.update(|window, cx| {
        let editor = library.app.read(cx).open_note.as_ref().unwrap();
        let editor = editor.editor().unwrap().clone();
        editor.update(cx, |editor, cx| {
            editor.replace_text_in_range(None, "b", window, cx);
        });
        library.app.update(cx, |app, cx| {
            app.navigate(Route::Tasks, cx);
            app.navigate(Route::Note("notes/harbor".into()), cx);
        });
    });
    library.settle(cx);
    assert_eq!(route(&library, cx), Route::Note("notes/harbor".into()));
    assert!(library.read("notes/walk.md", cx).contains("harbor ab\n"));
}

#[gpui::test]
fn a_failed_save_keeps_the_note_open(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    let locked = Locked::new(&library, cx);
    type_at(&library, "harbor|", "!", cx);
    go_to(&library, "notes/harbor", cx);
    library.settle(cx);
    assert_eq!(route(&library, cx), Route::Note("notes/walk".into()));
    let editor = library.editor(cx);
    assert_eq!(shown(&editor, cx), "To   the harbor!|");
    assert_eq!(library.read("notes/walk.md", cx), WALK);
    drop(locked);
    go_to(&library, "notes/harbor", cx);
    library.settle(cx);
    assert_eq!(route(&library, cx), Route::Note("notes/harbor".into()));
    assert!(library.read("notes/walk.md", cx).contains("harbor!\n"));
}

fn close(library: &Library, cx: &mut VisualTestContext) -> bool {
    let may_close = cx.update(|window, cx| {
        library
            .app
            .update(cx, |app, cx| app.prepare_window_close(false, window, cx))
    });
    cx.run_until_parked();
    may_close
}

#[gpui::test]
fn closing_the_window_saves_first(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    assert!(close(&library, cx));
    type_at(&library, "harbor|", "!", cx);
    let path = library.path("notes/walk.md", cx);
    assert!(!close(&library, cx));
    assert!(std::fs::read_to_string(path).unwrap().contains("harbor!\n"));
    assert!(cx.windows().is_empty());
}

#[gpui::test]
fn closing_after_a_failed_save_asks(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    let _locked = Locked::new(&library, cx);
    type_at(&library, "harbor|", "!", cx);
    assert!(!close(&library, cx));
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), 1);
    assert_eq!(shown(&library.editor(cx), cx), "To   the harbor!|");
    assert!(!close(&library, cx));
    cx.simulate_prompt_answer("Discard Changes");
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
}

#[gpui::test]
fn switching_libraries_saves_first(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    type_at(&library, "harbor|", "!", cx);
    let path = library.path("notes/walk.md", cx);
    library.app.update(cx, |app, cx| {
        app.begin_library_switch("/nowhere/Other.castle".into(), cx);
        assert!(!app.switching_library);
    });
    cx.run_until_parked();
    assert!(std::fs::read_to_string(path).unwrap().contains("harbor!\n"));
    library.app.read_with(cx, |app, _| {
        assert!(app.open_note.is_none());
        assert!(app.library_state.snapshot().is_none());
    });
}

#[gpui::test]
fn moving_a_note_saves_it_first(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    type_at(&library, "harbor|", "!", cx);
    cx.update(|window, cx| {
        library.app.update(cx, |app, cx| {
            let id = "notes/walk".to_owned();
            app.begin_note_placement(PlacementKind::Rename, id, window, cx);
        });
    });
    library.settle(cx);
    assert!(library.read("notes/walk.md", cx).contains("harbor!\n"));

    // Typing goes on beside the form.
    type_at(&library, "harbor!|", "?", cx);
    cx.update(|window, cx| {
        library.app.update(cx, |app, cx| {
            app.name_note_placement("stroll", window, cx);
            app.submit_note_placement(window, cx);
        });
    });
    library.settle(cx);
    assert!(library.read("notes/stroll.md", cx).contains("harbor!?\n"));
    assert!(!library.path("notes/walk.md", cx).exists());
    type_at(&library, "harbor!?|", ".", cx);
    wait(&library, 1_100, cx);
    assert!(library.read("notes/stroll.md", cx).contains("harbor!?.\n"));
}

#[gpui::test]
fn deleting_a_note_saves_it_first(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    type_at(&library, "harbor|", "!", cx);
    let path = library.path("notes/walk.md", cx);
    cx.update(|window, cx| {
        library.app.update(cx, |app, cx| {
            app.confirm_note_removal("notes/walk".into(), window, cx);
        });
    });
    library.settle(cx);
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("harbor!\n")
    );
    cx.simulate_prompt_answer("Move to Trash");
    library.settle(cx);
    assert!(!path.exists());
    assert_ne!(route(&library, cx), Route::Note("notes/walk".into()));
}

#[gpui::test]
fn quick_switching_never_mixes_notes(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app("# Walk\n\nwalk\n", cx);
    std::fs::write(library.path("notes/harbor.md", cx), "# Harbor\n\nharbor\n").unwrap();
    for round in 0..30 {
        let (note, end) = if round % 2 == 0 {
            ("notes/harbor", "walk")
        } else {
            ("notes/walk", "harbor")
        };
        let editor = library.editor(cx);
        let text = editor.read_with(cx, |editor, _| editor.document().write());
        let last = text.lines().last().unwrap().to_owned();
        assert!(last.starts_with(end), "{round}: {last}");
        type_at(&library, &format!("{last}|"), &end[..1], cx);
        go_to(&library, note, cx);
        library.settle(cx);
        assert_eq!(route(&library, cx), Route::Note(note.into()));
    }
    let walk = format!("# Walk\n\nwalk{}\n", "w".repeat(15));
    let harbor = format!("# Harbor\n\nharbor{}\n", "h".repeat(15));
    assert_eq!(library.read("notes/walk.md", cx), walk);
    assert_eq!(library.read("notes/harbor.md", cx), harbor);
}

#[gpui::test]
fn quitting_saves_what_is_left(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    type_at(&library, "harbor|", "!", cx);
    let path = library.path("notes/walk.md", cx);
    library
        .app
        .update(cx, |app, cx| app.save_before_quitting(cx));
    assert!(std::fs::read_to_string(path).unwrap().contains("harbor!\n"));
}

#[gpui::test]
fn quitting_during_a_save_includes_later_typing(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    type_at(&library, "harbor|", " a", cx);
    let editor = library.editor(cx);
    cx.update(|window, cx| {
        library.app.update(cx, |app, cx| app.save_open_note(cx));
        editor.update(cx, |editor, cx| {
            editor.replace_text_in_range(None, "b", window, cx)
        });
    });
    library
        .app
        .update(cx, |app, cx| app.save_before_quitting(cx));
    assert_eq!(
        library.read("notes/walk.md", cx),
        WALK.replace("harbor", "harbor ab")
    );
    library.settle(cx);
    assert_eq!(offered(cx), [""; 0]);
}

#[gpui::test]
fn quitting_after_discard_does_not_retry_the_save(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    type_at(&library, "harbor|", "!", cx);
    library.app.update(cx, |app, cx| {
        app.allow_close();
        app.save_before_quitting(cx);
    });
    assert_eq!(library.read("notes/walk.md", cx), WALK);
}

#[gpui::test]
fn a_missing_file_offers_recovery_before_the_catalog_changes(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    type_at(&library, "harbor|", "!", cx);
    std::fs::remove_file(library.path("notes/walk.md", cx)).unwrap();
    library.app.update(cx, |app, cx| app.check_open_note(cx));
    library.settle(cx);
    assert_eq!(offered(cx), ["Save as a new note", "Discard"]);
    assert_eq!(shown(&library.editor(cx), cx), "To   the harbor!|");
}

const THEIRS: &str = "---\ntags: [b]\n---\n# Walk\n\nNew\n\nTo   the harbor\n\n*  one\n*  two\n";

/// Another program writes the open note's file, and Castle notices.
fn change_elsewhere(library: &Library, source: &str, cx: &mut VisualTestContext) {
    std::fs::write(library.path("notes/walk.md", cx), source).unwrap();
    library.app.update(cx, |app, cx| app.check_open_note(cx));
    library.settle(cx);
}

fn choose(library: &Library, choice: &'static str, cx: &mut VisualTestContext) {
    let button = cx.debug_bounds(choice);
    let button = button.unwrap_or_else(|| panic!("{choice:?} is not offered"));
    click(button.center(), 1, Modifiers::default(), cx);
    library.settle(cx);
}

const CHOICES: [&str; 7] = [
    "Try again",
    "Save anyway",
    "Keep mine",
    "Use the other version",
    "Keep both",
    "Save as a new note",
    "Discard",
];

fn offered(cx: &mut VisualTestContext) -> Vec<&'static str> {
    let is_offered = |choice: &&'static str| cx.debug_bounds(choice).is_some();
    CHOICES.into_iter().filter(is_offered).collect()
}

#[gpui::test]
fn another_version_appears_in_place(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    type_at(&library, "the harb|or", "x", cx);
    cx.simulate_keystrokes("cmd-z cmd-s");
    library.settle(cx);
    let editor = library.editor(cx);
    change_elsewhere(&library, THEIRS, cx);
    assert_eq!(offered(cx), [""; 0]);
    assert_eq!(library.editor(cx), editor);
    assert_eq!(shown(&editor, cx), "To   the harb|or");
    wait(&library, 20_000, cx);
    assert_eq!(library.read("notes/walk.md", cx), THEIRS);

    cx.simulate_keystrokes("cmd-z");
    wait(&library, 1_100, cx);
    assert_eq!(library.read("notes/walk.md", cx), WALK);
}

#[gpui::test]
fn a_change_by_another_program_shows_when_castle_is_used_again(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    cx.update(|window, _| window.activate_window());
    cx.deactivate_window();
    std::fs::write(library.path("notes/walk.md", cx), THEIRS).unwrap();
    library.settle(cx);
    cx.update(|window, _| window.activate_window());
    library.settle(cx);
    let editor = library.editor(cx);
    let shown = editor.read_with(cx, |editor, _| editor.document().write());
    assert_eq!(shown, THEIRS);
}

#[gpui::test]
fn a_change_that_nobody_noticed_is_not_overwritten(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    std::fs::write(library.path("notes/walk.md", cx), THEIRS).unwrap();
    type_at(&library, "harbor|", "!", cx);
    wait(&library, 1_100, cx);
    assert_eq!(library.read("notes/walk.md", cx), THEIRS);
    assert!(offered(cx).contains(&"Keep mine"));
}

#[gpui::test]
fn another_version_does_not_move_the_page(cx: &mut TestAppContext) {
    let lines = |from: usize| {
        (from..200)
            .map(|n| format!("Line {n}\n\n"))
            .collect::<String>()
    };
    let (library, cx) = open_in_app(&lines(0), cx);
    type_at(&library, "Line 0|", "", cx);
    let editor = library.editor(cx);
    editor.update(cx, |editor, cx| editor.show_row(101, cx));
    library.settle(cx);
    let top = point_at(&editor, "Line 104", cx).y;
    let theirs = format!(
        "New\n\nNewer\n\n{}",
        lines(0).replace("Line 150", "Changed")
    );
    change_elsewhere(&library, &theirs, cx);
    assert_eq!(point_at(&editor, "Line 104", cx).y, top);
}

/// Unsaved text here, and another version in the file.
fn open_with_conflict(cx: &mut TestAppContext) -> (Library, &mut VisualTestContext) {
    let (library, cx) = open_in_app(WALK, cx);
    type_at(&library, "harbor|", "!", cx);
    change_elsewhere(&library, THEIRS, cx);
    assert_eq!(
        offered(cx),
        ["Keep mine", "Use the other version", "Keep both"]
    );
    let editor = library.editor(cx);
    assert_eq!(shown(&editor, cx), "To   the harbor!|");
    (library, cx)
}

fn mine() -> String {
    WALK.replace("harbor", "harbor!")
}

#[gpui::test]
fn edit_source_preserves_a_conflicting_inline_draft(cx: &mut TestAppContext) {
    let (library, cx) = open_with_conflict(cx);
    cx.simulate_keystrokes("cmd-shift-e");
    library.settle(cx);
    library.app.read_with(cx, |app, _| {
        assert!(app.editor.is_none());
        assert!(app.open_note.as_ref().unwrap().is_unsaved());
    });
    assert_eq!(shown(&library.editor(cx), cx), "To   the harbor!|");
    assert_eq!(library.read("notes/walk.md", cx), THEIRS);
}

#[gpui::test]
fn nothing_is_written_until_one_version_is_chosen(cx: &mut TestAppContext) {
    let (library, cx) = open_with_conflict(cx);
    cx.simulate_input("?");
    cx.simulate_keystrokes("cmd-s");
    wait(&library, 20_000, cx);
    go_to(&library, "notes/harbor", cx);
    library.settle(cx);
    assert_eq!(library.read("notes/walk.md", cx), THEIRS);
    assert_eq!(route(&library, cx), Route::Note("notes/walk".into()));
    assert!(!offered(cx).is_empty());
}

#[gpui::test]
fn keeping_mine_replaces_the_other_version(cx: &mut TestAppContext) {
    let (library, cx) = open_with_conflict(cx);
    choose(&library, "Keep mine", cx);
    assert_eq!(library.read("notes/walk.md", cx), mine());
    assert_eq!(offered(cx), [""; 0]);
}

#[gpui::test]
fn keeping_mine_asks_again_when_it_changed_once_more(cx: &mut TestAppContext) {
    let (library, cx) = open_with_conflict(cx);
    let newer = THEIRS.replace("New", "Newer");
    std::fs::write(library.path("notes/walk.md", cx), &newer).unwrap();
    choose(&library, "Keep mine", cx);
    assert_eq!(library.read("notes/walk.md", cx), newer);
    assert!(offered(cx).contains(&"Keep mine"));
    choose(&library, "Keep mine", cx);
    assert_eq!(library.read("notes/walk.md", cx), mine());
}

#[gpui::test]
fn the_other_version_can_be_used_and_undone(cx: &mut TestAppContext) {
    let (library, cx) = open_with_conflict(cx);
    choose(&library, "Use the other version", cx);
    assert_eq!(offered(cx), [""; 0]);
    let editor = library.editor(cx);
    let document =
        |cx: &mut VisualTestContext| editor.read_with(cx, |editor, _| editor.document().write());
    assert_eq!(document(cx), THEIRS);
    wait(&library, 20_000, cx);
    assert_eq!(library.read("notes/walk.md", cx), THEIRS);
    cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(document(cx), mine());
    wait(&library, 1_100, cx);
    assert_eq!(library.read("notes/walk.md", cx), mine());
}

#[gpui::test]
fn both_versions_can_be_kept(cx: &mut TestAppContext) {
    let (library, cx) = open_with_conflict(cx);
    choose(&library, "Keep both", cx);
    assert_eq!(library.read("notes/walk.md", cx), THEIRS);
    assert_eq!(library.read("notes/walk (my version).md", cx), mine());
    assert_eq!(offered(cx), [""; 0]);
    assert_eq!(route(&library, cx), Route::Note("notes/walk".into()));
    library.app.read_with(cx, |app, _| {
        let library = app.library_state.snapshot().unwrap();
        assert!(library.note_by_id("notes/walk (my version)").is_some());
    });
}

#[gpui::test]
fn a_note_deleted_elsewhere_offers_to_save_it_as_new(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    type_at(&library, "harbor|", "!", cx);
    let client = library.session.client();
    let source = client.read_source("notes/walk").unwrap();
    client
        .delete_source(DeleteSourceInput {
            note_id: source.note_id,
            source_file: source.source_file,
            expected_revision: source.revision,
        })
        .unwrap();
    library.settle(cx);
    assert_eq!(offered(cx), ["Save as a new note", "Discard"]);
    assert_eq!(shown(&library.editor(cx), cx), "To   the harbor!|");
    choose(&library, "Save as a new note", cx);
    assert_eq!(library.read("notes/walk.md", cx), mine());
    assert_eq!(offered(cx), [""; 0]);
    type_at(&library, "harbor!|", "?", cx);
    wait(&library, 1_100, cx);
    assert!(library.read("notes/walk.md", cx).contains("harbor!?\n"));
}

#[gpui::test]
fn a_rejected_project_transaction_offers_to_retry_the_local_draft(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    // Let the editor replace its source, then fail the project scan.
    let blocker = library.path("unsupported-link", cx);
    std::os::unix::fs::symlink("missing", &blocker).unwrap();
    type_at(&library, "harbor|", "!", cx);
    wait(&library, 1_100, cx);
    assert_eq!(library.read("notes/walk.md", cx), WALK);
    assert_eq!(offered(cx), ["Try again"]);
    std::fs::remove_file(blocker).unwrap();
    choose(&library, "Try again", cx);
    assert_eq!(offered(cx), [""; 0]);
    assert_eq!(library.read("notes/walk.md", cx), mine());
}

#[gpui::test]
fn a_failed_save_offers_to_try_again(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    let locked = Locked::new(&library, cx);
    type_at(&library, "harbor|", "!", cx);
    wait(&library, 1_100, cx);
    assert_eq!(offered(cx), ["Try again"]);
    drop(locked);
    choose(&library, "Try again", cx);
    assert_eq!(offered(cx), [""; 0]);
    assert_eq!(library.read("notes/walk.md", cx), mine());
}

#[gpui::test]
fn shared_typing_keeps_the_caret_and_only_undoes_local_text(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, cx);
    library
        .app
        .update(cx, |app, _| app.project_cloud.simulate_linked_project());
    type_at(&library, "harbor|", "!", cx);
    let theirs = WALK.replace("To   the", "Near the");
    change_elsewhere(&library, &theirs, cx);
    assert!(offered(cx).is_empty());
    assert_eq!(shown(&library.editor(cx), cx), "Near the harbor!|");
    wait(&library, 180, cx);
    assert_eq!(
        library.read("notes/walk.md", cx),
        theirs.replace("harbor", "harbor!")
    );
    cx.simulate_keystrokes("cmd-z cmd-z");
    wait(&library, 180, cx);
    assert_eq!(library.read("notes/walk.md", cx), theirs);
    type_at(&library, "harbor|", "!", cx);
    change_elsewhere(&library, &theirs.replace("harbor", "harbor?"), cx);
    assert!(offered(cx).contains(&"Keep both"));
    assert_eq!(shown(&library.editor(cx), cx), "Near the harbor!|");
}

#[gpui::test]
fn live_carets_stay_in_their_note_and_do_not_move_the_local_selection(cx: &mut TestAppContext) {
    use castle_runtime::{LivePeer, LiveView, NoteCaret};
    let (library, cx) = open_in_app(WALK, cx);
    let editor = library.editor(cx);
    type_at(&library, "harbor|", "é", cx);
    library.settle(cx);
    let selection = editor.read_with(cx, |editor, _| editor.state.selection());
    let caret = library.app.read_with(cx, |app, cx| {
        let open = app.open_note.as_ref().unwrap();
        assert!(open.live_caret("notes/other", cx).is_none());
        open.live_caret("notes/walk", cx).unwrap()
    });
    assert_eq!(caret.offset, selection.head.offset);
    library.app.update(cx, |app, cx| {
        app.project_cloud.peers = ["notes/walk", "notes/other"]
            .into_iter()
            .map(|id| LivePeer {
                id: id.into(),
                label: "iPad".into(),
                device: None,
                view: LiveView::Note {
                    id: id.into(),
                    caret: Some(NoteCaret {
                        offset: caret.offset - 1,
                        ..caret
                    }),
                },
            })
            .collect();
        cx.notify();
    });
    library.settle(cx);
    editor.read_with(cx, |editor, _| {
        assert_eq!(editor.peers.len(), 1);
        assert_eq!(editor.state.selection(), selection);
        assert_eq!(
            editor
                .peer_position(editor.peers[0].0)
                .unwrap()
                .position
                .offset,
            caret.offset - 2
        );
        assert!(
            editor
                .peer_position(NoteCaret {
                    block: usize::MAX,
                    ..caret
                })
                .is_none()
        );
    });
    library.app.update(cx, |app, cx| {
        app.project_cloud.peers.clear();
        cx.notify();
    });
    library.settle(cx);
    assert!(editor.read_with(cx, |editor, _| editor.peers.is_empty()));
}
