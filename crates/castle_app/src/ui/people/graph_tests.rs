use super::{presentation::Shape, *};
use crate::ui::motion::advance_frame;
use castle_app::SessionLauncher;
use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
use gpui::{Focusable, Modifiers, TestAppContext, VisualTestContext, size};
use gpui_kit::test::TestWindowExt;
use std::{fs, path::Path, time::Duration};

fn open<'a>(
    cx: &'a mut TestAppContext,
    temp: &Path,
) -> (Entity<CastleApp>, &'a mut VisualTestContext, LibrarySession) {
    let library = temp.join("library");
    let cache = temp.join("cache");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
        crate::ui::import_test_project(&library),
        &repo,
        &cache,
    ));
    let ready = loop {
        let event = events.recv_timeout(Duration::from_secs(30)).unwrap();
        if let RuntimeEvent::ServiceStatus { status, .. } = &event {
            assert_ne!(
                status.kind,
                castle_runtime::ServiceStatusKind::Unavailable,
                "{}",
                status.message
            );
        }
        if matches!(event, RuntimeEvent::LibraryReady { .. }) {
            break event;
        }
    };
    cx.update(crate::theme::init_kit);
    cx.update(crate::ui::bind_keys);
    let mut content = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| {
            let mut app =
                CastleApp::new(SessionLauncher::new(repo, cache), Ok(vec![]), Ok(None), cx);
            app.library_state.activate(session.epoch());
            app.library_state.apply(ready);
            app.library_chooser_visible = false;
            app.route = Route::RelationshipGraph;
            app.people.simulation_running = false;
            app
        });
        content = Some(app.clone());
        gpui_kit::base::Root::new(app, window, cx)
    });
    let app = content.unwrap();
    cx.update(|window, cx| window.render_frame(cx));
    (app, cx, session)
}

fn add_person(folder: &Path, id: &str, name: &str, group: &str, extra: &str) {
    fs::write(
        folder.join(format!("{id}.md")),
        format!("---\ntype: person\nschema_version: 1\nid: person_{id}\nname: {name}\nalignment: [friend]\nrelation: positive\nknown_from: [{group}]\nlocation: unknown\ntags: [relationship]\n{extra}---\n\n# {name}\n"),
    ).unwrap();
}

#[gpui::test]
fn keyboard_follows_visible_people_and_respects_tree_and_search(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("library/people");
    fs::create_dir_all(&folder).unwrap();
    add_person(&folder, "beta", "Beta", "work", "");
    add_person(&folder, "alpha", "Alpha", "work", "");
    let (app, cx, _session) = open(cx, dir.path());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.people.mode = Mode::Split;
            app.people.browser = Browser::List;
            app.focus_shell(window, cx);
            cx.notify();
        });
        window.render_frame(cx);
    });
    let selected = |cx: &VisualTestContext| app.read_with(cx, |app, _| app.people.selected.clone());
    cx.simulate_keystrokes("down");
    assert_eq!(selected(cx).as_deref(), Some("person:person_alpha"));
    cx.simulate_keystrokes("end down");
    assert_eq!(selected(cx).as_deref(), Some("person:person_beta"));
    app.update(cx, |app, cx| {
        app.people.browser = Browser::Tree;
        cx.notify();
    });
    cx.run_until_parked();
    app.read_with(cx, |app, _| {
        let view = app
            .people_view(app.library_state.snapshot().unwrap())
            .unwrap();
        let index = RelationshipIndex::new(view, true, None);
        let matches = view.nodes.iter().map(|n| n.id.as_str()).collect();
        let rows = app.people.hierarchy(&index, &matches, false);
        let current = app.people.selected_row(&rows).unwrap();
        assert_eq!(rows[current].node.label, "Beta");
    });
    cx.simulate_keystrokes("home");
    let group = selected(cx);
    assert!(group.is_some());
    cx.simulate_keystrokes("left down");
    assert_eq!(selected(cx), group);
    cx.simulate_keystrokes("right right");
    assert_ne!(selected(cx), group);
    cx.simulate_keystrokes("left");
    assert_eq!(selected(cx), group);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.people
                .search
                .update(cx, |input, cx| input.set_text("Beta", cx));
            window.focus(&app.people.search.focus_handle(cx), cx);
            cx.notify();
        });
        window.render_frame(cx);
    });
    cx.simulate_keystrokes("end");
    assert_eq!(selected(cx), group);
    cx.update(|window, cx| app.update(cx, |app, cx| app.focus_shell(window, cx)));
    cx.simulate_keystrokes("end");
    assert_eq!(selected(cx).as_deref(), Some("person:person_beta"));
    app.update(cx, |app, cx| {
        app.people.search.update(cx, |input, cx| input.clear(cx));
        app.set_people_mode(Mode::Graph, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("up");
    assert_eq!(selected(cx).as_deref(), Some("person:person_alpha"));
}

#[gpui::test]
fn remove_person_requires_confirmation_and_can_be_restored(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("library/people");
    fs::create_dir_all(&folder).unwrap();
    add_person(&folder, "ada", "Ada", "family", "");
    let (app, cx, session) = open(cx, dir.path());
    let client = session.client();
    let note_id = app.update(cx, |app, cx| {
        app.client = Some(client.clone());
        app.people.mode = Mode::Split;
        app.select_relationship("person:person_ada", cx);
        app.selected_person().unwrap().note_id.clone()
    });
    let original = client.read_source(note_id.clone()).unwrap().markdown;
    for answer in ["Cancel", "Move to Trash"] {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("person-remove", cx);
        });
        cx.run_until_parked();
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(answer);
        cx.run_until_parked();
        if answer == "Cancel" {
            assert!(client.read_source(note_id.clone()).is_ok());
            assert!(app.read_with(cx, |app, _| app.selected_person().is_some()));
        }
    }
    assert!(client.read_source(note_id.clone()).is_err());
    assert!(app.read_with(cx, |app, _| app.people.selected.is_none()));
    let trash = client.trash_items().unwrap();
    assert_eq!(trash.len(), 1);
    client.restore_trash_item(trash[0].id.clone()).unwrap();
    assert_eq!(client.read_source(note_id).unwrap().markdown, original);
}

