use super::*;
use crate::ui::motion::advance_frame;
use gpui_kit::test::TestWindowExt;

fn second_click(cx: &mut gpui::VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    cx.simulate_event(gpui::MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(gpui::MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers: Modifiers::default(),
        click_count: 2,
    });
}

#[gpui::test]
fn selecting_and_editing_keep_the_card_content_in_place(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    advance_frame(cx, 16);
    app.update(cx, |view, cx| {
        let board = view.canvas.active.as_mut().unwrap();
        board.document.data.nodes.truncate(1);
        board.document.data.edges.clear();
        board.document.data.nodes[0].set_text(
            "text",
            "# Title\n\nA paragraph long enough to wrap across lines.",
        );
        cx.notify();
    });
    for zoom in [0.713, 0.75, 1., 1.2, 1.5] {
        app.update(cx, |view, cx| {
            let board = view.canvas.active.as_mut().unwrap();
            board.viewport = CanvasViewport {
                x: -180.,
                y: -110.,
                zoom,
            };
            cx.notify();
        });
        cx.run_until_parked();
        let at = position(&app, cx, 100, 50);
        let preview = cx.debug_bounds("canvas-card-markdown").unwrap();
        let heading = cx.debug_bounds("canvas-markdown-block-0").unwrap();
        let paragraph = cx.debug_bounds("canvas-markdown-block-1").unwrap();
        cx.simulate_click(at, Modifiers::default());
        assert_eq!(cx.debug_bounds("canvas-markdown-block-1"), Some(paragraph));
        second_click(cx, at);
        assert_eq!(cx.debug_bounds("note-editor"), Some(preview));
        assert_eq!(cx.debug_bounds("note-block-0"), Some(heading));
        assert_eq!(cx.debug_bounds("note-block-1"), Some(paragraph));
        cx.simulate_keystrokes("escape");
        assert_eq!(cx.debug_bounds("canvas-markdown-block-1"), Some(paragraph));
        cx.simulate_click(position(&app, cx, 250, 140), Modifiers::default());
    }
}

#[gpui::test]
fn the_white_only_travels_between_two_selected_cards(cx: &mut TestAppContext) {
    use crate::ui::brick::tests::white;
    let (app, cx, _fixture) = canvas_window(cx);
    cx.update(|window, cx| {
        window.activate_window();
        cx.set_reduce_motion(false);
    });
    let frames = |cx: &mut gpui::VisualTestContext, n| {
        for _ in 0..n {
            advance_frame(cx, 16);
        }
    };
    let shapes = |cx: &mut gpui::VisualTestContext| cx.update(|window, _| white(window));
    let fragments = |cx: &mut gpui::VisualTestContext, x| {
        let area =
            gpui::Bounds::from_corners(position(&app, cx, x, 0), position(&app, cx, x + 200, 120));
        cx.update(|window, _| {
            let area = area.scale(window.scale_factor());
            window
                .painted_quads()
                .iter()
                .filter(|q| {
                    let visible = q.bounds.intersect(&q.content_mask.bounds);
                    area.contains(&visible.center())
                        && !visible.is_empty()
                        && q.background
                            .as_solid()
                            .is_some_and(|c| c.l == 1. && (0.1..1.).contains(&c.a))
                })
                .count()
        })
    };
    frames(cx, 32);
    let fallback = shapes(cx);
    let first = position(&app, cx, 100, 50);
    let second = position(&app, cx, 400, 50);
    cx.simulate_click(first, Modifiers::default());
    frames(cx, 11);
    assert!(fragments(cx, 0) > 8);
    frames(cx, 10);
    assert!(shapes(cx).iter().any(|b| b.contains(&first)));

    cx.simulate_click(second, Modifiers::default());
    frames(cx, 4);
    let between = position(&app, cx, 250, 50);
    assert!(
        shapes(cx)
            .iter()
            .any(|b| b.left() < between.x && b.right() > between.x)
    );
    frames(cx, 32);
    assert!(shapes(cx).iter().any(|b| b.contains(&second)));

    cx.simulate_keystrokes("escape");
    frames(cx, 4);
    assert!(fragments(cx, 300) > 8);
    frames(cx, 16);
    assert_eq!(shapes(cx), fallback);

    // Glitch Off fades a single rounded rectangle (up to five GPUI quads).
    cx.update(|_, cx| cx.set_global(crate::ui::brick::Glitch::Off));
    cx.simulate_click(first, Modifiers::default());
    frames(cx, 11);
    assert!((1..=5).contains(&fragments(cx, 0)));
    cx.update(|_, cx| cx.set_reduce_motion(true));
    frames(cx, 1);
    assert!(shapes(cx).iter().any(|b| b.contains(&first)));
    cx.simulate_click(position(&app, cx, 250, 140), Modifiers::default());
    assert_eq!(shapes(cx), fallback);
}

