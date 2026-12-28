use std::{
    fs,
    path::{Path, PathBuf},
};

use castle_app::SessionLauncher;
use castle_runtime::{LibrarySession, LibrarySessionOptions, RecentLibrary, RuntimeEvent};
use gpui::{Entity, TestAppContext, VisualTestContext};

use super::*;

struct Fixture {
    app: Entity<CastleApp>,
    _session: LibrarySession,
    folder: tempfile::TempDir,
}

impl Fixture {
    fn palette<T>(&self, cx: &VisualTestContext, read: impl FnOnce(&SearchPalette) -> T) -> T {
        self.app.read_with(cx, |app, _| {
            read(app.search_palette.as_ref().expect("the palette is closed"))
        })
    }

    fn labels(&self, cx: &VisualTestContext) -> Vec<String> {
        self.palette(cx, |palette| {
            palette.rows.iter().map(|row| row.label.clone()).collect()
        })
    }

    fn selected(&self, cx: &VisualTestContext) -> String {
        self.palette(cx, |palette| palette.rows[palette.selection].label.clone())
    }

    fn is_open(&self, cx: &VisualTestContext) -> bool {
        self.app
            .read_with(cx, |app, _| app.search_palette.is_some())
    }

    fn feedback(&self, cx: &VisualTestContext) -> Option<String> {
        self.app.read_with(cx, |app, _| {
            app.library_context_feedback
                .as_ref()
                .map(ToString::to_string)
        })
    }

    fn project(&self, name: &str) -> PathBuf {
        self.folder.path().join(format!("{name}.castle"))
    }
}

/// Opens the palette over a project called Atlas. Its recent projects are
/// Atlas, Work and Garden, with Garden's file gone.
fn open<'a>(notes: &[&str], cx: &'a mut TestAppContext) -> (Fixture, &'a mut VisualTestContext) {
    let folder = tempfile::tempdir().unwrap();
    let library = folder.path().join("Atlas");
    let cache = folder.path().join("cache");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::create_dir_all(library.join("notes")).unwrap();
    for title in notes {
        fs::write(
            library.join(format!("notes/{title}.md")),
            format!("# {title}\n"),
        )
        .unwrap();
    }
    let project = crate::ui::import_test_project(&library)
        .canonicalize()
        .unwrap();
    let recent = [("Atlas", true), ("Work", true), ("Garden", false)].map(|(name, available)| {
        RecentLibrary {
            path: project.with_file_name(format!("{name}.castle")),
            name: name.into(),
            available,
        }
    });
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
        let view = cx.new(|cx| {
            let mut app = CastleApp::new(
                SessionLauncher::new(&repo, cache),
                Ok(recent.to_vec()),
                Ok(None),
                cx,
            );
            app.library_state.activate(session.epoch());
            app.library_state.apply(ready);
            app.library_chooser_visible = false;
            app.client = Some(session.client());
            app.toggle_search_palette(&ToggleSearchPalette, window, cx);
            app
        });
        content = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    cx.run_until_parked();
    let fixture = Fixture {
        app: content.unwrap(),
        _session: session,
        folder,
    };
    (fixture, cx)
}

fn finish_search(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
}

/// Types enough of "Switch project…" to select it, then steps into it.
fn enter_projects(cx: &mut VisualTestContext) {
    cx.simulate_input("switch");
    finish_search(cx);
    cx.simulate_keystrokes("enter");
}