#[gpui::test]
fn graph_fits_people_dragged_beyond_the_old_plane(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("library/people");
    fs::create_dir_all(&folder).unwrap();
    add_person(&folder, "ada", "Ada", "family", "");
    let (app, cx, _session) = open(cx, dir.path());
    app.update(cx, |app, _| {
        let view = app
            .people_view(app.library_state.snapshot().unwrap())
            .unwrap();
        let (width, height) = (view.width, view.height);
        let people = &mut app.people;
        let (x, y) = people.simulation.position("root:owner").unwrap();
        assert_eq!((x, y), (width / 2., height / 2.));
        let id = "person:person_ada";
        people.zoom = 1.;
        people.drag = Some(GraphDrag {
            start: Point::default(),
            target: DragTarget::Node {
                id: id.into(),
                x,
                y,
            },
        });
        people.move_graph_drag(point(px(1200.), px(750.)), width, height);
        people.drag = None;
        assert_eq!(people.pins[id], (x + 1200., y + 750.));
        people.pins.insert("root:owner".into(), (0., 0.));
        assert!(people.fit_graph());
        let viewport = people.graph_scroll.bounds();
        for &(x, y) in people.pins.values() {
            let at = viewport.origin
                + people.graph_origin
                + point(px(x * people.zoom), px(y * people.zoom));
            assert!(viewport.contains(&at));
        }
    });
}

