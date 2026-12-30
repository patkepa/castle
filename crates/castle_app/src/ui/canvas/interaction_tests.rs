use super::{edge_path::Side, *};
use castle_app::SessionLauncher;
use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, point, px};
use std::{fs, path::Path};

mod clipboard;
mod drawing;
mod pan;
mod ports;
mod quality;
mod rename;
mod resize;
mod tasks;
mod toolbars;
mod widgets;

pub(super) fn canvas_window(
    cx: &mut TestAppContext,
) -> (
    Entity<CastleApp>,
    &mut gpui::VisualTestContext,
    tempfile::TempDir,
) {
    canvas_fixture(cx, false)
}

fn canvas_fixture(
    cx: &mut TestAppContext,
    use_atlas: bool,
) -> (
    Entity<CastleApp>,
    &mut gpui::VisualTestContext,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("library");
    fs::create_dir(&library).unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if use_atlas {
        crate::ui::copy_example_library(&library);
    }
    fs::create_dir_all(library.join("canvas")).unwrap();
    fs::write(
        library.join("canvas/test.canvas"),
        r#"{
        "nodes": [
            {"id":"a","type":"text","text":"First","x":0,"y":0,"width":200,"height":120},
            {"id":"b","type":"text","text":"Second","x":300,"y":0,"width":200,"height":120}
        ],
        "edges":[{"id":"ab","fromNode":"a","toNode":"b","label":"Original"}]
    }"#,
    )
    .unwrap();
    let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
        crate::ui::import_test_project(&library),
        &repo,
        dir.path().join("cache"),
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
    let document = session.client().open_canvas("test.canvas".into()).unwrap();
    cx.update(gpui_kit::init);
    cx.update(crate::ui::bind_keys);
    let mut content = None;
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            let mut app = CastleApp::new(
                SessionLauncher::new(repo, dir.path().join("cache")),
                Ok(vec![]),
                Ok(None),
                cx,
            );
            app.library_chooser_visible = false;
            app.library_state.activate(session.epoch());
            app.library_state.apply(ready);
            cx.on_release(move |_, _| drop(events)).detach();
            app.client = Some(session.client());
            app.session = Some(session);
            app.route = Route::Canvas;
            let mut board = OpenCanvas::new(document, cx.focus_handle());
            board.drawing.styles = app.ink_styles();
            app.canvas.active = Some(board);
            app
        });
        content = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let app = content.expect("Castle window content");
    (app, cx, dir)
}

#[gpui::test]
fn agent_selection_uses_the_open_group_and_only_its_internal_edges(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    app.update(cx, |app, _| {
        let active = app.canvas.active.as_mut().unwrap();
        active.document.data = JsonCanvas::parse(r#"{
            "nodes": [
                {"id":"group","type":"group","label":"API","x":0,"y":0,"width":500,"height":250},
                {"id":"a","type":"text","text":"Unsaved edit","x":10,"y":30,"width":200,"height":120},
                {"id":"b","type":"text","text":"Worker","x":250,"y":30,"width":200,"height":120},
                {"id":"c","type":"text","text":"Private","x":450,"y":30,"width":200,"height":120}
            ],
            "edges":[
                {"id":"ab","fromNode":"a","toNode":"b","label":"queue"},
                {"id":"bc","fromNode":"b","toNode":"c","label":"private"}
            ],
            "castleDrawings":[{"private":true}]
        }"#).unwrap();
        active.selected.insert("group".into());
        let (board, count) = app.code_canvas_selection().unwrap();
        assert_eq!(count, 3);
        let selection = app.code_canvas_data(&board, true).unwrap();
        assert_eq!(selection.nodes.len(), 3);
        assert_eq!(selection.nodes[1].text("text"), Some("Unsaved edit"));
        assert_eq!(selection.edges.len(), 1);
        assert_eq!(selection.edges[0].id, "ab");
        assert!(selection.extensions.is_empty());
        let all = app.code_canvas_data(&board, false).unwrap();
        assert_eq!(all.nodes.len(), 4);
        assert!(!all.extensions.is_empty());
    });
}

fn save_and_read_board(
    app: &Entity<CastleApp>,
    cx: &mut gpui::VisualTestContext,
) -> CanvasDocument {
    cx.simulate_keystrokes("cmd-s");
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_new_path());
    app.read_with(cx, |view, _| {
        let path = view.current_board().unwrap();
        view.client.as_ref().unwrap().open_canvas(path).unwrap()
    })
}