#[gpui::test]
fn new_cards_open_at_their_final_size_and_position(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    advance_frame(cx, 16);
    let at = position(&app, cx, 220, 180);
    second_click(cx, at);
    let first = cx.debug_bounds("note-editor").unwrap();
    advance_frame(cx, 250);
    assert_eq!(cx.debug_bounds("note-editor"), Some(first));
}

#[gpui::test]
fn double_click_types_immediately_and_undo_groups_continuous_typing(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    let at = position(&app, cx, 220, 180);
    second_click(cx, at);
    let text = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| {
            let active = app.read(cx).canvas.active.as_ref().unwrap();
            active
                .document
                .data
                .nodes
                .last()
                .unwrap()
                .text("text")
                .unwrap_or_default()
                .to_owned()
        })
    };
    for ch in "quick note".chars() {
        cx.simulate_input(&ch.to_string());
    }
    assert_eq!(text(cx), "quick note");
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(active.inline_text);
        assert_eq!(active.undo.len(), 2);
    });
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(text(cx), "");
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!((active.undo.len(), active.redo.len()), (1, 1));
    });
    cx.simulate_keystrokes("cmd-shift-z");
    assert_eq!(text(cx), "quick note");
    cx.simulate_input("s");
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.simulate_input("!");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(text(cx), "quick notes");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(text(cx), "quick note");
    cx.simulate_keystrokes("escape cmd-z");
    assert_eq!(text(cx), "");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(text(cx), "Second");
}

#[gpui::test]
fn escape_clears_selected_cards_and_connections_without_editing(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    cx.simulate_click(position(&app, cx, 100, 50), Modifiers::default());
    cx.simulate_keystrokes("cmd-a");
    assert!(cx.debug_bounds("group-canvas-selection").is_some());
    cx.simulate_keystrokes("escape backspace");
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(active.selected.is_empty());
        assert_eq!(active.document.data.nodes.len(), 2);
    });

    let label = cx.debug_bounds("canvas-edge-ab").unwrap().center();
    cx.simulate_click(label, Modifiers::default());
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(active.selected_edge.as_deref(), Some("ab"));
    });
    cx.simulate_keystrokes("escape backspace");
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(active.selected_edge.is_none() && active.value.is_none());
        assert_eq!(active.document.data.edges.len(), 1);
        assert!(active.undo.is_empty());
    });
}

#[gpui::test]
fn escape_reverts_a_pending_inspector_field_and_releases_selection(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    cx.simulate_click(position(&app, cx, 100, 50), Modifiers::default());
    let properties = cx.debug_bounds("canvas-properties").unwrap().center();
    cx.simulate_click(properties, Modifiers::default());
    cx.simulate_input("unapplied");
    cx.read(|cx| assert!(app.read(cx).canvas.active.as_ref().unwrap().has_draft(cx)));
    cx.simulate_keystrokes("escape");
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(active.selected.is_empty() && active.value.is_none());
        assert_eq!(active.document.data.nodes[0].text("text"), Some("First"));
    });
    cx.simulate_click(position(&app, cx, 400, 50), Modifiers::default());
    cx.read(|cx| {
        let view = app.read(cx);
        let active = view.canvas.active.as_ref().unwrap();
        assert_eq!(active.selected_text(), Some("Second"));
        assert!(!active.details_open && !active.dirty(cx));
        assert!(view.canvas.error.is_none());
    });
}

