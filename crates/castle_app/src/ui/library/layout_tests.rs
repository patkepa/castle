use std::{fs, path::Path, time::Duration};

use castle_app::SessionLauncher;
use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent, SidebarNoteView};
use gpui::{AppContext, Entity, VisualTestContext, px};
use gpui_kit::test::{TestQueryExt, TestWindowExt};

use super::ViewMode;
use crate::{
    route::Route,
    ui::{CastleApp, brick::GAP, form_factor::FormFactor, phone::PhoneTab},
};

pub(in crate::ui) fn open<'a>(
    cx: &'a mut gpui::TestAppContext,
    temp: &Path,
) -> (Entity<CastleApp>, &'a mut VisualTestContext, LibrarySession) {
    let (app, cx, session, _) = open_layout(cx, temp, FormFactor::Desktop);
    (app, cx, session)
}

fn open_layout<'a>(
    cx: &'a mut gpui::TestAppContext,
    temp: &Path,
    layout: FormFactor,
) -> (
    Entity<CastleApp>,
    &'a mut VisualTestContext,
    LibrarySession,
    std::sync::mpsc::Receiver<RuntimeEvent>,
) {
    let library = temp.join("library");
    let cache = temp.join("cache");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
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
    cx.update(crate::ui::bind_keys);
    let mut content = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| {
            let mut app = CastleApp::with_layout(
                SessionLauncher::new(&repo, &cache),
                Ok(vec![]),
                Ok(None),
                layout,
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
    cx.simulate_resize(gpui::size(px(1240.), px(1000.)));
    (content.unwrap(), cx, session, events)
}

#[gpui::test]
#[ignore = "generates a large library to measure GPUI redraws"]
fn large_library_draw_times(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let notes = temp.path().join("library/notes");
    fs::create_dir_all(&notes).unwrap();
    for i in 0..5_000 {
        let title = (i * 197) % 5_000;
        fs::write(
            notes.join(format!("note-{i}.md")),
            format!("# Note {title}\n\nExample library note with a short excerpt.\n"),
        )
        .unwrap();
    }
    let (app, cx, session) = open(cx, temp.path());
    for route in [
        Route::browse("notes", vec![]),
        Route::Note("notes/note-0".into()),
    ] {
        app.update(cx, |app, cx| app.navigate(route.clone(), cx));
        cx.run_until_parked();
        let mut times = Vec::new();
        for i in 0..55 {
            let elapsed = cx.update(|window, cx| {
                let start = std::time::Instant::now();
                window.refresh();
                window.draw(cx).clear(cx);
                start.elapsed()
            });
            if i >= 5 {
                times.push(elapsed);
            }
        }
        times.sort_unstable();
        eprintln!("{route:?}, median redraw {:?} over 50 frames", times[25]);
    }
    session.shutdown();
}

#[gpui::test]
fn playlist_controls_follow_the_current_folder_and_edited_excerpts(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let notes = temp.path().join("library/notes");
    fs::create_dir_all(notes.join("clips")).unwrap();
    fs::write(notes.join("today.md"), "# Today\n\nNo video.").unwrap();
    fs::write(
        notes.join("clips/example.md"),
        "# Example\n\nhttps://example.com/recording.mp4",
    )
    .unwrap();
    let (app, cx, session, events) = open_layout(cx, temp.path(), FormFactor::Desktop);
    let folder = Route::browse("notes", vec![]);
    let clips = Route::browse("notes", vec!["clips".into()]);
    for (route, visible) in [(folder.clone(), false), (clips, true), (folder, false)] {
        app.update(cx, |app, cx| app.navigate(route, cx));
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.try_find("toggle-playlist-view").is_some(), visible);
        });
    }
    let client = session.client();
    let source = client.read_source("notes/today").unwrap();
    client
        .save_source(castle_runtime::SaveSourceInput {
            note_id: source.note_id,
            source_file: source.source_file,
            expected_revision: source.revision,
            markdown: "# Today\n\nhttps://example.com/today.mp4".into(),
        })
        .unwrap();
    loop {
        let event = events.recv_timeout(Duration::from_secs(8)).unwrap();
        if matches!(event, RuntimeEvent::ContentChanged { .. }) {
            app.update(cx, |app, cx| app.apply_runtime_event(event, cx));
            break;
        }
    }
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("toggle-playlist-view").is_some());
    });
    session.shutdown();
}