fn position(
    app: &Entity<CastleApp>,
    cx: &gpui::VisualTestContext,
    x: i64,
    y: i64,
) -> gpui::Point<gpui::Pixels> {
    cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        a.scroll.bounds().origin + a.viewport.position(x, y)
    })
}

#[gpui::test]
fn canvas_sidebar_can_start_creation_without_moving_the_board(cx: &mut TestAppContext) {
    use gpui_kit::test::TestQueryExt;

    let (app, cx, _fixture) = canvas_window(cx);
    cx.update(|window, _| assert!(window.try_find_by_label("Refresh canvases").is_none()));
    let bounds = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().scroll.bounds())
    };
    let board = bounds(cx);
    let trigger = cx.debug_bounds("canvas-new").unwrap().center();
    cx.simulate_click(trigger, Modifiers::default());
    cx.read(|cx| assert!(app.read(cx).canvas.creating.is_some()));
    assert_eq!(bounds(cx), board);
}

#[gpui::test]
fn canvas_pointer_and_keyboard_edits_share_selection_and_history(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    let pos = |x, y, cx: &gpui::VisualTestContext| position(&app, cx, x, y);
    let board_bounds = cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().scroll.bounds());
    let first = pos(100, 50, cx);
    cx.simulate_click(first, Modifiers::default());
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(active.scroll.bounds(), board_bounds);
        assert!(!active.details_open);
    });
    let second = pos(400, 50, cx);
    cx.simulate_click(
        second,
        Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    let counts = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| {
            let active = app.read(cx).canvas.active.as_ref().unwrap();
            (
                active.selected.len(),
                active.document.data.nodes.len(),
                active.document.data.edges.len(),
            )
        })
    };
    assert_eq!(counts(cx), (2, 2, 1));
    let second = pos(400, 50, cx);
    let end = second + point(px(34.), px(10.));
    cx.simulate_mouse_down(second, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.read(|cx| {
        let data = &app.read(cx).canvas.active.as_ref().unwrap().document.data;
        assert!(data.nodes[0].x > 0);
        assert_eq!(data.nodes[1].x - data.nodes[0].x, 300);
    });
    cx.simulate_keystrokes("cmd-d");
    assert_eq!(counts(cx), (2, 4, 2));
    cx.simulate_keystrokes("backspace");
    assert_eq!(counts(cx), (0, 2, 1));
    cx.simulate_keystrokes("cmd-z cmd-a");
    assert_eq!(counts(cx), (4, 4, 2));
    cx.simulate_keystrokes("t");
    let position = pos(220, 180, cx);
    cx.simulate_click(position, Modifiers::default());
    cx.simulate_input("A new card");
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(
            active.document.data.nodes.last().unwrap().text("text"),
            Some("A new card")
        );
        assert!(active.inline_text);
    });
}

#[gpui::test]
fn canvas_marquee_group_resize_and_pointer_zoom(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    let start = position(&app, cx, -15, -15);
    let end = position(&app, cx, 510, 135);
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };
    cx.simulate_mouse_down(start, MouseButton::Left, shift);
    cx.simulate_mouse_move(end, MouseButton::Left, shift);
    cx.simulate_mouse_up(end, MouseButton::Left, shift);
    cx.read(|cx| {
        assert_eq!(
            app.read(cx).canvas.active.as_ref().unwrap().selected.len(),
            2
        )
    });
    let group = cx.debug_bounds("group-canvas-selection").unwrap().center();
    cx.simulate_click(group, Modifiers::default());
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        let group = active.selected_node().unwrap();
        assert_eq!(group.kind, CanvasNodeKind::Group);
        assert!(group.x < 0 && group.y < 0 && group.width > 500);
    });
    let corner = cx
        .debug_bounds("canvas-selected-bottom-right")
        .unwrap()
        .center();
    cx.simulate_mouse_down(corner, MouseButton::Left, Modifiers::default());
    let release = corner + point(px(27.), px(43.));
    cx.simulate_mouse_move(release, MouseButton::Left, shift);
    cx.simulate_mouse_up(release, MouseButton::Left, shift);
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        let original = &active.undo.back().unwrap().nodes[0];
        let resized = active.selected_node().unwrap();
        assert!(resized.width > original.width);
        assert!(
            (resized.height as f64 * original.width as f64 / original.height as f64
                - resized.width as f64)
                .abs()
                < 2.
        );
    });
    let pointer = position(&app, cx, 100, 50);
    let world = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| {
            app.read(cx)
                .canvas
                .active
                .as_ref()
                .unwrap()
                .canvas_world_point(Some(pointer))
        })
    };
    let before = world(cx);
    let zoom = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().viewport.zoom)
    };
    let initial = zoom(cx);
    cx.simulate_event(gpui::ScrollEvent {
        position: pointer,
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(30.))),
        ..Default::default()
    });
    assert!(zoom(cx) > initial);
    let after = world(cx);
    assert!((before.0 - after.0).abs() < 1e-4 && (before.1 - after.1).abs() < 1e-4);
}

