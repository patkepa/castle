//! Saving notes, and what happens to their files meanwhile.

use std::time::Duration;

use castle_runtime::{Content, NoteDocument, SourceDocument};
use gpui::{Focusable, Modifiers, TestAppContext, VisualTestContext};

use super::{
    Library,
    input::{click, place, point_at, shown},
    open_in_app,
};
use crate::ui::note_editor::{
    saving::{SaveError, Saving},
    session::write_note,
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
    let (library, cx) = open_in_app(WALK, true, cx);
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
    let (library, cx) = open_in_app(WALK, true, cx);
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
    let (library, cx) = open_in_app(WALK, true, cx);
    type_at(&library, "harbor|", "!", cx);
    cx.simulate_keystrokes("cmd-s");
    library.settle(cx);
    assert!(library.read("notes/walk.md", cx).contains("harbor!"));
}

#[gpui::test]
fn losing_focus_saves_at_once(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, true, cx);
    type_at(&library, "harbor|", "!", cx);
    cx.deactivate_window();
    library.settle(cx);
    assert!(library.read("notes/walk.md", cx).contains("harbor!"));
}

#[gpui::test]
fn typing_goes_on_during_a_save(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(WALK, true, cx);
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
    let (library, cx) = open_in_app(WALK, true, cx);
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
    let result = write_note(&client, "notes/walk".into(), &ticket, &document);
    assert_eq!(result, Err(SaveError::Unfaithful));
    assert_eq!(library.read("notes/walk.md", cx), WALK);
    saving.finish(ticket, result);
    saving.save_anyway();
    let ticket = saving.begin(now).unwrap();
    assert!(write_note(&client, "notes/walk".into(), &ticket, &document).is_ok());
    assert!(
        library
            .read("notes/walk.md", cx)
            .contains("To   the harbor")
    );
}