#[gpui::test]
fn breadcrumbs_browse_the_level_of_each_folder_and_note(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let library = temp.path().join("library");
    for (file, title) in [
        ("notes/trips/paris/arrival", "Train"),
        ("notes/trips/paris/food", "Bistros"),
        ("notes/trips/paris/maps/city", "City map"),
        ("notes/trips/london/train", "Tickets"),
        ("notes/trips/packing", "Packing"),
        ("wiki/intro", "Intro"),
    ] {
        let file = library.join(file).with_extension("md");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, format!("# {title}\n")).unwrap();
    }
    let (app, cx, session) = open(cx, temp.path());
    let train = Route::Note("notes/trips/paris/arrival".into());
    let items = |window: &gpui::Window| {
        window
            .find_all_by_role(gpui::Role::MenuItem)
            .into_iter()
            .map(|row| row.label().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.focus_shell(window, cx);
            app.navigate(train.clone(), cx);
        });
        window.render_frame(cx);
        for (level, name) in ["Library", "Notes", "Trips", "Paris", "Train"]
            .into_iter()
            .enumerate()
        {
            let button = window.find(("breadcrumb", level));
            assert_eq!(button.label(), Some(format!("Browse {name}").as_str()));
            assert!(button.visible());
        }
        window.click(("breadcrumb", 4usize), cx);
        window.render_frame(cx);
        assert_eq!(items(window), ["Bistros", "Train"]);
        assert_eq!(
            window.within("popup-menu").find_by_label("Train").checked(),
            Some(true)
        );
        window.hover(("breadcrumb", 3usize), cx);
    });
    cx.executor().advance_clock(Duration::from_millis(180));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(items(window), ["Open Paris", "London", "Paris", "Packing"]);
        assert_eq!(window.find(("breadcrumb", 3usize)).expanded(), Some(true));
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(app.read(cx).shell_focus.is_focused(window));
        assert!(items(window).is_empty());
        window.click(("breadcrumb", 4usize), cx);
        window.press("down", cx);
        window.press("enter", cx);
        assert_eq!(
            app.read(cx).route,
            Route::Note("notes/trips/paris/food".into())
        );
        window.click("chrome-Back", cx);
        assert_eq!(app.read(cx).route, train);
        window.click(("breadcrumb", 3usize), cx);
        window.press("down", cx);
        window.press("enter", cx);
        assert_eq!(
            app.read(cx).route,
            Route::browse("notes", vec!["trips".into(), "paris".into()])
        );
        window.click(("breadcrumb", 3usize), cx);
        assert_eq!(items(window), ["London", "Paris", "Packing"]);
        window.press("down", cx);
        window.press("enter", cx);
        assert_eq!(
            app.read(cx).route,
            Route::browse("notes", vec!["trips".into(), "london".into()])
        );
        window.click_with_modifiers(
            ("breadcrumb", 2usize),
            gpui::Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        assert_eq!(
            app.read(cx).route,
            Route::browse("notes", vec!["trips".into()])
        );
        assert!(items(window).is_empty());
        window.click(("breadcrumb", 0usize), cx);
        assert_eq!(
            items(window),
            ["Open Library", "Open Collections", "Notes", "Wiki"]
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.click(("breadcrumb", 0usize), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert!(items(window).is_empty());
    });
    session.shutdown();
}

#[gpui::test]
fn breadcrumb_hover_fits_the_same_label_at_every_level(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("library/notes/trips");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("overview.md"), "# Trips\n").unwrap();
    let (app, cx, session) = open(cx, temp.path());
    app.update(cx, |app, cx| {
        app.navigate(Route::Note("notes/trips/overview".into()), cx)
    });
    cx.update(|window, cx| {
        // The folder and the current note are both called Trips.
        let mut highlight = |level: usize| {
            let id = ("breadcrumb", level);
            window.hover(id, cx);
            let hit = window.find(id).bounds().scale(window.scale_factor());
            let background = window
                .painted_quads()
                .into_iter()
                .find(|quad| {
                    quad.background == gpui::rgb(crate::theme::HOVER).into()
                        && quad.bounds.left() == hit.left()
                        && quad.bounds.right() == hit.right()
                })
                .expect("hover highlight spans the padded label")
                .bounds;
            assert!(background.top() > hit.top());
            assert!(background.bottom() < hit.bottom());
            background.size
        };
        assert_eq!(highlight(2), highlight(3));
    });
    session.shutdown();
}