#[gpui::test]
fn group_drag_and_nudge_move_only_cards_inside_the_original_frame(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    cx.simulate_click(position(&app, cx, 100, 50), Modifiers::default());
    app.update(cx, |view, cx| view.group_canvas_selection(cx));
    cx.run_until_parked();
    let start = position(&app, cx, 100, -22);
    let end = position(&app, cx, 250, 8);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        let nodes = &active.document.data.nodes;
        assert_eq!(active.rect_for(&nodes[1]).x, 150);
        assert_eq!(active.rect_for(&nodes[2]).x, 300);
    });
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.simulate_keystrokes("right shift-left down shift-down");
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        let nodes = &active.document.data.nodes;
        assert_eq!((nodes[1].x, nodes[1].y), (141, 41));
        assert_eq!((nodes[2].x, nodes[2].y), (300, 0));
        assert_eq!(nodes[0].x, nodes[1].x - 30);
    });
    cx.simulate_keystrokes("cmd-d");
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        // The second card only partially overlaps the moved frame.
        assert_eq!(active.document.data.nodes.len(), 5);
        assert_eq!(active.document.data.edges.len(), 1);
        assert_eq!(active.movement_ids(), active.selected);
    });
}

#[gpui::test]
fn resizing_a_board_keeps_the_same_world_center(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
    let center = app.update(cx, |view, cx| {
        let board = view.canvas.active.as_mut().unwrap();
        board.viewport = CanvasViewport {
            x: 120.,
            y: -280.,
            zoom: 0.8,
        };
        cx.notify();
        board.canvas_world_point(None)
    });
    cx.simulate_resize(gpui::size(px(740.), px(510.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.simulate_next_frame(cx);
    });
    cx.run_until_parked();
    let after = app.read_with(cx, |app, _| {
        app.canvas.active.as_ref().unwrap().canvas_world_point(None)
    });
    assert!(
        (center.0 - after.0).abs() < 1. && (center.1 - after.1).abs() < 1.,
        "{center:?} -> {after:?}"
    );
}

#[gpui::test]
fn panning_interrupts_a_camera_move_and_reduced_motion_finishes_it(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    cx.update(|window, cx| {
        cx.set_reduce_motion(false);
        window.simulate_next_frame(cx);
    });
    cx.run_until_parked();
    cx.simulate_click(position(&app, cx, 100, 50), Modifiers::default());
    let view = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().viewport)
    };
    let start = view(cx);
    cx.simulate_keystrokes("shift-2");
    assert_eq!(view(cx), start);
    advance_frame(cx, 100);
    let moving = view(cx);
    assert_ne!(moving, start);
    app.update(cx, |view, cx| {
        view.canvas
            .active
            .as_mut()
            .unwrap()
            .pan_canvas(gpui::point(px(24.), px(0.)));
        cx.notify();
    });
    let panned = view(cx);
    advance_frame(cx, 500);
    assert_eq!(view(cx), panned);
    cx.simulate_keystrokes("shift-2");
    cx.update(|_, cx| cx.set_reduce_motion(true));
    advance_frame(cx, 16);
    let end = view(cx);
    assert_ne!(moving, end);
    app.update(cx, |app, cx| app.fit_canvas(true, cx));
    assert_eq!(view(cx), end);
}

