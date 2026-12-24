use super::*;
use crate::ui::motion::advance_frame;
use castle_app::SessionLauncher;
use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
use gpui::{Modifiers, TestAppContext};
use gpui_kit::test::TestWindowExt;
use std::{fs, path::Path, time::Duration};

#[gpui::test]
fn graph_camera_and_inspector_follow_pointer_controls(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("library");
    let cache = dir.path().join("cache");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::create_dir_all(library.join("people")).unwrap();
    fs::write(library.join("people/test.md"), "---\ntype: person\nschema_version: 1\nid: person_test\nname: Test\nalignment: [friend]\nrelation: positive\nknown_from: [unknown]\nlocation: unknown\ntags: [relationship]\n---\n\n# Test\n").unwrap();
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