#[gpui::test]
fn zoom_preserves_wrapped_markdown_layout(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    app.update(cx, |this, _| {
        let active = this.canvas.active.as_mut().unwrap();
        active.document.data.nodes.truncate(1);
        active.document.data.nodes[0].set_text("text", "`alpha` `bravo` `charlie` `delta` `echo`");
    });
    let mut baseline = None;
    for zoom in [1., 0.5, 1.5, 1.] {
        app.update(cx, |this, cx| {
            this.canvas.active.as_mut().unwrap().viewport = CanvasViewport { x: 0., y: 0., zoom };
            cx.notify();
        });
        cx.run_until_parked();
        let height = cx
            .debug_bounds("canvas-markdown-block-0")
            .unwrap()
            .size
            .height;
        let expected = *baseline.get_or_insert(height) * zoom as f32;
        assert!(
            (height - expected).abs() <= px(1.),
            "height {height:?} at {zoom}x, expected {expected:?}"
        );
    }
}

#[gpui::test]
fn structured_rows_reflow_after_resize_and_text_edits(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    let mut measure = |width, text: &str| {
        app.update(cx, |this, cx| {
            let active = this.canvas.active.as_mut().unwrap();
            active.initial_fit = false;
            active.viewport = CanvasViewport {
                x: 0.,
                y: 0.,
                zoom: 1.,
            };
            active.document.data.nodes.truncate(1);
            active.document.data.edges.clear();
            let card = &mut active.document.data.nodes[0];
            card.width = width;
            card.height = 500;
            card.set_text("text", text);
            cx.notify();
        });
        cx.run_until_parked();
        let block = cx.debug_bounds("canvas-markdown-block-0").unwrap();
        let row = cx.debug_bounds("canvas-structured-row-0").unwrap();
        (block.size.height, row.size.height)
    };
    let text = "- **A list** with enough words to wrap across several lines in the narrow card.";
    let wide = measure(600, text);
    let narrow = measure(140, text);
    assert!(narrow.0 > wide.0 && narrow.1 > wide.1);
    let short = measure(140, "- **Short**");
    assert!(short.0 < narrow.0 && short.1 < narrow.1);
    assert_eq!(measure(140, text), narrow);
}

#[gpui::test]
fn fractional_zoom_preserves_each_wrap_and_glyph_position(cx: &mut TestAppContext) {
    let (_, cx, _fixture) = canvas_window(cx);
    let text = "What helps someone feel invited to participate in a neighborhood?";
    let mut baseline = None;
    for zoom in [1.0_f32, 0.173, 0.399, 0.733, 0.999, 1.001, 1.417, 2.09] {
        let (_, lines) = cx.draw(
            point(px(0.), px(0.)),
            gpui::size(
                gpui::AvailableSpace::Definite(px(159.) * zoom),
                gpui::AvailableSpace::MaxContent,
            ),
            |window, _| {
                window.set_rem_size(px(12.) * zoom);
                CanvasText::new(text, f64::from(zoom))
            },
        );
        let line = &lines[0];
        let breaks: Vec<_> = line
            .wrap_boundaries
            .iter()
            .map(|b| line.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix].index)
            .collect();
        assert!(!breaks.is_empty());
        let positions: Vec<_> = line
            .unwrapped_layout
            .runs
            .iter()
            .flat_map(|run| run.glyphs.iter().map(|g| g.position.x / zoom))
            .collect();
        let (expected_breaks, expected_positions) =
            baseline.get_or_insert_with(|| (breaks.clone(), positions.clone()));
        assert_eq!(&breaks, expected_breaks, "wraps at {zoom}x");
        assert_eq!(positions.len(), expected_positions.len());
        for (x, expected) in positions.iter().zip(expected_positions.iter()) {
            assert!((*x - *expected).abs() < px(0.001), "glyph moved at {zoom}x");
        }
    }
}

#[gpui::test]
fn atlas_tables_and_numbered_lists_keep_board_row_positions(cx: &mut TestAppContext) {
    verify_atlas_groups(cx, false);
}