#[gpui::test]
fn fit_needs_a_selection_and_controls_keep_screen_size(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    cx.simulate_click(position(&app, cx, 220, 180), Modifiers::default());
    let set_zoom = |zoom, cx: &mut gpui::VisualTestContext| {
        app.update(cx, |view, cx| {
            let active = view.canvas.active.as_mut().unwrap();
            active.viewport.zoom = zoom;
            cx.notify();
        });
        cx.run_until_parked();
    };
    set_zoom(0.20, cx);
    cx.simulate_keystrokes("shift-2");
    cx.read(|cx| {
        assert_eq!(
            app.read(cx).canvas.active.as_ref().unwrap().viewport.zoom,
            0.20
        )
    });
    app.update(cx, |view, cx| view.select_canvas_node("a", cx));
    cx.run_until_parked();
    let small = cx.debug_bounds("canvas-duplicate").unwrap().size;
    assert!(small.width >= px(32.));
    set_zoom(2.0, cx);
    assert_eq!(cx.debug_bounds("canvas-duplicate").unwrap().size, small);
    cx.simulate_keystrokes("shift-2");
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        let center = active.canvas_world_point(None);
        assert!((center.0 - 100.).abs() < 1. && (center.1 - 60.).abs() < 1.);
    });
}

#[gpui::test]
fn find_cycles_cards_without_modifying_them(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    cx.simulate_click(position(&app, cx, 220, 180), Modifiers::default());
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("S");
    let selection = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| {
            let active = app.read(cx).canvas.active.as_ref().unwrap();
            assert!(!active.dirty(cx));
            let node = active.selected_node().unwrap();
            assert!(
                (active.canvas_world_point(None).0 - (node.x + node.width / 2) as f64).abs() < 1.
            );
            node.id.clone()
        })
    };
    assert_eq!(selection(cx), "a");
    cx.simulate_keystrokes("enter");
    assert_eq!(selection(cx), "b");
    cx.simulate_keystrokes("down");
    assert_eq!(selection(cx), "a");
    cx.simulate_keystrokes("up");
    assert_eq!(selection(cx), "b");
    cx.update(|window, cx| window.click("canvas-find-close", cx));
    assert_eq!(selection(cx), "b");
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_keystrokes("escape");
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(active.find.is_none() && active.selected.is_empty());
    });
}

#[gpui::test]
fn note_search_accepts_a_result_or_an_explicit_file_path(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_fixture(cx, true);
    cx.simulate_click(position(&app, cx, 220, 180), Modifiers::default());
    let place = |cx: &mut gpui::VisualTestContext| {
        cx.simulate_keystrokes("f");
        cx.simulate_click(position(&app, cx, 220, 180), Modifiers::default());
    };
    place(cx);
    cx.simulate_input("third places");
    cx.simulate_keystrokes("enter");
    let file = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| {
            let active = app.read(cx).canvas.active.as_ref().unwrap();
            assert!(active.card_dialog.is_none());
            active
                .selected_node()
                .unwrap()
                .text("file")
                .unwrap()
                .to_owned()
        })
    };
    assert_eq!(file(cx), "notes/research/third_places.md");
    cx.simulate_keystrokes("ctrl-f");
    cx.simulate_input("Why third places matter");
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(active.find.is_some());
        let node = active.selected_node().unwrap();
        assert!((active.canvas_world_point(None).0 - (node.x + node.width / 2) as f64).abs() < 1.);
    });
    cx.simulate_keystrokes("escape");
    place(cx);
    cx.simulate_input("unmatched note xyz");
    cx.simulate_keystrokes("enter");
    cx.read(|cx| {
        assert!(
            app.read(cx)
                .canvas
                .active
                .as_ref()
                .unwrap()
                .card_dialog
                .is_some()
        )
    });
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("sketches/draft.pdf");
    cx.simulate_keystrokes("enter");
    assert_eq!(file(cx), "sketches/draft.pdf");
    place(cx);
    let second = cx.read(|cx| {
        app.read(cx).library_state.snapshot().unwrap().notes[1]
            .source_file
            .clone()
    });
    cx.simulate_keystrokes("down enter");
    assert_eq!(file(cx), second);
}

#[gpui::test]
fn context_menu_targets_the_clicked_card_and_empty_space(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    let first_item = |at, cx: &mut gpui::VisualTestContext| {
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
    };
    first_item(position(&app, cx, 400, 60), cx);
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(active.document.data.nodes.len(), 3);
        assert_eq!(active.selected_text(), Some("Second"));
    });
    first_item(position(&app, cx, 100, 190), cx);
    cx.simulate_input("from menu");
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(active.document.data.nodes.len(), 4);
        assert_eq!(active.selected_text(), Some("from menu"));
    });
}

