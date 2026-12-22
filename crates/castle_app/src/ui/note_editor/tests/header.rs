use super::{
    Library,
    input::{click, shown, written},
    open_in_app,
};
use gpui::{Focusable, Modifiers, TestAppContext, VisualTestContext};

const SOURCE: &str = "---\ntitle: 'Walk' # keep\n---\n# Walk\n\nBody\n";

fn press(label: &'static str, cx: &mut VisualTestContext) {
    cx.update(|window, _| window.activate_window());
    let bounds = cx
        .debug_bounds(label)
        .unwrap_or_else(|| panic!("missing {label}"));
    click(bounds.center(), 1, Modifiers::default(), cx);
}

#[gpui::test]
fn renaming_keeps_links_by_title_working(cx: &mut TestAppContext) {
    use castle_runtime::{ResolvedNoteLink, SaveSourceInput};
    let (library, cx) = open_in_app(&SOURCE.replace("Walk", "Old Name"), true, cx);
    let client = library.session.client();
    let other = client.read_source("notes/harbor").unwrap();
    client
        .save_source(SaveSourceInput {
            note_id: other.note_id,
            source_file: other.source_file,
            markdown: "# Harbor\n\nSee [[Old Name]].\n".into(),
            expected_revision: other.revision,
        })
        .unwrap();
    library.settle(cx);
    press("note-title", cx);
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("New");
    cx.simulate_input(" Name");
    cx.simulate_keystrokes("cmd-s");
    library.settle(cx);
    assert!(
        library
            .read("notes/walk.md", cx)
            .contains("aliases: [Old Name]")
    );
    library.app.read_with(cx, |app, _| {
        let snapshot = app.library_state.snapshot().unwrap();
        let resolved = snapshot.resolve_note_link("Old Name", false, "notes/harbor.md");
        assert!(
            matches!(resolved, Some(ResolvedNoteLink::Note { title,.. }) if title == "New Name")
        );
    });
}

#[gpui::test]
fn a_long_title_wraps(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(SOURCE, true, cx);
    let height = cx.debug_bounds("note-title").unwrap().size.height;
    press("note-title", cx);
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input(&"A long title ".repeat(9));
    library.settle(cx);
    assert!(cx.debug_bounds("note-title").unwrap().size.height > height);
}

fn title(library: &Library, cx: &mut VisualTestContext) -> String {
    library.editor(cx).read_with(cx, |editor, cx| {
        editor
            .header
            .as_ref()
            .unwrap()
            .title
            .read(cx)
            .value()
            .to_string()
    })
}

#[gpui::test]
fn the_title_shows_once_and_saves_in_both_places(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(SOURCE, true, cx);
    let editor = library.editor(cx);
    assert_eq!(title(&library, cx), "Walk");
    assert_eq!(shown(&editor, cx), "|Body");
    press("note-title", cx);
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("Harbor");
    cx.simulate_keystrokes("cmd-s");
    library.settle(cx);
    assert_eq!(
        library.read("notes/walk.md", cx),
        SOURCE.replace("Walk", "Harbor")
    );
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(title(&library, cx), "Walk");
    cx.simulate_keystrokes("cmd-shift-z enter cmd-z");
    assert_eq!(written(&editor, cx), SOURCE);
}

#[gpui::test]
fn enter_and_down_go_to_the_body_and_up_comes_back(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(SOURCE, true, cx);
    let editor = library.editor(cx);
    press("note-title", cx);
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| assert!(editor.focus_handle(cx).is_focused(window)));
    cx.simulate_keystrokes("up");
    cx.simulate_input("!");
    assert_eq!(title(&library, cx), "Walk!");
    cx.simulate_keystrokes("down");
    cx.simulate_input("A");
    assert_eq!(shown(&editor, cx), "A|Body");
}

#[gpui::test]
fn an_empty_title_comes_back_when_left(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(SOURCE, true, cx);
    press("note-title", cx);
    cx.simulate_keystrokes("cmd-a backspace enter");
    library.settle(cx);
    assert_eq!(title(&library, cx), "Walk");
    assert_eq!(written(&library.editor(cx), cx), SOURCE);
}

#[gpui::test]
fn a_new_note_opens_with_the_cursor_in_its_body(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(SOURCE, true, cx);
    let new = library
        .session
        .client()
        .create_titled_note("notes".into(), "Brand new".into())
        .unwrap();
    library
        .app
        .update(cx, |app, cx| app.open_created_note(new.note_id, cx));
    library.settle(cx);
    cx.simulate_input("Start");
    assert_eq!(shown(&library.editor(cx), cx), "Start|");
    assert_eq!(title(&library, cx), "Brand new");
}