#[cfg(target_os = "macos")]
#[gpui::test]
fn atlas_tables_and_numbered_lists_scale_as_one_image_with_core_text(cx: &mut TestAppContext) {
    let fonts = std::sync::Arc::new(gpui_apple::AppleTextSystem::new());
    let mut native =
        TestAppContext::build_with_text_system(cx.dispatcher.clone(), None, fonts.clone());
    native.update(|cx| cx.set_global(CanvasTextRaster::new(fonts)));
    verify_atlas_groups(&mut native, true);
}

fn verify_atlas_groups(cx: &mut TestAppContext, raster: bool) {
    let table_path = "notes/research/third_places.md";
    let list_path = "projects/neighborhood_atlas/research_plan.md";
    let (app, cx, _fixture) = canvas_fixture(cx, true);
    for (path, width, last_row) in [
        (table_path, 580, "canvas-structured-row-4"),
        (list_path, 260, "canvas-structured-row-2"),
    ] {
        app.update(cx, |this, _| {
            let active = this.canvas.active.as_mut().unwrap();
            active.document.data.nodes.truncate(1);
            active.document.data.edges.clear();
            let card = &mut active.document.data.nodes[0];
            card.width = width;
            card.height = 500;
            card.kind = castle_runtime::CanvasNodeKind::File;
            card.set_text("file", path);
        });
        let mut baseline = None;
        for zoom in [1., 0.235, 0.37, 0.49, 0.504, 0.713, 0.93, 1.12] {
            app.update(cx, |this, cx| {
                let active = this.canvas.active.as_mut().unwrap();
                active.initial_fit = false;
                active.viewport = CanvasViewport { x: 0., y: 0., zoom };
                cx.notify();
            });
            cx.run_until_parked();
            let first = cx.debug_bounds("canvas-markdown-block-0").unwrap();
            let separation = if raster {
                let image = cx
                    .debug_bounds("canvas-structured-image")
                    .expect("the sample should paint one texture for the whole table or list");
                image.origin.y + image.size.height - first.origin.y
            } else {
                cx.debug_bounds(last_row).unwrap().origin.y - first.origin.y
            };
            let expected = *baseline.get_or_insert(separation) * zoom as f32;
            assert!(
                (separation - expected).abs() <= px(1.),
                "row moved at {zoom}x: {separation:?}, expected {expected:?}"
            );
        }
    }
}

#[gpui::test]
fn wheel_zoom_over_overflowing_text_preserves_its_position_in_the_card(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    app.update(cx, |this, cx| {
        let active = this.canvas.active.as_mut().unwrap();
        active.document.data.nodes.truncate(1);
        active.document.data.edges.clear();
        active.document.data.nodes[0].set_text("text", "A paragraph of card text.\n\n".repeat(32));
        cx.notify();
    });
    cx.run_until_parked();
    let pointer = position(&app, cx, 90, 65);
    assert!(cx.debug_bounds("canvas-markdown-block-31").is_none());
    let initial = cx.debug_bounds("canvas-markdown-block-0").unwrap().origin;
    let zoom = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().viewport.zoom)
    };
    let initial_zoom = zoom(cx);
    let initial_inset = initial.y - position(&app, cx, 0, 0).y;
    for delta in [-40., 40.] {
        cx.simulate_event(gpui::ScrollEvent {
            position: pointer,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(delta))),
            ..Default::default()
        });
        if delta < 0. {
            let card = position(&app, cx, 0, 0);
            let block = cx.debug_bounds("canvas-markdown-block-0").unwrap().origin;
            assert!(zoom(cx) < initial_zoom);
            let expected_inset = initial_inset * (zoom(cx) / initial_zoom) as f32;
            assert!((block.y - card.y - expected_inset).abs() <= px(1.));
        }
    }
    let final_position = cx.debug_bounds("canvas-markdown-block-0").unwrap().origin;
    assert!((final_position.y - initial.y).abs() <= px(1.));
}

