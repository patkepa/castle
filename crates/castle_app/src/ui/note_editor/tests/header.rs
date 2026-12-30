use super::{
    Library,
    input::{click, shown, written},
    open_in_app,
};
use gpui::{Focusable, Modifiers, TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt;

const SOURCE: &str = "---\ntitle: 'Walk' # keep\n---\n# Walk\n\nBody\n";

pub(super) fn press(label: &'static str, cx: &mut VisualTestContext) {
    cx.update(|window, _| window.activate_window());
    let bounds = cx
        .debug_bounds(label)
        .unwrap_or_else(|| panic!("missing {label}"));
    click(bounds.center(), 1, Modifiers::default(), cx);
}

#[gpui::test]
fn a_short_note_hides_an_empty_outline_and_keeps_its_path_in_properties(cx: &mut TestAppContext) {
    let (_library, cx) = open_in_app("A short note without a heading.\n", cx);
    assert!(cx.debug_bounds("note-editor").is_some());
    assert!(cx.debug_bounds("note-outline").is_none());
    assert!(cx.debug_bounds("note-file-path").is_none());
    press("note-properties", cx);
    cx.run_until_parked();
    assert!(cx.debug_bounds("note-file-path").is_some());
}

#[gpui::test]
fn renaming_keeps_links_by_title_working(cx: &mut TestAppContext) {
    use castle_runtime::{ResolvedNoteLink, SaveSourceInput};
    let (library, cx) = open_in_app(&SOURCE.replace("Walk", "Old Name"), cx);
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
    let (library, cx) = open_in_app(SOURCE, cx);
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
    let (library, cx) = open_in_app(SOURCE, cx);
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
    let (library, cx) = open_in_app(SOURCE, cx);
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
    let (library, cx) = open_in_app(SOURCE, cx);
    press("note-title", cx);
    cx.simulate_keystrokes("cmd-a backspace enter");
    library.settle(cx);
    assert_eq!(title(&library, cx), "Walk");
    assert_eq!(written(&library.editor(cx), cx), SOURCE);
}

#[gpui::test]
fn a_new_note_opens_with_the_cursor_in_its_body(cx: &mut TestAppContext) {
    use crate::{route::Route, ui::library_creation::EntryKind};
    let (library, cx) = open_in_app(SOURCE, cx);
    cx.update(|window, cx| {
        library.app.update(cx, |app, cx| {
            app.navigate(Route::browse("notes", Vec::new()), cx);
            app.open_library_creation(EntryKind::Note, window, cx);
        });
    });
    library.settle(cx);
    cx.simulate_input("Brand new");
    cx.simulate_keystrokes("enter");
    library.settle(cx);
    cx.simulate_input("Start");
    assert_eq!(shown(&library.editor(cx), cx), "Start|");
    assert_eq!(title(&library, cx), "Brand new");
}

pub(super) fn replace(label: &'static str, text: &str, cx: &mut VisualTestContext) {
    press(label, cx);
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input(text);
}

#[gpui::test]
fn tags_can_be_added_suggested_and_removed(cx: &mut TestAppContext) {
    let source = "---\ntags:\n  - walk\n---\n# Walk\n\nBody\n";
    let (library, cx) = open_in_app(source, cx);
    let client = library.session.client();
    let other = client.read_source("notes/harbor").unwrap();
    client
        .save_source(castle_runtime::SaveSourceInput {
            note_id: other.note_id,
            source_file: other.source_file,
            expected_revision: other.revision,
            markdown: "---\ntags: [harbor, walk]\n---\n# Harbor\n".into(),
        })
        .unwrap();
    library.settle(cx);
    press("note-add-tag", cx);
    assert!(cx.debug_bounds("note-suggest-walk").is_none());
    press("note-suggest-harbor", cx);
    cx.simulate_input("#morning,");
    cx.simulate_input("sunrise");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("seaside");
    press("note-add-tag", cx);
    assert!(cx.debug_bounds("note-remove-tag-0").is_none());
    press("note-add-tag", cx);
    press("note-remove-tag-0", cx);
    library.app.update(cx, |app, cx| app.save_open_note(cx));
    library.settle(cx);
    assert_eq!(
        library.read("notes/walk.md", cx),
        source.replace(
            "  - walk",
            "  - harbor\n  - morning\n  - sunrise\n  - seaside"
        )
    );
}

#[gpui::test]
fn properties_start_collapsed_and_each_kind_is_editable(cx: &mut TestAppContext) {
    let source = "---\ncaption: 'Sea'  # keep\nsteps: 12\nday: 2026-10-10\ndone: false\npeople: ['Alex, Jr.', Kim]\n---\n# Walk\n\nBody\n";
    let (library, cx) = open_in_app(source, cx);
    assert!(cx.debug_bounds("note-field-caption").is_none());
    press("note-properties", cx);
    replace("note-input-caption", "Sky", cx);
    replace("note-input-steps", "3.50", cx);
    replace("note-input-day", "2026-12-24", cx);
    press("note-switch-done", cx);
    replace("note-input-people item 2", "Jo", cx);
    cx.simulate_keystrokes("cmd-s");
    library.settle(cx);
    let expected = source
        .replace("Sea", "Sky")
        .replace("steps: 12", "steps: 3.50")
        .replace("10-10", "12-24")
        .replace("false", "true")
        .replace("Kim", "Jo");
    assert_eq!(library.read("notes/walk.md", cx), expected);
}

#[gpui::test]
fn a_new_property_can_be_added_edited_removed_and_restored(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app("# Walk\n\nBody\n", cx);
    press("note-properties", cx);
    replace("note-property-name", "color", cx);
    cx.simulate_keystrokes("enter");
    library.settle(cx);
    cx.simulate_input("green");
    let editor = library.editor(cx);
    assert!(
        written(&editor, cx).contains("color: \"green\"\n"),
        "{}",
        written(&editor, cx)
    );
    press("note-remove-color", cx);
    assert!(!written(&editor, cx).contains("color:"));
    press("note-title", cx);
    cx.simulate_keystrokes("cmd-z");
    assert!(
        written(&editor, cx).contains("color: \"green\"\n"),
        "{}",
        written(&editor, cx)
    );
}

#[gpui::test]
fn identity_and_nested_properties_are_read_only(cx: &mut TestAppContext) {
    let source = "---\nid: notes/walk\ntype: project\nschema_version: 1\nlocation:\n  lat: 54\n---\n# Walk\n";
    let (library, cx) = open_in_app(source, cx);
    press("note-properties", cx);
    macro_rules! locked {
        ($key:literal) => {
            assert!(cx.debug_bounds(concat!("note-field-", $key)).is_some());
            assert!(cx.debug_bounds(concat!("note-input-", $key)).is_none());
            assert!(cx.debug_bounds(concat!("note-remove-", $key)).is_none());
        };
    }
    locked!("id");
    locked!("type");
    locked!("schema_version");
    locked!("location");
    assert_eq!(written(&library.editor(cx), cx), source);
}

#[gpui::test]
fn invalid_properties_leave_the_body_editable(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(SOURCE, cx);
    let invalid = "---\nx: [\n---\n# Walk\n\nBody\n";
    std::fs::write(library.path("notes/walk.md", cx), invalid).unwrap();
    library.app.update(cx, |app, cx| app.check_open_note(cx));
    library.settle(cx);
    press("note-properties", cx);
    assert!(cx.debug_bounds("note-invalid-properties").is_some());
    assert!(cx.debug_bounds("note-property-name").is_none());
    let editor = library.editor(cx);
    cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
    cx.simulate_input("A");
    assert_eq!(written(&editor, cx), invalid.replace("Body", "ABody"));
}

#[gpui::test]
fn tab_visits_tag_and_property_controls_without_indenting_the_body(cx: &mut TestAppContext) {
    let source = "---\ntags: [morning]\ncolor: blue\n---\n# Walk\n\nBody\n";
    let (library, cx) = open_in_app(source, cx);
    cx.simulate_accessibility_activation();
    library.settle(cx);
    press("note-title", cx);
    let mut previous = cx.update(|window, cx| window.focused(cx));
    for label in ["Notes", "Edit tags", "Expand properties"] {
        cx.simulate_keystrokes("tab");
        cx.update(|window, cx| {
            let tree = window.debug_a11y_tree_json().unwrap();
            assert!(tree.contains(label), "{label}");
            let focused = window.focused(cx).unwrap();
            assert_ne!(previous.as_ref(), Some(&focused));
            previous = Some(focused);
        });
    }
    // Kit activates a focused button on key release.
    let keystroke =
        cx.update(|_, cx| gpui::Keystroke::parse_with_os("enter", cx.platform_info().os).unwrap());
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    library.settle(cx);
    assert!(cx.debug_bounds("note-input-color").is_some());
    // Expanding properties also exposes the existing tag's remove button.
    cx.simulate_keystrokes("tab");
    cx.update(|window, _| {
        assert!(
            window
                .debug_a11y_tree_json()
                .unwrap()
                .contains("Remove tag morning")
        );
    });
    cx.simulate_keystrokes("tab cmd-a");
    cx.simulate_input("green");
    cx.simulate_keystrokes("tab tab");
    cx.simulate_input("city");
    cx.simulate_keystrokes("enter");
    library.settle(cx);
    cx.simulate_input("Gdańsk");
    let text = written(&library.editor(cx), cx);
    assert!(text.contains("color: green"), "{text}");
    assert!(text.contains("city: \"Gdańsk\""), "{text}");
    assert!(text.ends_with("\n# Walk\n\nBody\n"));
}

#[gpui::test]
fn an_incomplete_date_never_replaces_the_last_valid_date(cx: &mut TestAppContext) {
    let source = "---\nday: 2026-02-14\n---\n# Walk\n\nBody\n";
    let (library, cx) = open_in_app(source, cx);
    press("note-properties", cx);
    replace("note-input-day", "2026-02-3", cx);
    assert_eq!(written(&library.editor(cx), cx), source);
    replace("note-input-day", "2026-02-28", cx);
    assert_eq!(written(&library.editor(cx), cx), source.replace("14", "28"));
}

#[gpui::test]
fn property_controls_keep_numbers_numeric_and_times_quoted(cx: &mut TestAppContext) {
    let source = "---\nvisits: 2 # count\nat: '09:30'\n---\n# Walk\n\nBody\n";
    let (library, cx) = open_in_app(source, cx);
    press("note-properties", cx);
    press("note-increase-visits", cx);
    library.settle(cx);
    assert_eq!(
        written(&library.editor(cx), cx),
        source.replace("visits: 2", "visits: 3")
    );
    press("note-decrease-visits", cx);
    press("note-pick-at", cx);
    library.settle(cx);
    cx.update(|window, cx| {
        window.click("picker-minute-plus", cx);
        window.click("picker-apply", cx);
    });
    library.settle(cx);
    assert_eq!(
        written(&library.editor(cx), cx),
        source.replace("09:30", "09:31")
    );
}

#[gpui::test]
fn property_calendar_respects_quoted_dates_and_undo(cx: &mut TestAppContext) {
    let source = "---\nday: '2028-02-28' # appointment\n---\n# Walk\n\nBody\n";
    let (library, cx) = open_in_app(source, cx);
    press("note-properties", cx);
    press("note-pick-day", cx);
    library.settle(cx);
    assert!(cx.debug_bounds("field-options").is_some());
    cx.simulate_keystrokes("right");
    library.settle(cx);
    assert!(cx.debug_bounds("field-options").is_some());
    cx.simulate_keystrokes("enter");
    library.settle(cx);
    assert!(cx.debug_bounds("field-options").is_none());
    let editor = library.editor(cx);
    assert_eq!(written(&editor, cx), source.replace("-28", "-29"));
    cx.update(|window, cx| editor.focus_handle(cx).focus(window, cx));
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(written(&editor, cx), source);
}
