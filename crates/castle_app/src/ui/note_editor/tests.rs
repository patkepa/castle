use std::{
    path::{Path, PathBuf},
    sync::mpsc::Receiver,
    time::Duration,
};

use castle_app::SessionLauncher;
use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
use gpui::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
use gpui_kit::base::text::editor_host::Caret;

use super::{
    NoteEditor,
    blocks::{Host, leaf_key},
};
use crate::{
    route::Route,
    ui::{CastleApp, form_factor::FormFactor},
};

mod accessibility;
mod header;
mod ink;
mod input;
mod menus;
mod records;
mod saving;
mod touch;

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
# Title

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
fn bullets_keep_a_short_hanging_indent_through_nested_items(cx: &mut TestAppContext) {
    let source = "Intro\n\n- First\n  - Nested\n\n    More detail\n- Second\n\nAfter\n\nNext\n";
    let (editor, cx) = open_sized(source, 360., 800., cx);
    editor.read_with(cx, |editor, _| {
        let blocks = editor.document().blocks();
        let bounds = |i: usize| editor.geometry[&leaf_key(blocks[i].id(), None)].bounds();
        let [intro, first, nested, detail, second, after, next] = [0, 1, 2, 3, 4, 5, 6].map(bounds);

        let indent = first.left() - intro.left();
        use crate::ui::reading;
        assert_eq!(indent, px(reading::ITEM_INDENT));
        assert_eq!(nested.left(), first.left() + indent);
        assert_eq!(detail.left(), nested.left());
        assert_eq!(second.left(), first.left());
        assert_eq!(after.left(), intro.left());

        assert_eq!(nested.top() - first.bottom(), px(reading::ITEM_GAP));
        assert_eq!(first.top() - intro.bottom(), px(reading::PARAGRAPH_GAP));
        assert_eq!(after.top() - second.bottom(), px(reading::LIST_GAP));
        assert_eq!(next.top() - after.bottom(), px(reading::PARAGRAPH_GAP));
    });
}

#[gpui::test]
fn typing_three_dashes_draws_a_rule_and_undo_restores_the_text(cx: &mut TestAppContext) {
    let (editor, cx) = input::open("", cx);
    cx.simulate_input("Before");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("---");
    draw(cx);
    let before = editor.read_with(cx, |editor, _| {
        let block = &editor.document().blocks()[0];
        editor.geometry[&leaf_key(block.id(), None)].bounds()
    });
    let rule = cx.debug_bounds("note-horizontal-rule").unwrap();
    assert_eq!(rule.left(), before.left());
    assert_eq!(
        rule.right(),
        cx.debug_bounds("note-editor").unwrap().right() - before.left()
    );
    assert_eq!(rule.size.height, px(1.));
    assert_eq!(input::shown(&editor, cx), "|");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(input::shown(&editor, cx), "---|");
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

/// A library with `notes/walk.md` and `notes/harbor.md`, open in the app.
pub(super) struct Library {
    pub(super) app: Entity<CastleApp>,
    pub(super) session: LibrarySession,
    pub(super) events: Receiver<RuntimeEvent>,
    _files: tempfile::TempDir,
}

impl Library {
    /// Where a file of the library is.
    pub(super) fn path(&self, file: &str, cx: &mut VisualTestContext) -> PathBuf {
        self.app.read_with(cx, |app, _| {
            app.library_state
                .snapshot()
                .unwrap()
                .library_root()
                .join(file)
        })
    }

    pub(super) fn read(&self, file: &str, cx: &mut VisualTestContext) -> String {
        std::fs::read_to_string(self.path(file, cx)).unwrap()
    }

    /// Lets everything finish that was started, and draws.
    pub(super) fn settle(&self, cx: &mut VisualTestContext) {
        for _ in 0..4 {
            cx.run_until_parked();
            while let Ok(event) = self.events.try_recv() {
                self.app
                    .update(cx, |app, cx| app.apply_runtime_event(event, cx));
            }
            draw(cx);
        }
    }

    pub(super) fn editor(&self, cx: &mut VisualTestContext) -> Entity<NoteEditor> {
        self.app.read_with(cx, |app, _| {
            let open = app.open_note.as_ref().expect("an open note");
            open.editor().expect("a note that was read").clone()
        })
    }
}

/// Opens `notes/walk.md` through the same route as the Library.
pub(super) fn open_in_app<'a>(
    source: &str,
    cx: &'a mut TestAppContext,
) -> (Library, &'a mut VisualTestContext) {
    open_file("notes/walk.md", "notes/walk", source, cx)
}