#[gpui::test]
fn canvas_connects_ports_and_creates_connected_cards_atomically(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    let click = position(&app, cx, 70, 50);
    cx.simulate_click(click, Modifiers::default());
    let port = ports::approach(&app, cx, "a", Side::Right);
    let target = position(&app, cx, 300, 65);
    cx.simulate_mouse_down(port, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        let edge = active.selected_edge().unwrap();
        assert_eq!((&*edge.from_node, &*edge.to_node), ("a", "b"));
        assert_eq!(edge.properties["fromSide"], "right");
        assert_eq!(edge.properties["toSide"], "left");
    });
    let click = position(&app, cx, 70, 50);
    cx.simulate_click(click, Modifiers::default());
    let port = ports::approach(&app, cx, "a", Side::Right);
    let empty = position(&app, cx, 225, -45);
    cx.simulate_mouse_down(port, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(empty, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(empty, MouseButton::Left, Modifiers::default());
    let add = cx
        .debug_bounds("canvas-connected-New card")
        .unwrap()
        .center();
    cx.simulate_click(add, Modifiers::default());
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(active.document.data.nodes.len(), 3);
        assert_eq!(active.document.data.edges.len(), 3);
    });
    cx.simulate_keystrokes("escape cmd-z");
    cx.read(|cx| {
        let data = &app.read(cx).canvas.active.as_ref().unwrap().document.data;
        assert_eq!((data.nodes.len(), data.edges.len()), (2, 2));
    });
    cx.simulate_keystrokes("l");
    let empty = position(&app, cx, 220, 170);
    cx.simulate_click(empty, Modifiers::default());
    cx.simulate_input("example.invalid/path");
    cx.simulate_keystrokes("enter");
    cx.read(|cx| {
        assert_eq!(
            app.read(cx)
                .canvas
                .active
                .as_ref()
                .unwrap()
                .selected_node()
                .unwrap()
                .text("url"),
            Some("https://example.invalid/path")
        )
    });
    let reopened = save_and_read_board(&app, cx);
    cx.read(|cx| {
        assert_eq!(
            reopened.data,
            app.read(cx).canvas.active.as_ref().unwrap().document.data
        )
    });
}

#[gpui::test]
fn wheel_zoom_moves_gradually_from_a_fit_below_25_percent(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    app.update(cx, |this, cx| {
        this.canvas.active.as_mut().unwrap().document.data.nodes[1].x = 20_000;
        this.fit_canvas(false, cx);
    });
    let zoom = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().viewport.zoom)
    };
    let fitted = zoom(cx);
    assert!(fitted < 0.25);
    let pointer = cx.read(|cx| {
        app.read(cx)
            .canvas
            .active
            .as_ref()
            .unwrap()
            .scroll
            .bounds()
            .center()
    });
    let scroll = |dy, cx: &mut gpui::VisualTestContext| {
        cx.simulate_event(gpui::ScrollEvent {
            position: pointer,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(dy))),
            ..Default::default()
        })
    };
    scroll(-1., cx);
    assert_eq!(zoom(cx), fitted);
    scroll(1., cx);
    assert!(zoom(cx) > fitted && zoom(cx) < fitted * 1.01);
    scroll(-2., cx);
    assert_eq!(zoom(cx), fitted);
}

#[gpui::test]
#[ignore = "release-mode Canvas zoom timing probe"]
fn canvas_zoom_draw_times(cx: &mut TestAppContext) {
    let (app, cx, fixture) = canvas_window(cx);
    let image = fixture.path().join("library/perf.png");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/app-icons/castle.png"),
        image,
    )
    .unwrap();
    for scene in ["empty", "cards", "long-notes", "edges", "dense-pan", "maps"] {
        app.update(cx, |this, cx| {
            let active = this.canvas.active.as_mut().unwrap();
            active.initial_fit = false;
            active.viewport = CanvasViewport { x: 0., y: 0., zoom: 1. };
            active.change += 1;
            let data = &mut active.document.data;
            data.nodes.clear();
            data.edges.clear();
            let count = match scene {
                "cards" | "long-notes" => 36,
                "maps" => 100,
                "edges" => 1000,
                "dense-pan" => 5000,
                _ => 0,
            };
            for index in 0..count {
                let (x, y) = if scene == "dense-pan" { ((index % 150) * 260, (index / 150) * 180) } else if scene == "edges" {
                    (index * 260, 100)
                } else {
                    ((index % 6) * 180, (index / 6) * 120)
                };
                let mut node = CanvasNode {
                    id: index.to_string(),
                    kind: CanvasNodeKind::Text,
                    x,
                    y,
                    width: 170,
                    height: 110,
                    properties: Default::default(),
                };
                if scene == "maps" {
                    node.set_text("text", format!("Site {index}"));
                    node.attach_element("castle.map", 1, serde_json::json!({"pins": [{
                        "id": "p1", "label": "Market", "latitude": 52.23, "longitude": 21.01
                    }]})).unwrap();
                } else if !matches!(scene, "edges" | "dense-pan") && index % 4 == 0 {
                    node.kind = CanvasNodeKind::File;
                    node.set_text("file", "perf.png");
                } else {
                    let section = "# Heading\n\n- **bold** entry\n- [a link](https://example.com)\n\nparagraph\n\n";
                    node.set_text("text", section.repeat(if scene == "long-notes" { 6 } else { 1 }));
                }
                data.nodes.push(node);
                if matches!(scene, "edges" | "dense-pan") && index > 0 {
                    data.edges.push(CanvasEdge {
                        id: format!("edge-{index}"),
                        from_node: (index - 1).to_string(),
                        to_node: index.to_string(),
                        properties: Default::default(),
                    });
                }
            }
            cx.notify();
        });
        cx.run_until_parked();
        let mut times = Vec::new();
        for i in 0..110 {
            let elapsed = cx.update(|window, cx| {
                app.update(cx, |this, cx| {
                    let viewport = &mut this.canvas.active.as_mut().unwrap().viewport;
                    let phase = ((i % 80) as f64 - 40.).abs() / 40.;
                    viewport.zoom = if scene == "empty" {
                        0.25 + phase * 0.25
                    } else {
                        0.6 + phase * 0.5
                    };
                    if scene == "dense-pan" {
                        viewport.x = i as f64 * 24.;
                        viewport.y = i as f64 * 12.;
                    }
                    cx.notify();
                });
                window.refresh();
                let start = std::time::Instant::now();
                window.draw(cx).clear(cx);
                start.elapsed().as_micros()
            });
            if i >= 10 {
                times.push(elapsed);
            }
        }
        times.sort_unstable();
        println!(
            "CANVAS_BENCH {scene} p95={} max={} us",
            times[94], times[99]
        );
    }
}