#[gpui::test]
fn long_breadcrumbs_keep_the_note_and_its_dropdown_in_reach(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let folder = "notes/travel/europe/france/paris/museums/exhibitions/portraits";
    let dir = temp.path().join("library").join(folder);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("artist.md"),
        "# A very long title for a portrait study\n",
    )
    .unwrap();
    fs::write(dir.join("dates.md"), "# Exhibition dates\n").unwrap();
    let (app, cx, session) = open(cx, temp.path());
    let level = folder.split('/').count() + 1;
    let note = ("breadcrumb", level);
    let dates = |window: &mut gpui::Window| {
        window
            .within("popup-menu")
            .find_by_label("Exhibition dates")
            .bounds()
    };
    app.update(cx, |app, cx| {
        app.navigate(Route::Note(format!("{folder}/artist")), cx)
    });
    cx.simulate_resize(gpui::size(px(820.), px(600.)));
    let entering = cx.update(|window, cx| {
        cx.set_reduce_motion(false);
        window.render_frame(cx);
        let button = window.find(note);
        assert!(button.visible());
        assert!(button.bounds().right() <= window.viewport_size().width);
        window.click(note, cx);
        let entering = dates(window).top();
        // Briefly crossing the parent on the way to the menu keeps the note open.
        window.hover(("breadcrumb", level - 1), cx);
        window.hover(note, cx);
        entering
    });
    crate::ui::motion::advance_frame(cx, 200);
    let target = cx.update(|window, cx| {
        window.render_frame(cx);
        let bounds = dates(window);
        assert!(bounds.top() > entering);
        assert!(bounds.right() <= window.viewport_size().width);
        bounds.center()
    });
    cx.simulate_mouse_move(target, None, Default::default());
    cx.simulate_click(target, Default::default());
    cx.run_until_parked();
    assert_eq!(
        app.read_with(cx, |app, _| app.route.clone()),
        Route::Note(format!("{folder}/dates"))
    );
    session.shutdown();
}

#[gpui::test]
fn home_keeps_the_castle_compact_and_navigation_on_visible_entries(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let notes = temp.path().join("library/notes");
    fs::create_dir_all(&notes).unwrap();
    for i in 0..8 {
        fs::write(notes.join(format!("note-{i}.md")), format!("# Note {i}\n")).unwrap();
    }
    let (app, cx, session) = open(cx, temp.path());
    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        window.activate_window();
        app.update(cx, |app, cx| app.focus_shell(window, cx));
    });
    cx.run_until_parked();
    for (width, height, count) in [(640., 530., 4), (1240., 1000., 10)] {
        cx.simulate_resize(gpui::size(px(width), px(height)));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        let sky = cx.debug_bounds("home-sky").unwrap();
        assert!(sky.size.height <= px(200.));
        let heading = cx.debug_bounds("home-collections").unwrap();
        let folder = cx.debug_bounds("section-tile-notes").unwrap();
        assert!(heading.top() > sky.bottom() && heading.bottom() < folder.top());
        assert!(folder.bottom() <= px(height));
        assert_eq!(app.read_with(cx, |app, _| app.home.stones()), count);
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        assert_eq!(app.read_with(cx, |app, _| app.library_selection), Some(0));
        cx.simulate_keystrokes("up");
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| app.library_selection.is_none()));
    }
    session.shutdown();
}

#[gpui::test]
fn collections_open_from_home_and_browse_down_to_a_note(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let library = temp.path().join("library");
    fs::create_dir_all(library.join("notes/trips/paris")).unwrap();
    fs::create_dir_all(library.join("wiki")).unwrap();
    fs::write(library.join("notes/trips/paris/city.md"), "# City map\n").unwrap();
    let (app, cx, session) = open(cx, temp.path());
    cx.simulate_accessibility_activation();
    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        window.activate_window();
        app.update(cx, |app, cx| app.focus_shell(window, cx));
        window.render_frame(cx);
    });
    let click = |cx: &mut VisualTestContext, selector| {
        let target = cx.debug_bounds(selector).unwrap().center();
        cx.simulate_click(target, Default::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
    };
    let current = |cx: &VisualTestContext| app.read_with(cx, |app, _| app.route.clone());
    let back = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.click("chrome-Back", cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
    };
    let note = cx.debug_bounds("note-tile-notes/trips/paris/city").unwrap();
    let heading = cx.debug_bounds("home-collections").unwrap();
    let notes = cx.debug_bounds("section-tile-notes").unwrap();
    let wiki = cx.debug_bounds("section-tile-wiki").unwrap();
    assert!(note.bottom() < heading.top() && heading.bottom() < notes.top());
    assert_eq!(wiki.top(), notes.top());
    assert!(wiki.right() < notes.left());
    cx.update(|window, _| {
        let tree = window.debug_a11y_tree_json().unwrap();
        assert!(tree.contains("Notes, 1 note") && tree.contains("Wiki, 0 notes"));
    });
    click(cx, "section-tile-notes");
    assert_eq!(current(cx), Route::browse("notes", vec![]));
    click(cx, "folder-notes-trips");
    click(cx, "folder-notes-trips-paris");
    click(cx, "note-tile-notes/trips/paris/city");
    assert_eq!(current(cx), Route::Note("notes/trips/paris/city".into()));
    for _ in 0..4 {
        back(cx);
    }
    assert_eq!(current(cx), Route::library_root());
    click(cx, "home-collections");
    assert_eq!(current(cx), Route::Collections);
    assert!(cx.debug_bounds("home-sky").is_none());
    assert!(
        cx.debug_bounds("note-tile-notes/trips/paris/city")
            .is_none()
    );
    cx.update(|window, cx| {
        assert_eq!(
            window.find(("breadcrumb", 1usize)).label(),
            Some("Browse Collections")
        );
        assert!(window.try_find("list-view").is_none());
        assert_eq!(
            app.read(cx)
                .new_entry_directory(&Route::Collections, super::EntryKind::Folder),
            Some(String::new())
        );
    });
    click(cx, "section-tile-wiki");
    assert_eq!(current(cx), Route::browse("wiki", vec![]));
    back(cx);
    assert_eq!(current(cx), Route::Collections);
    back(cx);
    assert_eq!(current(cx), Route::library_root());
    session.shutdown();
}