#[gpui::test]
fn a_pending_query_keeps_its_viewport_without_exposing_stale_results(cx: &mut TestAppContext) {
    use gpui_kit::test::TestWindowExt;
    let (fixture, cx) = open(&["Cobalt", "Garden"], cx);
    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        window.render_frame(cx);
    });
    let height =
        |cx: &mut VisualTestContext| cx.debug_bounds("search-palette").unwrap().size.height;
    let open = height(cx);
    cx.simulate_input("unmatchedzz");
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    assert_eq!(height(cx), open);
    assert!(fixture.palette(cx, |palette| palette.pending
        && !palette.show_progress
        && palette.rows.is_empty()));
    assert!(fixture.palette(cx, |palette| !palette.displayed_rows().is_empty()));
    cx.simulate_keystrokes("enter");
    assert!(fixture.is_open(cx));
    let bounds = cx.debug_bounds("search-palette").unwrap();
    cx.simulate_click(
        gpui::point(bounds.center().x, bounds.top() + px(60.)),
        Default::default(),
    );
    assert!(fixture.is_open(cx));
    assert!(fixture.palette(cx, |palette| palette.active_action.is_none()));
    finish_search(cx);
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.click("clear-search-palette", cx);
    });
    cx.run_until_parked();
    assert!(fixture.palette(cx, |palette| palette.query.is_empty()
        && !palette.rows.is_empty()));
    cx.simulate_input("garden");
    finish_search(cx);
    assert_eq!(fixture.selected(cx), "Garden");
}

#[gpui::test]
fn refining_search_keeps_the_highlight_and_return_opens_it(cx: &mut TestAppContext) {
    let (fixture, cx) = open(&["Cobalt blue", "Cobalt green", "Copper wire"], cx);
    let highlighted =
        |cx: &VisualTestContext| fixture.palette(cx, |palette| palette.selected_target().unwrap());
    cx.simulate_input("cob");
    finish_search(cx);
    cx.simulate_keystrokes("down");
    assert_eq!(fixture.palette(cx, |palette| palette.selection), 1);
    let PaletteTarget::Route(expected) = highlighted(cx) else {
        panic!("expected a note");
    };
    cx.simulate_input("a");
    cx.simulate_input("lt");
    cx.run_until_parked();
    assert_eq!(
        fixture.palette(cx, |palette| palette.query.clone()),
        "cobalt"
    );
    assert!(matches!(highlighted(cx), PaletteTarget::Route(route) if route == expected));
    finish_search(cx);
    assert!(matches!(highlighted(cx), PaletteTarget::Route(route) if route == expected));
    cx.simulate_keystrokes("enter");
    assert_eq!(
        fixture.app.read_with(cx, |app, _| app.route.clone()),
        expected
    );
}

#[gpui::test]
fn switching_projects_starts_on_the_previous_one(cx: &mut TestAppContext) {
    let (fixture, cx) = open(&["Trip"], cx);
    enter_projects(cx);
    assert_eq!(
        fixture.labels(cx),
        [
            "Work",
            "Atlas",
            "Open project…",
            "New project…",
            "All project options…"
        ]
    );
    assert_eq!(fixture.selected(cx), "Work");

    // Work has no file here, so opening it ends in an error that names it.
    cx.simulate_keystrokes("enter");
    assert!(!fixture.is_open(cx));
    fixture.app.read_with(cx, |app, _| {
        assert!(app.library_state.snapshot().is_none());
        assert!(app.library_state.error().unwrap().contains("Work.castle"));
    });
}

#[gpui::test]
fn arrows_and_tab_move_through_projects_and_typing_filters_them(cx: &mut TestAppContext) {
    let (fixture, cx) = open(&["Trip"], cx);
    enter_projects(cx);
    cx.simulate_keystrokes("down tab");
    assert_eq!(fixture.selected(cx), "Open project…");
    cx.simulate_keystrokes("up up up");
    assert_eq!(fixture.selected(cx), "All project options…");
    cx.simulate_input("atl");
    cx.run_until_parked();
    assert_eq!(fixture.labels(cx), ["Atlas"]);

    // Choosing the project that is already open only closes the palette.
    cx.simulate_keystrokes("enter");
    assert!(!fixture.is_open(cx));
    assert!(
        fixture
            .app
            .read_with(cx, |app, _| app.library_state.snapshot().is_some())
    );
}

