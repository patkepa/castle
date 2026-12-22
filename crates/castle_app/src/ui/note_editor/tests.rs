use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use castle_app::SessionLauncher;
use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
use gpui::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use gpui_kit::base::text::editor_host::Caret;

use super::{
    NoteEditor, UnifiedNotes,
    blocks::{Host, leaf_key},
};
use crate::{route::Route, ui::CastleApp};

pub(super) mod input;

/// The note that was last opened in the app.
pub(super) struct Opened(pub(super) Entity<NoteEditor>);

impl gpui::Global for Opened {}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn open_sized<'a>(
    markdown: &str,
    width: f32,
    height: f32,
    cx: &'a mut TestAppContext,
) -> (Entity<NoteEditor>, &'a mut VisualTestContext) {
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    let markdown = markdown.to_owned();
    let (editor, cx) =
        cx.add_window_view(|_, cx| NoteEditor::new(&markdown, Host::detached("notes/a.md"), cx));
    cx.simulate_resize(size(px(width), px(height)));
    draw(cx);
    draw(cx);
    (editor, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

/// Every text of the note, with how many lines it takes up. Panics when one
/// was not laid out as a whole.
fn lines(editor: &NoteEditor) -> Vec<(String, usize)> {
    let mut lines = Vec::new();
    for block in editor.state.document().blocks() {
        for (cell, text) in block.leaves() {
            let geometry = editor
                .geometry
                .get(&leaf_key(block.id(), cell))
                .unwrap_or_else(|| panic!("{text:?} was not drawn"));
            assert_eq!(geometry.len(), text.len(), "{text:?}");
            let first = geometry.position_for_caret(Caret::new(0));
            let last = geometry.position_for_caret(Caret::new(text.len()));
            assert!(last.y >= first.y, "{text:?}");
            let rows = (geometry.bounds().size.height / geometry.line_height()).round();
            lines.push((text.to_owned(), rows as usize));
        }
    }
    lines
}

fn example_notes() -> Vec<PathBuf> {
    fn collect(directory: &Path, notes: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect(&path, notes);
            } else if path.extension().is_some_and(|extension| extension == "md") {
                notes.push(path);
            }
        }
    }
    let mut notes = Vec::new();
    collect(&repository().join("examples/library"), &mut notes);
    collect(&repository().join("fixtures/markdown"), &mut notes);
    notes.sort();
    notes
}

#[gpui::test]
fn draws_every_block_of_the_example_notes(cx: &mut TestAppContext) {
    let notes = example_notes();
    assert!(notes.len() > 10);
    for note in notes {
        let source = std::fs::read_to_string(&note).unwrap();
        let (editor, cx) = open_sized(&source, 800., 40_000., cx);
        editor.read_with(cx, |editor, _| {
            assert!(!lines(editor).is_empty(), "{}", note.display());
        });
        cx.update(|window, _| window.remove_window());
    }
}