#[gpui::test]
fn keyboard_browses_the_heading_preview_and_filtered_collection_grid(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let library = temp.path().join("library");
    for section in [
        "personal",
        "wiki",
        "journal",
        "notes",
        "playlists",
        "projects",
    ] {
        fs::create_dir_all(library.join(section)).unwrap();
    }
    fs::write(library.join("notes/one.md"), "# One\n").unwrap();
    let (app, cx, session) = open(cx, temp.path());
    cx.simulate_resize(gpui::size(px(390.), px(480.)));
    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        window.activate_window();
        app.update(cx, |app, cx| app.focus_shell(window, cx));
        window.render_frame(cx);
    });
    cx.run_until_parked();
    let selected =
        |cx: &VisualTestContext| app.read_with(cx, |app, cx| app.selected_library_route(cx));
    let white = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            crate::ui::brick::tests::white(window)
        })
    };
    assert!(cx.debug_bounds("section-tile-projects").is_none());
    cx.simulate_keystrokes("down down");
    assert_eq!(selected(cx), Some(Route::Collections));
    assert_eq!(white(cx), [cx.debug_bounds("home-collections").unwrap()]);
    cx.simulate_keystrokes("down right down");
    assert_eq!(selected(cx), Some(Route::browse("notes", vec![])));
    assert_eq!(white(cx), [cx.debug_bounds("section-tile-notes").unwrap()]);
    assert!(cx.debug_bounds("section-tile-notes").unwrap().bottom() <= px(480.));
    cx.simulate_keystrokes("up up enter");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        assert_eq!(app.read(cx).route, Route::Collections);
        assert_eq!(app.read(cx).selectable_library_routes(cx).len(), 6);
    });
    cx.simulate_keystrokes("down right down down");
    assert_eq!(selected(cx), Some(Route::browse("projects", vec![])));
    assert_eq!(
        white(cx),
        [cx.debug_bounds("section-tile-projects").unwrap()]
    );
    app.update(cx, |app, cx| {
        app.search_input
            .update(cx, |input, cx| input.set_text("wiK", cx));
    });
    cx.run_until_parked();
    assert_eq!(selected(cx), Some(Route::browse("wiki", vec![])));
    cx.simulate_keystrokes("enter");
    assert_eq!(
        app.read_with(cx, |app, _| app.route.clone()),
        Route::browse("wiki", vec![])
    );
    session.shutdown();
}

#[gpui::test]
fn phone_collections_grid_keeps_the_path_back_to_documents(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let library = temp.path().join("library");
    fs::create_dir_all(library.join("notes")).unwrap();
    fs::create_dir_all(library.join("wiki")).unwrap();
    fs::write(library.join("notes/one.md"), "# One\n").unwrap();
    let (app, cx, session, _events) = open_layout(cx, temp.path(), FormFactor::Phone);
    cx.simulate_resize(gpui::size(px(320.), px(568.)));
    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        window.activate_window();
        app.update(cx, |app, cx| app.select_phone_tab(PhoneTab::Documents, cx));
        window.render_frame(cx);
    });
    for (selector, title) in [
        ("home-collections", "Back to Documents"),
        ("section-tile-notes", "Back to Collections"),
    ] {
        let target = cx.debug_bounds(selector).unwrap();
        assert!(target.size.height >= px(44.));
        cx.simulate_click(target.center(), Default::default());
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find("phone-top-bar-back").label(), Some(title));
        });
    }
    for route in [Route::Collections, Route::library_root()] {
        cx.update(|window, cx| window.click("phone-top-bar-back", cx));
        cx.run_until_parked();
        assert_eq!(app.read_with(cx, |app, _| app.route.clone()), route);
    }
    session.shutdown();
}