#[gpui::test]
fn escape_steps_back_to_the_search_before_closing(cx: &mut TestAppContext) {
    let (fixture, cx) = open(&["Trip"], cx);
    enter_projects(cx);
    cx.simulate_input("work");
    cx.simulate_keystrokes("escape");
    finish_search(cx);
    assert_eq!(
        fixture.palette(cx, |palette| palette.query.clone()),
        "switch"
    );
    assert_eq!(fixture.selected(cx), "Switch project…");
    cx.simulate_input(" project");
    finish_search(cx);
    assert_eq!(fixture.selected(cx), "Switch project…");
    cx.simulate_keystrokes("escape");
    assert!(!fixture.is_open(cx));
}

#[gpui::test]
fn opening_a_file_that_is_not_a_project_says_so(cx: &mut TestAppContext) {
    let (fixture, cx) = open(&["Trip"], cx);
    let other = fixture.folder.path().join("todo.txt");
    fs::write(&other, "Buy seeds").unwrap();
    enter_projects(cx);
    cx.simulate_input("open");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    assert!(!fixture.is_open(cx));
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![other]));
    cx.run_until_parked();
    assert!(fixture.feedback(cx).unwrap().contains(".castle"));
    assert!(
        fixture
            .app
            .read_with(cx, |app, _| app.library_state.snapshot().is_some())
    );
}

#[gpui::test]
fn new_project_asks_where_to_save_it(cx: &mut TestAppContext) {
    let (fixture, cx) = open(&["Trip"], cx);
    enter_projects(cx);
    cx.simulate_input("new");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    assert!(!fixture.is_open(cx));
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    assert!(!fixture.project("Untitled").exists());
}

#[gpui::test]
fn all_project_options_open_the_full_page(cx: &mut TestAppContext) {
    let (fixture, cx) = open(&["Trip"], cx);
    enter_projects(cx);
    cx.simulate_keystrokes("up enter");
    assert!(!fixture.is_open(cx));
    assert!(
        fixture
            .app
            .read_with(cx, |app, _| app.library_chooser_visible)
    );
}

#[gpui::test]
fn new_project_explains_why_it_waits_for_unsaved_changes(cx: &mut TestAppContext) {
    let (fixture, cx) = open(&["Trip"], cx);
    fixture.app.update(cx, |app, _| app.calendar.saving = true);
    enter_projects(cx);
    cx.simulate_input("new");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    assert!(!cx.did_prompt_for_new_path());
    assert!(fixture.feedback(cx).unwrap().contains("pending changes"));
}