#[gpui::test]
fn graph_camera_and_inspector_follow_pointer_controls(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("library/people");
    fs::create_dir_all(&folder).unwrap();
    add_person(&folder, "test", "Test", "unknown", "");
    let (app, cx, _session) = open(cx, dir.path());
    let (viewport, root) = cx.read(|cx| {
        let state = &app.read(cx).people;
        let viewport = state.graph_scroll.bounds();
        let (x, y) = state.simulation.position("root:owner").unwrap();
        (
            viewport,
            viewport.origin + state.graph_origin + point(px(x * state.zoom), px(y * state.zoom)),
        )
    });
    assert!(viewport.contains(&root));
    cx.update(|window, cx| {
        let handle = app.read(cx).people.node_focus["root:owner"].clone();
        handle.focus(window, cx);
        window.render_frame(cx);
    });
    assert!(cx.debug_bounds("focused-graph-label").is_some());
    cx.update(|_, cx| cx.set_reduce_motion(false));
    cx.simulate_click(root, Modifiers::default());
    assert_eq!(
        cx.read(|cx| app.read(cx).people.selected.clone())
            .as_deref(),
        Some("root:owner")
    );
    let inspector = cx.debug_bounds("graph-inspector").unwrap();
    assert!(viewport.contains(&inspector.center()));
    assert_eq!(
        cx.read(|cx| app.read(cx).people.graph_scroll.bounds()),
        viewport
    );
    advance_frame(cx, 100);
    assert!(cx.read(|cx| app.read(cx).people.centering.is_some()));
    assert!(cx.debug_bounds("graph-inspector").unwrap().left() < inspector.left());
    let start = viewport.origin + point(px(18.), viewport.size.height - px(20.));
    let end = start + point(px(32.), px(-10.));
    let origin = cx.read(|cx| app.read(cx).people.graph_origin);
    cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    cx.simulate_mouse_move(end, MouseButton::Left, Default::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
    advance_frame(cx, 300);
    assert!(cx.read(|cx| app.read(cx).people.centering.is_none()));
    assert_eq!(
        cx.read(|cx| app.read(cx).people.graph_origin),
        origin + (end - start)
    );
    let zoom = cx.read(|cx| app.read(cx).people.zoom);
    let minus = cx.debug_bounds("graph-zoom-out").unwrap().center();
    cx.simulate_click(minus, Default::default());
    assert!(cx.read(|cx| app.read(cx).people.zoom) < zoom);
}

#[gpui::test]
fn graph_menus_offer_focus_and_only_people_have_a_castle_link(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("library/people");
    fs::create_dir_all(&folder).unwrap();
    add_person(&folder, "ada", "Ada", "family", "");
    let (app, cx, _session) = open(cx, dir.path());
    for (id, has_link) in [("person:person_ada", true), ("root:owner", false)] {
        cx.update(|window, cx| {
            let handle = app.read(cx).people.node_focus[id].clone();
            handle.focus(window, cx);
            window.render_frame(cx);
        });
        cx.simulate_keystrokes("shift-f10");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("person-open-note").is_none());
            let menu = window.within("popup-menu");
            assert!(menu.try_find_by_label("Focus node").is_some());
            assert_eq!(
                menu.try_find_by_label("Copy Castle link").is_some(),
                has_link
            );
            for label in ["Open", "Copy wiki link", "Copy record ID", "Copy node ID"] {
                assert!(menu.try_find_by_label(label).is_none());
            }
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
}

#[gpui::test]
fn settled_edges_replay_until_geometry_style_or_camera_changes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("library/people");
    fs::create_dir_all(&folder).unwrap();
    add_person(&folder, "ada", "Ada", "family", "");
    let (app, cx, _session) = open(cx, dir.path());
    cx.update(|window, cx| {
        let id = "person:person_ada";
        app.update(cx, |app, _| {
            app.people.auto_fit = false;
            app.people.zoom = 0.38;
            let (x, y) = app.people.simulation.position("root:owner").unwrap();
            app.people.graph_origin = app.people.graph_scroll.bounds().size.center()
                - point(px(x * app.people.zoom), px(y * app.people.zoom));
        });
        window.draw(cx).clear(cx);
        let initial = presentation::EDGE_PAINTS.get();
        window.draw(cx).clear(cx);
        assert_eq!(presentation::EDGE_PAINTS.get(), initial);
        app.update(cx, |app, _| {
            let (x, y) = app.people.simulation.position(id).unwrap();
            app.people.pins.insert(id.into(), (x + 25., y));
        });
        window.draw(cx).clear(cx);
        assert_eq!(presentation::EDGE_PAINTS.get(), initial + 1);
        app.update(cx, |app, _| app.people.hovered = Some(id.into()));
        window.draw(cx).clear(cx);
        assert_eq!(presentation::EDGE_PAINTS.get(), initial + 2);
        app.update(cx, |app, _| app.people.graph_origin.x += px(10.));
        window.draw(cx).clear(cx);
        assert_eq!(presentation::EDGE_PAINTS.get(), initial + 3);
        window.draw(cx).clear(cx);
        assert_eq!(presentation::EDGE_PAINTS.get(), initial + 3);

        // A live drag bypasses the stationary layer, even if a frame arrives
        // before the pointer moves. Releasing it restores replay.
        app.update(cx, |app, _| {
            app.people.drag = Some(GraphDrag {
                start: Point::default(),
                target: DragTarget::Background(app.people.graph_origin),
            });
        });
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        assert_eq!(presentation::EDGE_PAINTS.get(), initial + 5);
        app.update(cx, |app, _| app.people.drag = None);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        assert_eq!(presentation::EDGE_PAINTS.get(), initial + 6);
    });
}

