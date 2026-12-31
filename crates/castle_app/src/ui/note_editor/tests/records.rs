use castle_runtime::{CalendarEventEdit, CalendarEventFields};
use gpui::{Focusable, TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt;

use super::{
    Library, Route,
    header::{press, replace},
    input::written,
    open_file,
};

const PERSON: &str = "---\ntype: person\nschema_version: 1\nid: person_alex\nname: Alex\nlocation: Unknown\nalignment: [friend]\nrelation: positive\nknown_from: [community]\nprofession: Guide\ntags: [fieldwork]\n---\n\n# Alex\n\nBody\n";
const TASK: &str = "---\ntype: task\nschema_version: 1\nid: task_walk\ntitle: Walk\nstatus: todo\ncreated: \"2026-09-10\"\n---\n\n# Walk\n\nBody\n";
const EVENT: &str = "---\ntype: calendar_event\nschema_version: 1\nid: event_walk\ntitle: Walk\ndate: \"2026-09-10\"\nstart: \"17:30\"\nkind: work\ntimezone: UTC\ndescription: Meet outside\n---\n\n# Walk\n\nBody\n";
const EVENT_FILE: &str = "events/2026/2026_09_10_walk.md";

fn edit_body_and_open_form(library: &Library, cx: &mut VisualTestContext) {
    let editor = library.editor(cx);
    cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
    cx.simulate_input("New ");
    assert!(written(&editor, cx).ends_with("New Body\n"));
    press("note-record-form", cx);
    library.settle(cx);
}

#[gpui::test]
fn the_person_form_owns_the_name_and_tags_but_not_the_profession(cx: &mut TestAppContext) {
    let (library, cx) = open_file("people/alex.md", "person_alex", PERSON, cx);
    assert!(cx.debug_bounds("note-locked-title").is_some());
    assert!(cx.debug_bounds("note-title").is_none());
    assert!(cx.debug_bounds("note-add-tag").is_none());
    press("note-properties", cx);
    assert!(cx.debug_bounds("note-field-relation").is_some());
    assert!(cx.debug_bounds("note-input-relation").is_none());
    assert!(cx.debug_bounds("note-remove-tags").is_none());
    replace("note-property-name", "unrecognized", cx);
    cx.simulate_keystrokes("enter");
    assert!(!written(&library.editor(cx), cx).contains("unrecognized"));
    replace("note-input-profession", "Writer", cx);
    edit_body_and_open_form(&library, cx);
    library.app.read_with(cx, |app, _| {
        assert_eq!(app.route, Route::RelationshipGraph);
        assert!(app.people_has_editor());
    });
    let text = library.read("people/alex.md", cx);
    assert_eq!(
        text,
        PERSON
            .replace("Guide", "Writer")
            .replace("Body", "New Body")
    );
}

#[gpui::test]
fn profile_markdown_keeps_the_heading_and_saves_only_with_the_form(cx: &mut TestAppContext) {
    let path = "people/alex.md";
    let (library, cx) = open_file(path, "person_alex", PERSON, cx);
    press("note-record-form", cx);
    cx.simulate_resize(gpui::size(gpui::px(1240.), gpui::px(1800.)));
    library.settle(cx);
    assert!(cx.debug_bounds("note-title").is_none());
    press("note-editor", cx);
    cx.simulate_keystrokes("cmd-down enter");
    cx.simulate_input("**Guide**");
    assert!(
        library
            .app
            .read_with(cx, |app, cx| app.has_dirty_person_editor(cx))
    );
    assert_eq!(library.read(path, cx), PERSON);
    cx.simulate_keystrokes("cmd-s");
    library.settle(cx);
    let text = library.read(path, cx);
    assert!(text.ends_with("# Alex\n\nBody\n\n**Guide**\n"), "{text}");
}

#[gpui::test]
fn profile_notes_keep_formatting_and_undo_when_expanded(cx: &mut TestAppContext) {
    let path = "people/alex.md";
    let (library, cx) = open_file(path, "person_alex", PERSON, cx);
    press("note-record-form", cx);
    cx.simulate_resize(gpui::size(gpui::px(1240.), gpui::px(1800.)));
    library.settle(cx);
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("Alex Reed");
    let inline = cx.debug_bounds("note-editor").unwrap();
    press("person-note-size", cx);
    library.settle(cx);
    assert!(cx.debug_bounds("note-editor").unwrap().size.height > inline.size.height);
    cx.simulate_resize(gpui::size(gpui::px(834.), gpui::px(1100.)));
    library.settle(cx);
    assert!(cx.debug_bounds("note-editor").unwrap().size.width > gpui::px(500.));
    cx.simulate_keystrokes("cmd-a");
    library.settle(cx);
    press("note-Bold", cx);
    cx.simulate_keystrokes("cmd-down enter");
    cx.simulate_input("/head");
    assert!(cx.debug_bounds("note-commands").is_some());
    cx.simulate_keystrokes("down enter");
    cx.simulate_input("Plans");
    cx.simulate_resize(gpui::size(gpui::px(1240.), gpui::px(1800.)));
    press("person-note-size", cx);
    library.settle(cx);
    assert_eq!(
        cx.debug_bounds("note-editor").unwrap().size.height,
        inline.size.height
    );
    cx.simulate_keystrokes("cmd-z shift-cmd-z");
    assert_eq!(library.read(path, cx), PERSON);
    cx.simulate_keystrokes("cmd-s");
    library.settle(cx);
    let saved = library.read(path, cx);
    assert!(
        saved.ends_with("# Alex Reed\n\n**Body**\n\n## Plans\n"),
        "{saved}"
    );
    assert!(saved.contains("profession: Guide"));
    press("person-edit-profile", cx);
    library.settle(cx);
    assert!(
        !library
            .app
            .read_with(cx, |app, cx| app.has_dirty_person_editor(cx))
    );
    press("note-editor", cx);
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("Replacement");
    cx.simulate_keystrokes("cmd-s");
    library.settle(cx);
    let saved = library.read(path, cx);
    assert!(saved.ends_with("# Alex Reed\n\nReplacement\n"), "{saved}");
}

#[gpui::test]
fn the_task_form_can_save_after_opening_from_an_edited_note(cx: &mut TestAppContext) {
    let (library, cx) = open_file("tasks/walk.md", "task_walk", TASK, cx);
    press("note-properties", cx);
    assert!(cx.debug_bounds("note-input-status").is_none());
    assert!(cx.debug_bounds("note-input-created").is_some());
    assert!(cx.debug_bounds("note-add-tag").is_none());
    edit_body_and_open_form(&library, cx);
    library
        .app
        .read_with(cx, |app, _| assert_eq!(app.route, Route::Tasks));
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("Walk further");
    press("note-editor", cx);
    cx.simulate_input("**Pack lunch**");
    cx.update(|window, cx| {
        library
            .app
            .update(cx, |app, cx| app.submit_task_form(window, cx))
    });
    library.settle(cx);
    let text = library.read("tasks/walk.md", cx);
    assert!(text.contains("Walk further"), "{text}");
    assert!(text.contains("**Pack lunch**"), "{text}");
    assert!(!text.contains(castle_runtime::NO_EXCERPT), "{text}");
    assert!(text.ends_with("New Body\n"), "{text}");
}

#[gpui::test]
fn the_calendar_form_keeps_the_edited_note_and_its_other_properties(cx: &mut TestAppContext) {
    let (library, cx) = open_file(EVENT_FILE, "event_walk", EVENT, cx);
    press("note-properties", cx);
    assert!(cx.debug_bounds("note-input-date").is_none());
    assert!(cx.debug_bounds("note-add-tag").is_some());
    replace("note-input-timezone", "Europe/Warsaw", cx);
    edit_body_and_open_form(&library, cx);
    library.app.read_with(cx, |app, _| {
        assert!(matches!(app.route, Route::Calendar { .. }))
    });
    assert!(library.app.read_with(cx, |app, cx| app.may_close(cx)));
    assert!(cx.debug_bounds("calendar-title").is_some());
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("Evening walk");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    library.settle(cx);
    assert!(library.read(EVENT_FILE, cx).contains("Evening walk"));
    press("note-editor", cx);
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("**Meet outside**");
    cx.update(|window, cx| {
        library.app.update(cx, |app, cx| {
            assert!(!app.may_close(cx));
            app.navigate(Route::Tasks, cx);
            assert!(matches!(app.route, Route::Calendar { .. }));
            assert!(!app.may_close(cx));
        });
        window.render_frame(cx);
    });
    library.settle(cx);
    assert_eq!(
        library.app.read_with(cx, |app, _| app.route.clone()),
        Route::Tasks
    );
    assert!(library.app.read_with(cx, |app, cx| app.may_close(cx)));
    let text = library.read(EVENT_FILE, cx);
    assert!(text.contains("Evening walk"), "{text}");
    assert!(text.contains("**Meet outside**"), "{text}");
    assert!(text.contains("Europe/Warsaw"), "{text}");
    assert!(text.ends_with("New Body\n"), "{text}");
}

#[gpui::test]
fn a_conflict_keeps_the_edited_note_open_instead_of_opening_the_form(cx: &mut TestAppContext) {
    let (library, cx) = open_file(EVENT_FILE, "event_walk", EVENT, cx);
    let other = EVENT.replace("Body", "Another version");
    std::fs::write(library.path(EVENT_FILE, cx), &other).unwrap();
    edit_body_and_open_form(&library, cx);
    library.app.read_with(cx, |app, _| {
        assert_eq!(app.route, Route::Note("event_walk".into()));
        assert!(app.open_note.as_ref().unwrap().is_unsaved());
    });
    assert!(written(&library.editor(cx), cx).ends_with("New Body\n"));
    assert_eq!(library.read(EVENT_FILE, cx), other);
}

#[gpui::test]
fn a_form_save_refreshes_the_open_note_in_place(cx: &mut TestAppContext) {
    let (library, cx) = open_file(EVENT_FILE, "event_walk", EVENT, cx);
    let editor = library.editor(cx);
    let client = library.session.client();
    let (event, source) = client.read_calendar_event("event_walk".into()).unwrap();
    let mut fields = CalendarEventFields::from(&event);
    fields.title = "Evening walk".into();
    client
        .save_calendar_event(
            fields,
            Some(CalendarEventEdit {
                note_id: source.note_id,
                expected_revision: source.revision,
            }),
        )
        .unwrap();
    library.settle(cx);
    assert_eq!(editor, library.editor(cx));
    assert_eq!(
        editor.read_with(cx, |v, _| v.state.title().0.to_owned()),
        "Evening walk"
    );
    assert!(written(&editor, cx).ends_with("\nBody\n"));
}