#[gpui::test]
fn first_note_home_opens_the_title_field_with_return(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir_all(temp.path().join("library/notes")).unwrap();
    let (app, cx, session) = open(cx, temp.path());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.focus_shell(window, cx));
        window.render_frame(cx);
        assert!(window.try_find("New note").is_some());
        assert!(window.try_find("list-view").is_none());
    });
    assert!(cx.debug_bounds("first-note-home").is_some());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(app.read_with(cx, |app, _| app.library_creation.is_some()));
    session.shutdown();
}

#[gpui::test]
fn library_browsing_recents_and_pins_skip_task_sources(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let library = temp.path().join("library");
    fs::create_dir_all(library.join("notes")).unwrap();
    fs::write(library.join("notes/trip.md"), "# Trip\n").unwrap();
    fs::create_dir_all(library.join("tasks")).unwrap();
    fs::write(
        library.join("tasks/pack.md"),
        "---\ntype: task\nschema_version: 1\nid: task_pack\ntitle: Pack\nstatus: todo\n---\n# Pack\n",
    )
    .unwrap();
    let (app, cx, session) = open(cx, temp.path());
    for view in [SidebarNoteView::Recent, SidebarNoteView::Pinned] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let mut preferences = app.library_state.preferences().clone();
                preferences.sidebar_note_view = view;
                preferences.pinned_note_ids = vec!["task_pack".into(), "notes/trip".into()];
                preferences.pinned_folder_routes =
                    vec!["/browse/tasks".into(), "/browse/notes".into()];
                app.library_state
                    .apply(RuntimeEvent::ViewPreferencesChanged {
                        epoch: session.epoch(),
                        preferences: Ok(preferences),
                    });
                let library = app.library_state.snapshot().unwrap();
                assert!(library.notes_in_directory("tasks", &[]).is_empty());
                assert_eq!(library.tasks[0].id, "task_pack");
                assert_eq!(
                    app.selectable_library_routes(cx),
                    [
                        Route::Note("notes/trip".into()),
                        Route::Collections,
                        Route::browse("notes", vec![]),
                    ]
                );
                cx.notify();
            });
            window.render_frame(cx);
        });
        assert!(cx.debug_bounds("sidebar-section-notes").is_some());
        assert!(cx.debug_bounds("sidebar-section-tasks").is_none());
        assert!(cx.debug_bounds("sidebar-note-notes/trip").is_some());
        assert!(cx.debug_bounds("sidebar-note-task_pack").is_none());
        assert!(cx.debug_bounds("pinned-folder-/browse/notes").is_some());
        assert!(cx.debug_bounds("pinned-folder-/browse/tasks").is_none());
    }
    assert!(session.client().read_source("task_pack").is_ok());
    session.shutdown();
}

#[gpui::test]
fn sidebar_notes_keep_their_place_at_the_bottom(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let library = temp.path().join("library");
    fs::create_dir_all(library.join("notes")).unwrap();
    for index in 0..8 {
        fs::write(
            library.join(format!("notes/note_{index}.md")),
            format!("# Note {index}\n"),
        )
        .unwrap();
    }
    let (app, cx, session) = open(cx, temp.path());
    let all_notes: Vec<_> = (0..8).map(|index| format!("notes/note_{index}")).collect();
    let folder = vec!["/browse/notes".to_owned()];
    let mut places = Vec::new();
    for (view, notes, folders) in [
        (SidebarNoteView::Recent, vec![], vec![]),
        (SidebarNoteView::Recent, vec![], folder.clone()),
        (SidebarNoteView::Pinned, vec![], folder),
        (SidebarNoteView::Pinned, all_notes, vec![]),
    ] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let mut preferences = app.library_state.preferences().clone();
                preferences.sidebar_note_view = view;
                preferences.pinned_note_ids = notes;
                preferences.pinned_folder_routes = folders;
                app.library_state
                    .apply(RuntimeEvent::ViewPreferencesChanged {
                        epoch: session.epoch(),
                        preferences: Ok(preferences),
                    });
                cx.notify();
            });
            window.render_frame(cx);
        });
        places.push((
            cx.debug_bounds("Recent").unwrap(),
            cx.debug_bounds("sidebar-notes").unwrap(),
        ));
    }
    assert_eq!(places[0].1.bottom(), px(1000. - GAP));
    assert!(places.iter().all(|place| *place == places[0]), "{places:?}");

    // F6 scrolls the list itself to an open note further down.
    app.update(cx, |app, cx| {
        app.navigate(Route::Note("notes/note_7".into()), cx)
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| app.focus_shell(window, cx));
        window.render_frame(cx);
    });
    let list = cx.debug_bounds("sidebar-notes").unwrap();
    let collection = cx.debug_bounds("sidebar-section-notes").unwrap();
    let row = cx.debug_bounds("sidebar-note-notes/note_7").unwrap();
    assert!(row.top() >= list.bottom());
    cx.simulate_keystrokes("f6");
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx);
    });
    let row = cx.debug_bounds("sidebar-note-notes/note_7").unwrap();
    assert!(row.top() >= list.top() && row.bottom() <= list.bottom());
    assert_eq!(
        cx.debug_bounds("sidebar-section-notes").unwrap(),
        collection
    );
    session.shutdown();
}

