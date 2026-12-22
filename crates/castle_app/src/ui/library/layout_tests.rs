use std::{fs, path::Path, time::Duration};

use castle_app::SessionLauncher;
use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
use gpui::{AppContext, px};
use gpui_kit::test::TestWindowExt;

use super::ViewMode;
use crate::{route::Route, ui::CastleApp};

#[gpui::test]
fn library_tiles_match_their_row_height(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let library = temp.path().join("library");
    let cache = temp.path().join("cache");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::create_dir_all(library.join("notes")).unwrap();
    for index in 0..7 {
        fs::write(
            library.join(format!("notes/note_{index}.md")),
            format!("# Note {index}\n\nSome words.\n"),
        )
        .unwrap();
    }
    let project = crate::ui::import_test_project(&library);
    let (session, events) =
        LibrarySession::spawn(LibrarySessionOptions::new(&project, &repo, &cache));
    let ready = loop {
        let event = events.recv_timeout(Duration::from_secs(30)).unwrap();
        if matches!(event, RuntimeEvent::LibraryReady { .. }) {
            break event;
        }
    };
    cx.update(crate::theme::init_kit);
    let mut content = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| {
            let mut app = CastleApp::new(
                SessionLauncher::new(&repo, &cache),
                Ok(vec![]),
                Ok(None),
                cx,
            );
            app.library_chooser_visible = false;
            app.library_state.activate(session.epoch());
            app.library_state.apply(ready);
            app.client = Some(session.client());
            app
        });
        content = Some(app.clone());
        gpui_kit::base::Root::new(app, window, cx)
    });
    let app = content.unwrap();
    cx.simulate_resize(gpui::size(px(1240.), px(1000.)));

    for (mode, section) in [
        (ViewMode::Grid, None),
        (ViewMode::Grid, Some("notes".to_owned())),
        (ViewMode::List, None),
        (ViewMode::List, Some("notes".to_owned())),
    ] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let mut preferences = app.library_state.preferences().clone();
                preferences.library_view_mode = mode;
                app.library_state
                    .apply(RuntimeEvent::ViewPreferencesChanged {
                        epoch: session.epoch(),
                        preferences: Ok(preferences),
                    });
                app.route = Route::Library {
                    section: section.clone(),
                    directory: Vec::new(),
                };
                cx.notify();
            });
            window.render_frame(cx);
        });
        let ids = app.read_with(cx, |app, _| {
            let library = app.library_state.snapshot().unwrap();
            if section.is_some() {
                let notes = library.notes.iter();
                notes.map(|note| format!("note-tile-{}", note.id)).collect()
            } else {
                let sections = library.sections.iter();
                sections
                    .map(|section| format!("section-tile-{}", section.id))
                    .collect::<Vec<_>>()
            }
        });
        let tiles = ids
            .into_iter()
            .map(|id| cx.debug_bounds(Box::leak(id.into_boxed_str())).unwrap())
            .collect::<Vec<_>>();
        assert!(!tiles.is_empty());
        let columns = if mode == ViewMode::Grid { 3 } else { 1 };
        let row_height = app.read_with(cx, |app, _| px(app.library_row_height(columns)));
        for (index, tile) in tiles.iter().enumerate() {
            assert_eq!(
                tile.size.height, row_height,
                "{mode:?} {section:?} tile {index} must fill its row exactly"
            );
        }
    }
    session.shutdown();
}