#[gpui::test]
fn canvas_candidates_include_crossing_edges_and_invalidate_after_edits(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    app.update(cx, |this, _| {
        let active = this.canvas.active.as_mut().unwrap();
        active.initial_fit = false;
        active.viewport = CanvasViewport {
            x: 0.,
            y: 0.,
            zoom: 1.,
        };
        let room = active.scroll.bounds().size;
        assert!(room.width > px(0.) && room.height > px(0.));
        let data = &mut active.document.data;
        data.nodes[0].x = -20_000;
        data.nodes[1].x = 20_000;
        let mut distant = data.nodes[1].clone();
        for index in 0..1000 {
            distant.id = format!("remote-{index}");
            distant.x += 300;
            data.nodes.push(distant.clone());
        }
        active.change += 1;
        let (nodes, edges) = active.spatial.borrow_mut().candidates(active);
        assert!(nodes.is_empty());
        assert_eq!(edges, vec![0]);
        active.document.data.nodes[1].x = 35;
        active.change += 1;
        let (nodes, edges) = active.spatial.borrow_mut().candidates(active);
        assert_eq!(nodes, vec![1]);
        assert_eq!(edges, vec![0]);
        active.inline_text = true;
        active.selected.insert("a".into());
        assert_eq!(active.spatial.borrow_mut().candidates(active).0, vec![0, 1]);
    });
}

/// A canvas in the library holding cards for two tasks, with a live client.
fn task_canvas_window(
    cx: &mut TestAppContext,
) -> (
    Entity<CastleApp>,
    &mut gpui::VisualTestContext,
    (tempfile::TempDir, LibrarySession),
    std::sync::mpsc::Receiver<RuntimeEvent>,
) {
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("library");
    fs::create_dir_all(library.join("tasks")).unwrap();
    for (slug, title, body) in [("design", "Design", "- [ ] Sketch"), ("build", "Build", "")] {
        fs::write(
            library.join(format!("tasks/{slug}.md")),
            format!(
                "---\ntype: task\nschema_version: 1\nid: task_{slug}\nstatus: todo\ndescription: '**Review** the plan'\n---\n\n# {title}\n\n{body}\n"
            ),
        )
        .unwrap();
    }
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::create_dir_all(library.join("canvas")).unwrap();
    fs::write(
        library.join("canvas/tasks.canvas"),
        r#"{
        "nodes": [
            {"id":"a","type":"file","file":"tasks/design.md","x":0,"y":0,"width":300,"height":170},
            {"id":"b","type":"file","file":"tasks/build.md","x":500,"y":0,"width":300,"height":170}
        ],
        "edges":[]
    }"#,
    )
    .unwrap();
    let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
        crate::ui::import_test_project(&library),
        &repo,
        dir.path().join("cache"),
    ));
    let ready = loop {
        let event = events.recv_timeout(Duration::from_secs(30)).unwrap();
        if matches!(event, RuntimeEvent::LibraryReady { .. }) {
            break event;
        }
    };
    let document = session.client().open_canvas("tasks.canvas".into()).unwrap();
    cx.update(gpui_kit::init);
    cx.update(crate::ui::bind_keys);
    let mut content = None;
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            let mut app = CastleApp::new(
                SessionLauncher::new(repo, dir.path().join("cache")),
                Ok(vec![]),
                Ok(None),
                cx,
            );
            app.library_chooser_visible = false;
            app.library_state.activate(session.epoch());
            app.library_state.apply(ready);
            app.client = Some(session.client());
            app.route = Route::Canvas;
            let mut board = OpenCanvas::new(document, cx.focus_handle());
            board.drawing.styles = app.ink_styles();
            app.canvas.active = Some(board);
            app
        });
        content = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    cx.update(|window, cx| {
        use gpui_kit::test::TestWindowExt;
        window.resize(gpui::size(px(1400.), px(900.)));
        window.render_frame(cx);
    });
    (
        content.expect("Castle window content"),
        cx,
        (dir, session),
        events,
    )
}