#[gpui::test]
fn history_restores_folder_filter_selected_note_and_scroll(cx: &mut gpui::TestAppContext) {
    use crate::ui::route_history::HistoryDirection::{Back, Forward};
    let temp = tempfile::tempdir().unwrap();
    let notes = temp.path().join("library/notes");
    fs::create_dir_all(&notes).unwrap();
    for index in 0..45 {
        fs::write(
            notes.join(format!("idea_{index}.md")),
            format!("# Idea {index}\n"),
        )
        .unwrap();
    }
    fs::write(notes.join("other.md"), "# Something else\n").unwrap();
    let (app, cx, session) = open(cx, temp.path());
    let folder = Route::browse("notes", vec![]);
    let note = Route::Note("notes/idea_10".into());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.navigate(folder.clone(), cx);
            app.search_input
                .update(cx, |input, cx| input.set_text("idea", cx));
        });
        window.render_frame(cx);
    });
    cx.run_until_parked();
    let offset = gpui::point(px(0.), px(-125.));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.library_scroll.0.borrow().base_handle.set_offset(offset);
            app.navigate(note.clone(), cx);
            app.traverse_route_history(Back, window, cx);
        });
        window.render_frame(cx);
    });
    cx.run_until_parked();
    let check = |cx: &VisualTestContext| {
        app.read_with(cx, |app, cx| {
            assert_eq!(app.route, folder);
            assert_eq!(app.search_input.read(cx).text(), "idea");
            assert_eq!(app.selected_library_route(cx), Some(note.clone()));
            assert_eq!(app.library_scroll.0.borrow().base_handle.offset(), offset);
        })
    };
    check(cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.traverse_route_history(Forward, window, cx);
            assert_eq!(app.route, note);
            app.navigate(folder.clone(), cx);
            assert!(app.search_input.read(cx).text().is_empty());
            app.traverse_route_history(Back, window, cx);
            app.traverse_route_history(Back, window, cx);
        });
        window.render_frame(cx);
    });
    cx.run_until_parked();
    check(cx);
    cx.update(|window, cx| {
        window.click("tasks", cx);
        window.render_frame(cx);
        window.click("library", cx);
        window.render_frame(cx);
    });
    cx.run_until_parked();
    check(cx);
    session.shutdown();
}

#[gpui::test]
fn library_tiles_match_their_row_height(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let library = temp.path().join("library");
    fs::create_dir_all(library.join("notes")).unwrap();
    for index in 0..7 {
        fs::write(
            library.join(format!("notes/note_{index}.md")),
            format!("# Note {index}\n\nSome words.\n"),
        )
        .unwrap();
    }
    let (app, cx, session) = open(cx, temp.path());

    // What separates two rows is part of their height.
    for (mode, columns, gap) in [(ViewMode::Grid, 3, GAP), (ViewMode::List, 1, 2.)] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let mut preferences = app.library_state.preferences().clone();
                preferences.library_view_mode = mode;
                app.library_state
                    .apply(RuntimeEvent::ViewPreferencesChanged {
                        epoch: session.epoch(),
                        preferences: Ok(preferences),
                    });
                app.route = Route::browse("notes", vec![]);
                cx.notify();
            });
            window.render_frame(cx);
        });
        let row_height = app.read_with(cx, |app, _| px(app.library_row_height(columns) - gap));
        for index in 0..7 {
            let id = format!("note-tile-notes/note_{index}").into_boxed_str();
            assert_eq!(
                cx.debug_bounds(Box::leak(id)).unwrap().size.height,
                row_height,
                "{mode:?} tile {index} must fill its row exactly"
            );
        }
    }

    // Lists scroll all the way to the bottom of the window.
    cx.simulate_resize(gpui::size(px(1240.), px(400.)));
    cx.run_until_parked();
    let list = app.read_with(cx, |app, _| {
        app.library_scroll.0.borrow().base_handle.bounds()
    });
    assert_eq!(list.bottom(), px(400. - GAP));
    session.shutdown();
}