#[gpui::test]
fn someone_without_room_for_a_name_is_still_easy_to_hit(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("library/people");
    fs::create_dir_all(&folder).unwrap();
    add_person(&folder, "ada", "Ada", "family", "");
    add_person(&folder, "bob", "Bob", "family", "");
    let (app, cx, _session) = open(cx, dir.path());
    let id = "person:person_ada";
    let center = cx.update(|window, cx| {
        let viewport = app.read(cx).people.graph_scroll.bounds();
        app.update(cx, |app, _| {
            let people = &mut app.people;
            people.auto_fit = false;
            people.zoom = 0.5;
            // Leave room for both 20 px hit targets, but not for their names.
            people.graph.roomy_zoom = 1.;
            // Keep the owner clear of the two test targets.
            people.pins.insert("root:owner".into(), (200., 200.));
            people.pins.insert(id.into(), (800., 500.));
            people.pins.insert("person:person_bob".into(), (842., 500.));
            people.graph_origin = viewport.size.center() - point(px(400.), px(250.));
        });
        window.render_frame(cx);
        let scale = window.scale_factor();
        let center = viewport.center().scale(scale);
        assert!(window.painted_quads().iter().any(|q| {
            q.bounds.contains(&center)
                && q.content_mask.bounds.contains(&center)
                && q.bounds.size.width.0 == 13. * scale
                && q.bounds.size.height.0 == 9. * scale
                && q.background.as_solid().is_some_and(|color| color.a == 1.)
        }));
        viewport.center()
    });
    // The brick ends six pixels from its center, what can be clicked ten.
    cx.simulate_click(center - point(px(9.), px(0.)), Modifiers::default());
    assert_eq!(
        cx.read(|cx| app.read(cx).people.selected.clone())
            .as_deref(),
        Some(id)
    );
}

#[test]
fn culling_keeps_crossings_partial_names_and_unmeasured_graphs() {
    let viewport =
        presentation::Viewport::new(point(px(-200.), px(-100.)), size(px(300.), px(200.)));
    let start = point(100., 150.);
    let end = point(600., 250.);
    assert!(viewport.clip_edge(start, end).is_some());
    assert!(viewport.clip_edge(start, point(150., 250.)).is_none());
    // The bounding box overlaps the top left corner, the line misses it.
    assert!(viewport.clip_edge(start, point(220., 0.)).is_none());
    assert!(viewport.clip_edge(end, start).is_some());
    assert!(
        viewport
            .clip_edge(point(300., 200.), point(300., 200.))
            .is_none()
    );
    let (name, brick) = (Shape::new(220., 36.), Shape::new(13., 9.));
    assert!(viewport.contains_node(point(100., 150.), name));
    assert!(!viewport.contains_node(point(100., 150.), brick));
    assert!(viewport.contains_node(point(250., 84.), name));
    assert!(!viewport.contains_node(point(250., 40.), name));
    let unmeasured = presentation::Viewport::new(Point::default(), Default::default());
    assert!(unmeasured.contains_node(point(1200., 700.), brick));
    assert!(unmeasured.clip_edge(start, end).is_some());
}

#[gpui::test]
fn filtering_remaps_edges_and_refreshes_the_current_search(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("library/people");
    fs::create_dir_all(&folder).unwrap();
    add_person(&folder, "ada", "Ada", "work/studio/design", "");
    add_person(&folder, "bob", "Bob", "family", "");
    let (app, cx, _session) = open(cx, dir.path());
    cx.update(|window, cx| {
        let ada = "person:person_ada";
        let parent = |state: &PeopleState| {
            let slot = state.simulation.slot(ada).unwrap();
            state
                .graph
                .edges
                .iter()
                .find(|e| e.target == slot)
                .unwrap()
                .source
        };
        let state = &app.read(cx).people;
        assert_eq!(
            Some(parent(state)),
            state.simulation.slot("company:work:studio")
        );
        let focus = state.node_focus[ada].clone();
        app.update(cx, |app, cx| {
            app.people
                .search
                .update(cx, |search, cx| search.set_text("  ADA ", cx));
            app.people.show_departments = true;
            app.people.filter_revision += 1;
        });
        window.render_frame(cx);
        let state = &app.read(cx).people;
        assert_eq!(
            Some(parent(state)),
            state.simulation.slot("department:work:studio:design")
        );
        assert_eq!(state.node_focus[ada], focus);
        assert!(state.graph.nodes[state.simulation.slot(ada).unwrap()].matched);
        app.update(cx, |app, _| {
            app.people.excluded.insert("work".into());
            app.people.filter_revision += 1;
        });
        window.render_frame(cx);
        let state = &app.read(cx).people;
        assert!(state.simulation.slot(ada).is_none());
        assert!(!state.graph.nodes.iter().any(|node| node.matched));
        assert_eq!(state.graph.edges.len(), 2);
        app.update(cx, |app, _| app.people.set_grouping("relation"));
        window.render_frame(cx);
        let state = &app.read(cx).people;
        assert!(state.graph.nodes[state.simulation.slot(ada).unwrap()].matched);
        assert_eq!(
            Some(parent(state)),
            state.simulation.slot("category:positive")
        );
    });
}