/// Applies library events until the library has changed.
fn apply_content_change(
    app: &Entity<CastleApp>,
    cx: &mut gpui::VisualTestContext,
    events: &std::sync::mpsc::Receiver<RuntimeEvent>,
) {
    loop {
        let event = events.recv_timeout(Duration::from_secs(30)).unwrap();
        let changed = matches!(event, RuntimeEvent::ContentChanged { .. });
        app.update(cx, |app, cx| app.apply_runtime_event(event, cx));
        if changed {
            break;
        }
    }
    cx.run_until_parked();
}

#[gpui::test]
fn wiring_two_task_cards_relates_the_tasks_and_draws_their_arrow(cx: &mut TestAppContext) {
    let (app, cx, fixture, events) = task_canvas_window(cx);
    cx.read(|cx| {
        let library = app.read(cx).library_state.snapshot().unwrap();
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(
            active
                .document
                .data
                .nodes
                .iter()
                .all(|node| super::task_cards::task_for_node(library, node).is_some())
        );
    });
    let click = position(&app, cx, 150, 110);
    cx.simulate_click(click, Modifiers::default());
    let port = ports::approach(&app, cx, "a", Side::Right);
    let target = position(&app, cx, 650, 85);
    cx.simulate_mouse_down(port, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(matches!(
            active.connection,
            connections::Connection::Relate { .. }
        ));
        assert!(
            active.document.data.edges.is_empty(),
            "no arrow before the choice"
        );
    });
    let blocks = cx.debug_bounds("canvas-relate-blocks").unwrap().center();
    cx.simulate_click(blocks, Modifiers::default());
    cx.run_until_parked();
    apply_content_change(&app, cx, &events);
    cx.read(|cx| {
        let app = app.read(cx);
        let library = app.library_state.snapshot().unwrap();
        let build = library
            .tasks
            .iter()
            .find(|task| task.id == "task_build")
            .unwrap();
        assert_eq!(build.blocked_by_task_ids, ["task_design"]);
        assert!(build.waiting);
        let edges = &app.canvas.active.as_ref().unwrap().document.data.edges;
        assert_eq!(edges.len(), 1);
        assert_eq!((&*edges[0].from_node, &*edges[0].to_node), ("a", "b"));
        assert_eq!(edges[0].properties["castleRelation"], "blocks");
    });
    let _ = fixture;
}

#[gpui::test]
fn a_sub_task_dropped_from_a_task_card_is_created_placed_and_joined(cx: &mut TestAppContext) {
    let (app, cx, _fixture, events) = task_canvas_window(cx);
    let click = position(&app, cx, 150, 110);
    cx.simulate_click(click, Modifiers::default());
    let port = ports::approach(&app, cx, "a", Side::Bottom);
    let empty = position(&app, cx, 150, 420);
    cx.simulate_mouse_down(port, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(empty, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(empty, MouseButton::Left, Modifiers::default());
    let sub_task = cx
        .debug_bounds("canvas-connected-Sub-task")
        .unwrap()
        .center();
    cx.simulate_click(sub_task, Modifiers::default());
    cx.simulate_input("Wireframes");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let joined = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| {
            let app = app.read(cx);
            let library = app.library_state.snapshot().unwrap();
            let data = &app.canvas.active.as_ref().unwrap().document.data;
            let Some(card) = data
                .nodes
                .iter()
                .find(|node| node.text("file") == Some("tasks/wireframes.md"))
            else {
                return false;
            };
            let task = library
                .tasks
                .iter()
                .find(|task| task.id == "task_wireframes");
            task.is_some_and(|task| task.parent_task_id == "task_design")
                && data.edges.iter().any(|edge| {
                    edge.from_node == "a"
                        && edge.to_node == card.id
                        && edge.properties["castleRelation"] == "subtask"
                })
        })
    };
    for _ in 0..6 {
        if joined(cx) {
            break;
        }
        apply_content_change(&app, cx, &events);
    }
    assert!(joined(cx));
    cx.read(|cx| {
        let data = &app.read(cx).canvas.active.as_ref().unwrap().document.data;
        assert_eq!(data.nodes.len(), 3);
        assert_eq!(
            data.edges.len(),
            1,
            "the relation's arrow, not a plain one too"
        );
    });
}