#[gpui::test]
fn the_new_note_field_cancels_or_creates_and_opens_only_the_new_note(
    cx: &mut gpui::TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let notes = temp.path().join("library/notes");
    fs::create_dir_all(&notes).unwrap();
    fs::write(notes.join("trip.md"), "# Trip\n").unwrap();
    let (app, cx, session) = open(cx, temp.path());
    let folder = Route::browse("notes", vec![]);
    app.update(cx, |app, cx| app.navigate(folder.clone(), cx));
    for key in ["escape", "enter"] {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("library-add", cx);
            window.render_frame(cx);
        });
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find("submit-library-creation").disabled(),
                Some(true)
            );
        });
        assert!(cx.debug_bounds("library-create-dialog").is_some());
        cx.simulate_input("Packing list");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert_eq!(
                window.find("submit-library-creation").label(),
                Some("Create note")
            );
        });
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert!(app.library_creation.is_none());
            if key == "enter" {
                assert_eq!(app.route, Route::Note("notes/packing_list".into()));
            } else {
                assert_eq!(app.route, folder);
            }
        });
        assert_eq!(
            session.client().read_source("notes/packing_list").is_ok(),
            key == "enter"
        );
    }
    assert!(
        session
            .client()
            .read_source("notes/packing_list_2")
            .is_err()
    );
    session.shutdown();
}

#[gpui::test]
fn add_and_context_menus_create_folders_in_the_target_directory(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir_all(temp.path().join("library/notes/trips")).unwrap();
    let (app, cx, session, events) = open_layout(cx, temp.path(), FormFactor::Desktop);
    let show_change = |cx: &mut VisualTestContext| {
        loop {
            let event = events.recv_timeout(Duration::from_secs(8)).unwrap();
            if matches!(event, RuntimeEvent::ContentChanged { .. }) {
                app.update(cx, |app, cx| app.apply_runtime_event(event, cx));
                break;
            }
        }
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
    };
    let root = app.read_with(cx, |app, _| {
        app.library_state
            .snapshot()
            .unwrap()
            .library_root()
            .to_owned()
    });
    app.update(cx, |app, cx| {
        app.search_input
            .update(cx, |input, cx| input.set_text("notes", cx));
    });
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("library-add", cx);
        window.render_frame(cx);
    });
    cx.simulate_keystrokes("down down enter");
    cx.run_until_parked();
    cx.simulate_input("archive");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    show_change(cx);
    assert!(root.join("archive").is_dir());
    assert!(!root.join("notes/archive").exists());
    assert!(cx.debug_bounds("sidebar-section-archive").is_some());
    // A new collection still opens at once from Home.
    let archive = Route::browse("archive", vec![]);
    app.read_with(cx, |app, _| {
        assert_eq!(app.route, archive);
        assert!(app.removable_folder(&archive).is_some());
        assert!(
            app.removable_folder(&Route::browse("notes", vec![]))
                .is_none()
        );
    });

    app.update(cx, |app, cx| {
        app.navigate(Route::browse("notes", vec!["trips".into()]), cx)
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    let section = cx.debug_bounds("sidebar-section-notes").unwrap().center();
    for (point, name, path) in [
        (
            gpui::point(px(900.), px(900.)),
            "summer",
            "notes/trips/summer",
        ),
        (
            gpui::point(px(100.), px(900.)),
            "winter",
            "notes/trips/winter",
        ),
        (section, "photos", "notes/photos"),
    ] {
        cx.simulate_mouse_down(point, gpui::MouseButton::Right, Default::default());
        cx.simulate_mouse_up(point, gpui::MouseButton::Right, Default::default());
        cx.run_until_parked();
        assert!(app.read_with(cx, |app, _| app.library_context.is_some()));
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        cx.simulate_input(name);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        show_change(cx);
        assert!(root.join(path).is_dir(), "{path}");
        let tile = match name {
            "summer" => "folder-notes-trips-summer",
            "winter" => "folder-notes-trips-winter",
            _ => "folder-notes-photos",
        };
        assert!(cx.debug_bounds(tile).is_some(), "{tile}");
        app.read_with(cx, |app, cx| {
            let parts = path.split('/').skip(1).map(str::to_owned).collect();
            assert_eq!(
                app.selected_library_route(cx),
                Some(Route::browse("notes", parts))
            );
            assert!(
                app.library_state
                    .snapshot()
                    .unwrap()
                    .section(name)
                    .is_none()
            );
        });
    }
    session.shutdown();
}

fn scroll_to_bottom(cx: &mut VisualTestContext, selector: &'static str) {
    let position = cx.debug_bounds(selector).unwrap().center();
    // GPUI measures variable-height rows as the viewport advances. A
    // single large wheel delta is clamped to the rows measured so far.
    for _ in 0..40 {
        cx.simulate_event(gpui::ScrollEvent {
            position,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-240.))),
            ..Default::default()
        });
        cx.update(|window, cx| window.render_frame(cx));
    }
}