fn open_file<'a>(
    path: &str,
    id: &str,
    source: &str,
    cx: &'a mut TestAppContext,
) -> (Library, &'a mut VisualTestContext) {
    open_in_layout(path, id, source, FormFactor::Desktop, cx)
}

fn open_in_layout<'a>(
    path: &str,
    id: &str,
    source: &str,
    layout: FormFactor,
    cx: &'a mut TestAppContext,
) -> (Library, &'a mut VisualTestContext) {
    let temp = tempfile::tempdir().unwrap();
    let library = temp.path().join("library");
    let cache = temp.path().join("cache");
    std::fs::create_dir_all(library.join("notes")).unwrap();
    let file = library.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, source).unwrap();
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
            let mut app = CastleApp::with_layout(
                SessionLauncher::new(repository(), &cache),
                Ok(vec![]),
                Ok(None),
                layout,
                cx,
            );
            app.library_chooser_visible = false;
            app.library_state.activate(session.epoch());
            app.library_state.apply(ready);
            app.client = Some(session.client());
            app.navigate(Route::Note(id.into()), cx);
            app
        });
        content = Some(app.clone());
        gpui_kit::base::Root::new(app, window, cx)
    });
    cx.simulate_resize(size(px(1240.), px(1000.)));
    let library = Library {
        app: content.unwrap(),
        session,
        events,
        _files: temp,
    };
    library.settle(cx);
    (library, cx)
}