#[gpui::test]
fn unchanged_layout_stays_settled_until_a_connection_changes(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("library/people");
    fs::create_dir_all(&folder).unwrap();
    add_person(
        &folder,
        "ada",
        "Ada",
        "work",
        "relation_to:\n  - person: \"[[people/bob]]\"\n    relation: positive\n",
    );
    add_person(&folder, "bob", "Bob", "family", "");
    let (app, cx, _session) = open(cx, dir.path());
    cx.update(|window, cx| {
        app.update(cx, |app, _| {
            let people = &mut app.people;
            while people.simulation.active() {
                people.simulation.step(&people.pins, None);
            }
            // Force a refresh without changing any nodes or connections.
            people.graph_key = None;
        });
        window.render_frame(cx);
        assert!(!app.read(cx).people.simulation.active());
        app.update(cx, |app, _| {
            app.people.show_relations = false;
            app.people.filter_revision += 1;
        });
        window.render_frame(cx);
        assert!(app.read(cx).people.simulation.active());
    });
}

#[gpui::test]
#[ignore = "generates a large people graph to measure GPUI redraws"]
fn measure_people_graph(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("library/people");
    fs::create_dir_all(&folder).unwrap();
    const PEOPLE: usize = 600;
    for i in 0..PEOPLE {
        let relation = if i % 5 == 0 {
            format!(
                "relation_to:\n  - person: \"[[people/test{}]]\"\n    relation: positive\n",
                (i + 17) % PEOPLE
            )
        } else {
            String::new()
        };
        add_person(
            &folder,
            &format!("test{i}"),
            &format!("Contact {:04}", (i * 193) % PEOPLE),
            &format!("group{}", i % 12),
            &relation,
        );
    }
    let (app, cx, _session) = open(cx, dir.path());
    cx.update(|window, cx| {
        let viewport = app.read(cx).people.graph_scroll.bounds().size;
        eprintln!("{PEOPLE} contacts, viewport {viewport:?}");
        for (case, zoom, query, running, pan, selected) in [
            ("overview pan", 0.38, "", false, true, false),
            ("overview simulation", 0.38, "", true, true, false),
            ("search pan", 0.38, "contact 001", false, true, false),
            ("zoomed pan", 1.65, "", false, true, false),
            ("zoomed simulation", 1.65, "", true, true, false),
            ("settled redraw", 0.38, "", false, false, false),
            ("inspector redraw", 0.38, "", false, false, true),
            ("inspector pan", 0.38, "", false, true, true),
        ] {
            app.update(cx, |app, cx| {
                app.people.simulation_running = running;
                app.people.auto_fit = false;
                app.people.zoom = zoom;
                app.people.selected = selected.then(|| "person:person_test0".into());
                app.people
                    .search
                    .update(cx, |search, cx| search.set_text(query, cx));
            });
            let mut timings = Vec::new();
            for frame in 0..85 {
                app.update(cx, |app, _| {
                    let offset = if pan {
                        ((frame % 20) as f32 - 10.) * 3.
                    } else {
                        0.
                    };
                    let (x, y) = app.people.simulation.position("root:owner").unwrap();
                    app.people.graph_origin = point(
                        viewport.width / 2. - px(x * zoom) + px(offset),
                        viewport.height / 2. - px(y * zoom),
                    );
                });
                let start = Instant::now();
                // A normal draw lets GPUI replay unchanged child views.
                // render_frame forces a full refresh, even on a settled graph.
                window.draw(cx).clear(cx);
                if frame >= 10 {
                    timings.push(start.elapsed());
                }
            }
            timings.sort_unstable();
            eprintln!(
                "{case}: median {:?}, p90 {:?}",
                timings[timings.len() / 2],
                timings[timings.len() * 9 / 10]
            );
        }
    });
}

#[gpui::test]
fn grouping_remembers_filters_across_views_but_not_projects(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("library/people");
    fs::create_dir_all(&folder).unwrap();
    add_person(&folder, "test", "Test", "work", "");
    let (app, cx, _session) = open(cx, dir.path());
    app.update(cx, |app, cx| {
        app.people.excluded.insert("work".into());
        app.people.set_grouping("relation");
        assert!(app.people.excluded.is_empty());
        app.people.excluded.insert("positive".into());
        app.set_people_mode(Mode::Split, cx);
        assert_eq!(app.people.grouping, "relation");
        app.people.set_grouping("known_from");
        assert!(app.people.excluded.contains("work"));
        app.people.set_grouping("relation");
        assert!(app.people.excluded.contains("positive"));
        app.people.reset(cx);
        app.people.set_grouping("relation");
        assert!(app.people.excluded.is_empty());
    });
}