#[gpui::test]
fn virtual_task_rows_reveal_the_last_task_and_scroll_the_board(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let tasks = temp.path().join("library/tasks");
    fs::create_dir_all(&tasks).unwrap();
    for index in 1..=96 {
        fs::write(
            tasks.join(format!("{index}.md")),
            format!("---\ntype: task\nschema_version: 1\nid: task_{index}\ntitle: Task {index}\nstatus: todo\nsort_order: {index}\n---\n\n# Task {index}\n"),
        ).unwrap();
    }
    let (app, cx, session) = open(cx, temp.path());
    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        app.update(cx, |app, cx| {
            app.navigate(Route::Tasks, cx);
            app.task_list_focus.focus(window, cx);
        });
        window.render_frame(cx);
    });
    assert!(cx.debug_bounds("task-list-task_1").is_some());
    assert!(cx.debug_bounds("task-list-task_96").is_none());
    cx.simulate_keystrokes("end");
    cx.update(|window, cx| window.render_frame(cx));
    assert!(cx.debug_bounds("task-list-task_96").is_some());
    cx.simulate_keystrokes("home");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let mut preferences = app.library_state.preferences().clone();
            preferences.task_view_mode = castle_runtime::TaskViewMode::Kanban;
            app.library_state
                .apply(RuntimeEvent::ViewPreferencesChanged {
                    epoch: session.epoch(),
                    preferences: Ok(preferences),
                });
            cx.notify();
        });
        window.render_frame(cx);
    });
    assert!(cx.debug_bounds("task-card-task_1").is_some());
    assert!(cx.debug_bounds("task-card-task_96").is_none());
    let column = cx.debug_bounds("task-column-todo").unwrap();
    scroll_to_bottom(cx, "task-column-todo");
    assert_eq!(
        cx.debug_bounds("task-column-todo").unwrap().left(),
        column.left()
    );
    let last = cx
        .debug_bounds("task-card-task_96")
        .expect("last card is mounted");
    assert!(column.contains(&last.center()));
    session.shutdown();
}

#[gpui::test]
fn virtual_connections_reach_and_expand_the_last_backlink(cx: &mut gpui::TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let notes = temp.path().join("library/notes");
    fs::create_dir_all(&notes).unwrap();
    fs::write(notes.join("hub.md"), "# Hub\n\n## Plan\n").unwrap();
    for index in 0..96 {
        fs::write(
            notes.join(format!("note-{index}.md")),
            format!("# Note {index}\n\nFirst [[Hub]] and second [[Hub]].\n"),
        )
        .unwrap();
    }
    let (app, cx, session) = open(cx, temp.path());
    let last = app.update(cx, |app, cx| {
        app.navigate(Route::Note("notes/hub".into()), cx);
        let content = app
            .library_state
            .snapshot()
            .unwrap()
            .note_content("notes/hub")
            .unwrap();
        assert_eq!(content.backlinks.len(), 96);
        content.backlinks.last().unwrap().source_note_id.clone()
    });
    cx.run_until_parked();
    let toggle = gpui::SharedString::from(format!("mentions-{last}"));
    cx.update(|window, _| assert!(window.try_find(toggle.clone()).is_none()));
    scroll_to_bottom(cx, "note-outline");
    cx.update(|window, cx| {
        window.click(toggle.clone(), cx);
        assert_eq!(app.read(cx).expanded_backlink.as_ref(), Some(&last));
        window.click(toggle, cx);
        assert!(app.read(cx).expanded_backlink.is_none());
    });
    session.shutdown();
}
