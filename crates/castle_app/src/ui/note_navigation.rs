use castle_runtime::CatalogNote;
use gpui::{Context, Div, div, prelude::*};
use gpui_kit::component::button::Button;

use super::{CastleApp, controls::icon_button};
use crate::route::Route;

impl CastleApp {
    pub(super) fn render_note_navigation(&self, cx: &mut Context<Self>) -> Div {
        let (previous, next) = match (&self.route, self.library_state.snapshot()) {
            (Route::Note(note_id), Some(library)) => library.adjacent_notes(note_id),
            _ => (None, None),
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .when_some(previous, |row, note| {
                row.child(self.adjacent_note_button("previous-note", note, true, cx))
            })
            .when_some(next, |row, note| {
                row.child(self.adjacent_note_button("next-note", note, false, cx))
            })
    }

    fn adjacent_note_button(
        &self,
        id: &'static str,
        note: &CatalogNote,
        previous: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        let route = Route::Note(note.id.clone());
        let (name, label) = if previous {
            ("chevron-left", "Previous note")
        } else {
            ("chevron-right", "Next note")
        };
        icon_button(id, name, label, false)
            .tooltip(format!("{label} · {}", note.title))
            .on_click(cx.listener(move |this, _, _, cx| this.navigate(route.clone(), cx)))
    }
}

#[cfg(test)]
#[gpui::test]
fn visiting_notes_keeps_adjacent_controls_without_a_history_button(cx: &mut gpui::TestAppContext) {
    use gpui::{px, size};
    use gpui_kit::test::TestWindowExt;
    use std::fs;

    let temp = tempfile::tempdir().unwrap();
    let notes = temp.path().join("library/notes");
    fs::create_dir_all(&notes).unwrap();
    for name in ["alpha", "beta", "gamma"] {
        fs::write(notes.join(format!("{name}.md")), format!("# {name}")).unwrap();
    }
    let (app, cx, session) = super::library::layout_tests::open(cx, temp.path());
    app.update(cx, |app, cx| {
        app.navigate(Route::Note("notes/alpha".into()), cx)
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.click("next-note", cx));
    cx.run_until_parked();
    assert_eq!(
        app.read_with(cx, |app, _| app.route.clone()),
        Route::Note("notes/beta".into())
    );
    for width in [1240., 640.] {
        cx.simulate_resize(size(px(width), px(720.)));
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("previous-note").label(), Some("Previous note"));
            assert_eq!(window.find("next-note").label(), Some("Next note"));
            assert!(window.try_find("note-history").is_none());
        });
    }
    session.shutdown();
}