#[gpui::test]
fn returning_to_library_resumes_typing_in_a_new_paragraph(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app("# Walk\n\nInto town.\n\nLast stop.\n", cx);
    input::place(&library.editor(cx), "In|to town.", cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("Go 🚲 ");

    header::press("app-tasks", cx);
    library.settle(cx);
    assert_eq!(
        library.app.read_with(cx, |app, _| app.route.clone()),
        Route::Tasks
    );
    header::press("app-library", cx);
    library.settle(cx);

    let editor = library.editor(cx);
    assert_eq!(input::shown(&editor, cx), "Go 🚲 |to town.");
    cx.simulate_input("back ");
    assert_eq!(input::shown(&editor, cx), "Go 🚲 back |to town.");
}

#[gpui::test]
fn returning_to_library_keeps_the_empty_paragraph_between_two_others(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app("# Walk\n\nStart.\n\nFinish.\n", cx);
    input::place(&library.editor(cx), "Start.|", cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(input::shown(&library.editor(cx), cx), "|");
    header::press("app-tasks", cx);
    library.settle(cx);
    header::press("app-library", cx);
    library.settle(cx);

    let editor = library.editor(cx);
    assert_eq!(input::shown(&editor, cx), "|");
    cx.simulate_input("Stop.");
    assert_eq!(
        input::written(&editor, cx),
        "# Walk\n\nStart.\n\nStop.\n\nFinish.\n"
    );
}

#[gpui::test]
fn switching_note_tabs_keeps_each_selection(cx: &mut TestAppContext) {
    use crate::ui::top_bar::tests::drag_into_tabs;

    let (library, cx) = open_in_app("# Walk\n\n| A | B |\n| - | - |\n| Left | Right |\n", cx);
    drag_into_tabs(cx, "note-toolbar");
    let editor = library.editor(cx);
    let at = input::point_at(&editor, "ht", cx);
    input::click(at, 1, Default::default(), cx);
    cx.simulate_keystrokes("shift-left shift-left");
    assert_eq!(input::shown(&editor, cx), "R|ig^ht");
    library.app.update(cx, |app, cx| {
        app.navigate(Route::Note("notes/harbor".into()), cx);
    });
    library.settle(cx);
    drag_into_tabs(cx, "note-toolbar");
    input::place(&library.editor(cx), "Boa|ts", cx);

    for expected in ["R|ig^ht", "Boa|ts."] {
        cx.simulate_keystrokes("ctrl-tab");
        library.settle(cx);
        assert_eq!(input::shown(&library.editor(cx), cx), expected);
    }
}

#[gpui::test]
fn back_restores_the_reading_position_in_an_editable_note(cx: &mut TestAppContext) {
    use crate::ui::route_history::HistoryDirection;
    let (library, cx) = open_in_app(
        &format!("# Walk\n\n{}", "Over the bridge.\n\n".repeat(90)),
        cx,
    );
    let editor = library.editor(cx);
    editor.update(cx, |editor, cx| {
        editor.list.scroll_to(gpui::ListOffset {
            item_ix: 32,
            offset_in_item: px(6.),
        });
        cx.notify();
    });
    library.settle(cx);
    let before = editor.read_with(cx, |editor, _| editor.list.logical_scroll_top());
    assert_eq!(before.item_ix, 32);
    library
        .app
        .update(cx, |app, cx| app.navigate(Route::Tasks, cx));
    library.settle(cx);
    cx.update(|window, cx| {
        library.app.update(cx, |app, cx| {
            app.traverse_route_history(HistoryDirection::Back, window, cx)
        });
    });
    library.settle(cx);
    assert_eq!(
        library
            .editor(cx)
            .read_with(cx, |editor, _| editor.list.logical_scroll_top()),
        before
    );
}

#[gpui::test]
fn a_search_passage_scrolls_and_highlights_without_selecting_or_editing(cx: &mut TestAppContext) {
    let source = format!(
        "# Walk\n\n{}A quiet garden.\n\n{}",
        "Over the bridge.\n\n".repeat(52),
        "Onward.\n\n".repeat(50)
    );
    let (library, cx) = open_in_app(&source, cx);
    let editor = library.editor(cx);
    let before = editor.read_with(cx, |editor, _| editor.state.selection());
    cx.update(|_, cx| cx.set_reduce_motion(false));
    library
        .app
        .update(cx, |app, cx| app.reveal_search_passage("GARDEN".into(), cx));
    cx.run_until_parked();
    editor.read_with(cx, |editor, _| {
        assert!(editor.list.logical_scroll_top().item_ix > 40);
        assert_eq!(editor.state.selection(), before);
    });
    assert!(cx.debug_bounds("note-jump-highlight").is_some());
    assert_eq!(library.read("notes/walk.md", cx), source);
}

#[gpui::test]
fn heading_jumps_highlight_the_destination_without_editing_the_note(cx: &mut TestAppContext) {
    let source = "# Walk\n\nSome text.\n\n## Harbor\n\nMore text.\n";
    let (library, cx) = open_in_app(source, cx);
    let editor = library.editor(cx);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    editor.update(cx, |editor, cx| editor.jump_to("harbor", cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("note-jump-highlight").is_some());
    crate::ui::motion::advance_frame(cx, 800);
    assert!(cx.debug_bounds("note-jump-highlight").is_none());
    cx.update(|_, cx| cx.set_reduce_motion(true));
    editor.update(cx, |editor, cx| editor.jump_to("harbor", cx));
    cx.run_until_parked();
    assert!(cx.debug_bounds("note-jump-highlight").is_none());
    assert_eq!(library.read("notes/walk.md", cx), source);
}

#[gpui::test]
fn markdown_opens_in_place_and_bundled_help_stays_in_the_reader(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app("# Walk\n\nTo the [[harbor]].\n", cx);
    assert!(cx.debug_bounds("note-editor").is_some());
    library.app.update(cx, |app, cx| {
        app.navigate(Route::Note(crate::ui::markdown_help::NOTE_ID.into()), cx);
    });
    library.settle(cx);
    assert!(cx.debug_bounds("note-editor").is_none());
    library.app.read_with(cx, |app, _| {
        assert!(app.open_note.is_none());
        assert!(app.editor.is_none());
    });
    library.app.update(cx, |app, cx| {
        app.navigate(Route::Note("notes/harbor".into()), cx);
    });
    library.settle(cx);
    assert!(cx.debug_bounds("note-editor").is_some());
}

#[gpui::test]
fn customizing_help_opens_the_project_copy_in_place(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app("# Walk\n", cx);
    cx.update(|window, cx| {
        library
            .app
            .update(cx, |app, cx| app.open_markdown_help(window, cx));
    });
    library.settle(cx);
    assert!(!library.path("notes/castle_help.md", cx).exists());
    cx.update(|window, cx| {
        library.app.update(cx, |app, cx| {
            assert!(app.showing_bundled_help());
            app.start_editing(window, cx);
        });
    });
    library.settle(cx);
    assert!(cx.debug_bounds("note-editor").is_some());
    assert!(library.path("notes/castle_help.md", cx).exists());
    library.app.read_with(cx, |app, _| {
        assert!(!app.showing_bundled_help());
        assert!(app.editor.is_none());
    });
}

#[gpui::test]
fn source_toolbar_keeps_or_discards_only_the_unsaved_draft(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app("Saved text.\n", cx);
    cx.simulate_keystrokes("cmd-shift-e");
    library.settle(cx);
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("Work in progress");
    let press = |selector, cx: &mut VisualTestContext| {
        let bounds = cx.debug_bounds(selector).unwrap();
        cx.simulate_click(bounds.center(), Default::default());
        library.settle(cx);
    };
    press("editor-close", cx);
    press("keep-draft", cx);
    assert!(cx.debug_bounds("source-editor").is_some());
    assert!(cx.debug_bounds("discard-draft").is_none());
    press("editor-close", cx);
    press("discard-draft", cx);
    assert!(cx.debug_bounds("source-editor").is_none());
    assert_eq!(library.read("notes/walk.md", cx), "Saved text.\n");
}

#[gpui::test]
fn edit_source_saves_the_inline_draft_and_reopens_the_saved_markdown(cx: &mut TestAppContext) {
    use gpui::Focusable;

    let (library, cx) = open_in_app("Walk by the river.\n", cx);
    let editor = library.editor(cx);
    cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
    cx.simulate_input("New ");
    cx.update(|window, cx| {
        library
            .app
            .update(cx, |app, cx| app.show_page_actions(window, cx));
    });
    cx.simulate_keystrokes("enter");
    library.settle(cx);
    assert!(cx.debug_bounds("source-editor").is_some());
    assert!(cx.debug_bounds("note-editor").is_none());
    assert_eq!(
        library.read("notes/walk.md", cx),
        "New Walk by the river.\n"
    );

    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("Return by **boat**.");
    cx.simulate_keystrokes("cmd-s");
    library.settle(cx);
    cx.simulate_keystrokes("cmd-shift-e");
    library.settle(cx);
    assert!(cx.debug_bounds("source-editor").is_none());
    assert!(cx.debug_bounds("note-editor").is_some());
    assert_eq!(
        library.read("notes/walk.md", cx).trim(),
        "Return by **boat**."
    );
}

#[gpui::test]
fn mdx_stays_in_the_reader_even_on_the_edit_shortcut(cx: &mut TestAppContext) {
    let source = "# Trip\n\nRead this.\n";
    let (library, cx) = open_file("notes/trip.mdx", "notes/trip", source, cx);
    cx.update(|window, cx| {
        library.app.update(cx, |app, cx| {
            assert!(
                app.library_state
                    .snapshot()
                    .unwrap()
                    .note_by_id("notes/trip")
                    .is_some()
            );
            app.focus_shell(window, cx);
        });
    });
    cx.simulate_keystrokes("cmd-shift-e");
    library.settle(cx);
    assert!(cx.debug_bounds("note-editor").is_none());
    library.app.read_with(cx, |app, _| {
        assert!(app.open_note.is_none());
        assert!(app.editor.is_none());
    });
    assert_eq!(library.read("notes/trip.mdx", cx), source);
}