#[gpui::test]
fn a_divider_separates_actions_from_everything_else(cx: &mut TestAppContext) {
    let (fixture, cx) = open(&["Trip"], cx);
    let first_in_group = |cx: &VisualTestContext| {
        fixture.palette(cx, |palette| {
            (0..palette.rows.len())
                .filter(|index| palette.starts_group(*index))
                .map(|index| palette.rows[index].label.clone())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(first_in_group(cx), ["Notes"]);
    enter_projects(cx);
    assert_eq!(first_in_group(cx), ["Open project…"]);
    cx.simulate_input("atlas");
    cx.run_until_parked();
    assert!(first_in_group(cx).is_empty());
}

#[gpui::test]
fn every_row_has_its_own_artwork(cx: &mut TestAppContext) {
    use gpui::AssetSource;

    let (fixture, cx) = open(&["Trip"], cx);
    let check = |cx: &VisualTestContext| {
        fixture.palette(cx, |palette| {
            assert!(!palette.rows.is_empty());
            for row in &palette.rows {
                if matches!(row.target, PaletteTarget::Project { .. }) {
                    assert_eq!(row.icon.as_str(), "castle");
                    continue;
                }
                let path = format!("16/{}", row.icon);
                assert!(
                    matches!(crate::ui::icons::IconAssets.load(&path), Ok(Some(_))),
                    "{} has no {path}",
                    row.label
                );
            }
        });
    };
    check(cx);
    // Page suggestions only appear in a search.
    for query in ["browse", "schedule", "relationships", "json", "task"] {
        cx.simulate_input(query);
        finish_search(cx);
        check(cx);
        cx.simulate_keystrokes("cmd-a backspace");
    }
    enter_projects(cx);
    check(cx);
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod controller {
    use super::*;
    use crate::ui::dictation::TestEvent;
    use castle_controller::{Reading, listen};

    fn gamepad(
        cx: &mut VisualTestContext,
    ) -> impl Fn(Option<Reading>, &mut VisualTestContext) + use<> {
        let (send, receive) = async_channel::unbounded();
        cx.update(|window, cx| {
            window.activate_window();
            listen::<CastleApp>(receive, cx);
        });
        cx.run_until_parked();
        move |sample, cx| {
            send.try_send(sample).unwrap();
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(20));
            cx.run_until_parked();
        }
    }

    #[gpui::test]
    fn dictates_a_query_and_opens_the_selected_note(cx: &mut TestAppContext) {
        let (fixture, cx) = open(&["Cobalt blue", "Cobalt green"], cx);
        let input = gamepad(cx);
        let talk = Some(Reading {
            north: true,
            ..Default::default()
        });
        let neutral = Some(Reading::default());
        input(talk, cx);
        let old = fixture.app.read_with(cx, |app, _| app.speech_events());
        input(None, cx);
        let _ = old.try_send(TestEvent::Final("discard".into()));
        cx.run_until_parked();
        assert!(fixture.palette(cx, |palette| palette.query.is_empty()));

        input(talk, cx);
        let speech = fixture.app.read_with(cx, |app, _| app.speech_events());
        input(neutral, cx);
        speech.try_send(TestEvent::Final("Cobalt".into())).unwrap();
        finish_search(cx);
        assert_eq!(
            fixture.palette(cx, |palette| palette.query.clone()),
            "Cobalt"
        );
        input(
            Some(Reading {
                left: [0., -1.],
                ..Default::default()
            }),
            cx,
        );
        assert_eq!(fixture.palette(cx, |palette| palette.selection), 1);
        input(
            Some(Reading {
                dpad: [0., 1.],
                ..Default::default()
            }),
            cx,
        );
        assert_eq!(fixture.palette(cx, |palette| palette.selection), 0);
        let PaletteTarget::Route(expected) =
            fixture.palette(cx, |palette| palette.selected_target().unwrap())
        else {
            panic!("expected a note");
        };
        input(
            Some(Reading {
                south: true,
                ..Default::default()
            }),
            cx,
        );
        assert_eq!(
            fixture.app.read_with(cx, |app, _| app.route.clone()),
            expected
        );
        assert!(!fixture.is_open(cx));
        input(
            Some(Reading {
                r1: true,
                ..Default::default()
            }),
            cx,
        );
        assert_eq!(
            fixture.app.read_with(cx, |app, _| app.route.clone()),
            Route::RelationshipGraph
        );
    }

    #[gpui::test]
    fn respects_window_focus_and_keyboard_dictation(cx: &mut TestAppContext) {
        let (fixture, cx) = open(&["Harbor"], cx);
        let input = gamepad(cx);
        let talk = Some(Reading {
            north: true,
            ..Default::default()
        });
        let search = Some(Reading {
            west: true,
            ..Default::default()
        });
        let neutral = Some(Reading::default());
        input(talk, cx);
        cx.deactivate_window();
        input(neutral, cx);
        input(search, cx);
        assert!(fixture.is_open(cx));
        assert!(cx.debug_bounds("dictation-preview").is_none());
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();

        cx.simulate_keystrokes("ctrl-shift-d");
        let speech = fixture.app.read_with(cx, |app, _| app.speech_events());
        input(talk, cx);
        input(neutral, cx);
        input(None, cx);
        speech
            .try_send(TestEvent::Preview("Harbor".into()))
            .unwrap();
        cx.run_until_parked();
        assert!(cx.debug_bounds("dictation-preview").is_some());
        input(
            Some(Reading {
                east: true,
                ..Default::default()
            }),
            cx,
        );
        assert!(fixture.is_open(cx));
        assert!(cx.debug_bounds("dictation-preview").is_none());
        input(search, cx);
        assert!(!fixture.is_open(cx));
        input(neutral, cx);
        input(search, cx);
        assert!(fixture.is_open(cx));
    }
}