#[gpui::test]
fn leaving_a_canvas_saves_edits_in_the_project_without_a_prompt(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    cx.simulate_click(position(&app, cx, 100, 50), Modifiers::default());
    cx.simulate_keystrokes("right");
    app.update(cx, |view, cx| {
        view.navigate_workspace(Navigation::push(Route::Tasks, None), cx);
    });
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_new_path());
    app.read_with(cx, |view, _| {
        assert_eq!(view.route, Route::Tasks);
        assert!(view.canvas.error.is_none());
        let saved = view
            .client
            .as_ref()
            .unwrap()
            .open_canvas("test.canvas".into())
            .unwrap();
        assert_eq!(saved.data.nodes[0].x, 1);
    });
}

#[gpui::test]
fn board_switch_waits_for_the_latest_save_and_restores_the_view(cx: &mut TestAppContext) {
    let (app, cx, (_dir, session), _events) = task_canvas_window(cx);
    let client = session.client();
    let source = client.create_canvas("Source".into()).unwrap();
    // TestWindowExt::render_frame draws the surface without firing the
    // platform's next-frame callbacks. Run its post-layout step explicitly.
    let settle_board = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        app.update(cx, |view, cx| view.restore_canvas_view(cx));
        cx.run_until_parked();
    };
    let first = source.file.relative_path.clone();
    let second = client
        .create_canvas("Destination".into())
        .unwrap()
        .file
        .relative_path;
    app.update(cx, |view, cx| {
        view.canvas.active = Some(OpenCanvas::new(source, cx.focus_handle()));
        cx.notify();
    });
    settle_board(cx);
    let center = cx.read(|cx| {
        app.read(cx)
            .canvas
            .active
            .as_ref()
            .unwrap()
            .scroll
            .bounds()
            .center()
    });
    cx.simulate_click(center, Modifiers::default());
    cx.simulate_keystrokes("t");
    cx.simulate_click(center, Modifiers::default());
    cx.simulate_input("saved");
    cx.simulate_keystrokes("escape cmd-a");
    let original = app.update(cx, |view, cx| {
        let active = view.canvas.active.as_mut().unwrap();
        active.viewport = CanvasViewport {
            x: 173.,
            y: -306.,
            zoom: 0.75,
        };
        let center = active.canvas_world_point(None);
        view.save_canvas(cx);
        view.nudge_canvas_selection(10, 0, cx);
        let x = view
            .canvas
            .active
            .as_ref()
            .unwrap()
            .selected_node()
            .unwrap()
            .x;
        view.open_canvas(second.clone(), cx);
        (center, x)
    });
    cx.run_until_parked();
    cx.read(|cx| {
        let state = &app.read(cx).canvas;
        assert!(state.error.is_none(), "{:?}", state.error);
        assert_eq!(
            state.active.as_ref().unwrap().document.file.relative_path,
            second
        );
    });
    let persisted = client.open_canvas(first.clone()).unwrap();
    assert_eq!(persisted.data.nodes[0].text("text"), Some("saved"));
    assert_eq!(persisted.data.nodes[0].x, original.1);
    app.update(cx, |view, cx| view.open_canvas(first.clone(), cx));
    settle_board(cx);
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(active.document.file.relative_path, first);
        assert_eq!(active.viewport.zoom, 0.75);
        assert_eq!(active.canvas_world_point(None), original.0);
    });

    // A conflicting save must leave both the board and unsaved change intact.
    app.update(cx, |view, cx| {
        let active = view.canvas.active.as_mut().unwrap();
        active.document.revision = "stale".into();
        view.select_all_canvas_nodes(cx);
        view.nudge_canvas_selection(10, 0, cx);
        view.open_canvas(second, cx);
    });
    cx.run_until_parked();
    cx.read(|cx| {
        let state = &app.read(cx).canvas;
        let active = state.active.as_ref().unwrap();
        assert_eq!(active.document.file.relative_path, first);
        assert!(active.dirty(cx));
        assert!(active.after_save.is_none());
        assert!(state.error.is_some());
    });
}