#[gpui::test]
fn draws_every_kind_of_block(cx: &mut TestAppContext) {
    let source = "\
# One **two**

Text with `code`, [a link](https://a.b), [[Note|a note]] and a footnote[^1].
A second line\\
and a third

- one
  - two

    more of two
- [ ] open
- [x] done

7. seven
7. eight

> quoted
>
> - in a quote

```rust
fn main() {

}
```

| a | b |
| - | -: |
| 1 | |

---

<div>raw</div>

[hidden]: https://a.b

[^1]: The footnote.

    More of it.
";
    let (editor, cx) = open_sized(source, 800., 4_000., cx);
    editor.read_with(cx, |editor, _| {
        let lines = lines(editor);
        let count = |text: &str| {
            let found = lines.iter().find(|(line, _)| line.starts_with(text));
            found.unwrap_or_else(|| panic!("{text:?} in {lines:?}")).1
        };
        assert_eq!(count("One two"), 1);
        assert_eq!(count("Text with"), 3);
        assert_eq!(count("fn main"), 3);
        assert_eq!(count("more of two"), 1);
        assert_eq!(count("<div>"), 1);
        assert!(!lines.iter().any(|(line, _)| line.contains("hidden")));
    });
}

#[gpui::test]
fn lines_wrap_through_bold_text_and_links(cx: &mut TestAppContext) {
    let plain = "Alex and Sofia walked from the harbor steps to the pocket garden and back \
        again before the rain. "
        .repeat(4);
    let formatted = plain
        .replace("Sofia walked from", "**Sofia walked from**")
        .replace("harbor steps to the", "[harbor steps to the](/x)");
    let (editor, cx) = open_sized(&format!("{plain}\n\n{formatted}\n"), 464., 4_000., cx);
    editor.read_with(cx, |editor, _| {
        let lines = lines(editor);
        assert!(lines[0].1 > 4);
        assert!(lines[1].1.abs_diff(lines[0].1) <= 1, "{lines:?}");
    });
}

#[gpui::test]
fn lists_and_footnotes_are_numbered_as_markdown_counts_them(cx: &mut TestAppContext) {
    let source = "a[^late] b[^early]\n\n3. three\n3. four\n   1. one\n3. five\n\n[^early]: E\n\n[^late]: L\n\n[^LATE]: x\n";
    let (editor, cx) = open_sized(source, 800., 2_000., cx);
    editor.read_with(cx, |editor, _| {
        let label = |text: &str| {
            let blocks = editor.state.document().blocks();
            let block = blocks
                .iter()
                .find(|block| block.text().is_some_and(|it| it.text == text))
                .unwrap();
            let level = block.containers().len() - 1;
            editor.numbering.label(block, level)
        };
        assert_eq!(["three", "four", "five"].map(label), ["3.", "4.", "5."]);
        assert_eq!(label("one"), "1.");
        assert_eq!(["L", "E"].map(label), ["1.", "2."]);
    });
}

/// Opens a library with one note, and that note in it.
fn open_in_app<'a>(
    source: &str,
    cx: &'a mut TestAppContext,
) -> (
    Entity<CastleApp>,
    &'a mut VisualTestContext,
    (tempfile::TempDir, LibrarySession),
) {
    let temp = tempfile::tempdir().unwrap();
    let library = temp.path().join("library");
    let cache = temp.path().join("cache");
    std::fs::create_dir_all(library.join("notes")).unwrap();
    std::fs::write(library.join("notes/walk.md"), source).unwrap();
    std::fs::write(library.join("notes/harbor.md"), "# Harbor\n\nBoats.\n").unwrap();
    let project = crate::ui::import_test_project(&library);
    let (session, events) =
        LibrarySession::spawn(LibrarySessionOptions::new(&project, repository(), &cache));
    let ready = loop {
        let event = events.recv_timeout(Duration::from_secs(30)).unwrap();
        if matches!(event, RuntimeEvent::LibraryReady { .. }) {
            break event;
        }
    };
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    let mut content = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| {
            let mut app = CastleApp::new(
                SessionLauncher::new(repository(), &cache),
                Ok(vec![]),
                Ok(None),
                cx,
            );
            app.library_chooser_visible = false;
            app.library_state.activate(session.epoch());
            app.library_state.apply(ready);
            app.client = Some(session.client());
            app.route = Route::Note("notes/walk".into());
            app
        });
        content = Some(app.clone());
        gpui_kit::base::Root::new(app, window, cx)
    });
    cx.simulate_resize(size(px(1240.), px(1000.)));
    draw(cx);
    draw(cx);
    (content.unwrap(), cx, (temp, session))
}

#[gpui::test]
fn the_new_view_shows_only_when_asked_for(cx: &mut TestAppContext) {
    let (app, cx, _library) = open_in_app("# Walk\n\nTo the [[harbor]].\n", cx);
    assert!(cx.debug_bounds("note-editor").is_none());
    cx.update(|_, cx| cx.set_global(UnifiedNotes));
    app.update(cx, |_, cx| cx.notify());
    draw(cx);
    assert!(cx.debug_bounds("note-editor").is_some());
}