#[cfg(target_os = "macos")]
#[gpui::test]
#[ignore]
fn zz_bench_frames(cx: &mut TestAppContext) {
    let fonts = std::sync::Arc::new(gpui_apple::AppleTextSystem::new());
    let mut native =
        gpui::TestAppContext::build_with_text_system(cx.dispatcher.clone(), None, fonts.clone());
    native.update(|cx| cx.set_global(super::text_raster::CanvasTextRaster::new(fonts)));
    let (app, cx, _dir) = canvas_window(&mut native);
    cx.simulate_resize(gpui::size(px(1728.), px(1080.)));
    app.update(cx, |this, cx| {
        let a = this.canvas.active.as_mut().unwrap();
        let t = a.document.data.nodes[0].clone();
        let e = a.document.data.edges[0].clone();
        a.document.data.nodes.clear();
        a.document.data.edges.clear();
        for i in 0..150i64 {
            let mut n = t.clone();
            n.id = format!("n{i}");
            n.x = (i % 15) * 320;
            n.y = (i / 15) * 260;
            n.width = 280;
            n.height = 220;
            n.set_text("text", format!("# Card {i}\n\nA paragraph with **bold** text and a [link](https://example.com) that wraps over lines.\n\n- first item {i}\n- second item\n- third item"));
            a.document.data.nodes.push(n);
            if i > 0 {
                let mut e = e.clone();
                e.id = format!("e{i}");
                e.from_node = format!("n{}", i - 1);
                e.to_node = format!("n{i}");
                a.document.data.edges.push(e);
            }
        }
        a.change += 1;
        a.initial_fit = false;
        cx.notify();
    });
    cx.run_until_parked();
    for zoom in [1.0, 0.5, 0.3] {
        let mut times = Vec::new();
        for i in 0..40 {
            app.update(cx, |this, cx| {
                let a = this.canvas.active.as_mut().unwrap();
                a.viewport.zoom = zoom;
                a.viewport.x = i as f64 * 5.;
                a.viewport.y = 0.;
                cx.notify();
            });
            let start = std::time::Instant::now();
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            times.push(start.elapsed().as_secs_f64() * 1000.);
        }
        let mut t = times.split_off(10);
        t.sort_by(f64::total_cmp);
        println!(
            "BENCH zoom {zoom}: median {:.1}ms p95 {:.1}ms",
            t[15], t[28]
        );
    }
}

#[gpui::test]
fn model_card_orbit_is_one_undoable_change_and_footer_moves_card(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    let center = position(&app, cx, 100, 45);
    let footer = position(&app, cx, 100, 115);
    app.update(cx, |this, cx| {
        let active = this.canvas.active.as_mut().unwrap();
        let card = &mut active.document.data.nodes[0];
        card.kind = CanvasNodeKind::File;
        card.properties.clear();
        card.set_text("file", "assets/canvas/sample.glb");
        let original = card.clone();
        this.begin_canvas_drag("a", center, None, cx);
        for dx in [10., 20., 40.] {
            this.move_canvas_drag(center + point(px(dx), px(12.)), false, cx);
        }
        this.finish_canvas_drag(cx);
        let active = this.canvas.active.as_mut().unwrap();
        let rotated = &active.document.data.nodes[0];
        assert_eq!(rotated.x, original.x);
        assert!(rotated.properties.contains_key("castle3d"));
        assert_eq!(active.undo.len(), 1);
        assert!(active.step_history(false));
        assert_eq!(active.document.data.nodes[0], original);
        this.begin_canvas_drag("a", footer, None, cx);
        this.move_canvas_drag(footer + point(px(50.), px(10.)), false, cx);
        this.finish_canvas_drag(cx);
        let moved = &this.canvas.active.as_ref().unwrap().document.data.nodes[0];
        assert!(moved.x > original.x);
        assert!(!moved.properties.contains_key("castle3d"));
    });
}