#[gpui::test]
fn canvas_markdown_formats_while_typing_and_keeps_its_toolbar_and_links(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    cx.update(|window, cx| {
        window.activate_window();
        app.update(cx, |view, cx| view.activate_canvas_card("a", window, cx));
    });
    cx.simulate_accessibility_activation();
    cx.simulate_keystrokes("cmd-a");
    for ch in "**Plan**".chars() {
        cx.simulate_input(&ch.to_string());
    }
    let text = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| {
            let active = app.read(cx).canvas.active.as_ref().unwrap();
            assert!(active.inline_text);
            assert!(!active.has_draft(cx));
            active.selected_text().unwrap().to_owned()
        })
    };
    assert_eq!(text(cx), "**Plan**");
    assert!(cx.debug_bounds("note-title").is_none());
    let displayed = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            let tree: serde_json::Value =
                serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
            let focused = tree["active_descendant_focus"].as_str().unwrap();
            tree["nodes"][focused]["aria"]["value"]
                .as_str()
                .unwrap()
                .to_owned()
        })
    };
    assert_eq!(displayed(cx), "Plan");
    let width = cx.debug_bounds("note-editor").unwrap().size.width;
    app.update(cx, |view, cx| {
        view.canvas.active.as_mut().unwrap().viewport.zoom *= 0.75;
        cx.notify();
    });
    assert_eq!(displayed(cx), "Plan");
    assert!(cx.debug_bounds("note-editor").unwrap().size.width < width);
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(displayed(cx), "**Plan**");
    let literal = text(cx);
    cx.simulate_keystrokes("cmd-shift-z cmd-a");
    assert!(cx.debug_bounds("note-toolbar").is_some());
    cx.simulate_keystrokes("cmd-b");
    assert_eq!(text(cx), "Plan");
    cx.simulate_keystrokes("cmd-k");
    assert!(cx.debug_bounds("note-link-form").is_some());
    cx.simulate_input("https://example.com");
    cx.simulate_keystrokes("enter");
    assert_eq!(text(cx), "[Plan](https://example.com)");
    cx.simulate_keystrokes("escape cmd-z cmd-z cmd-z");
    let card = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| {
            let active = app.read(cx).canvas.active.as_ref().unwrap();
            assert!(!active.inline_text);
            active.document.data.nodes[0]
                .text("text")
                .unwrap()
                .to_owned()
        })
    };
    assert_eq!(card(cx), literal);
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(card(cx), "First");
    cx.simulate_keystrokes("cmd-shift-z cmd-shift-z");
    assert_eq!(card(cx), "**Plan**");
}

#[gpui::test]
fn canvas_markdown_inspector_keeps_the_first_heading_and_applies_one_board_edit(
    cx: &mut TestAppContext,
) {
    let (app, cx, _fixture) = canvas_window(cx);
    let source = "# First\r\n\r\n- [ ] **Walk**\r\n";
    app.update(cx, |view, cx| {
        view.canvas.active.as_mut().unwrap().document.data.nodes[0].set_text("text", source);
        cx.notify();
    });
    cx.simulate_click(position(&app, cx, 100, 50), Modifiers::default());
    let properties = cx.debug_bounds("canvas-properties").unwrap().center();
    cx.simulate_click(properties, Modifiers::default());
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(active.value.as_ref().unwrap().text(cx), source);
        assert!(!active.dirty(cx));
    });
    cx.simulate_keystrokes("cmd-right");
    cx.simulate_input(" steps");
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(active.selected_text(), Some(source));
        assert_eq!(
            active.value.as_ref().unwrap().text(cx),
            source.replace("First", "First steps")
        );
        assert!(active.has_draft(cx));
    });
    app.update(cx, |view, cx| assert!(view.apply_canvas_value(cx)));
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(
            active.selected_text().unwrap(),
            source.replace("First", "First steps")
        );
        assert_eq!(active.undo.len(), 1);
    });
}
