use super::*;
use gpui::{Pixels, Point, TouchEvent, TouchId, TouchPhase, VisualTestContext};
use gpui_kit::test::TestWindowExt;
use serde_json::{Value, json};

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let center = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    cx.simulate_click(center, Modifiers::default());
}

fn drag(cx: &mut VisualTestContext, start: Point<Pixels>, end: Point<Pixels>) {
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        start + (end - start) * 0.5,
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
}

fn data(app: &Entity<CastleApp>, cx: &VisualTestContext) -> JsonCanvas {
    cx.read(|cx| {
        app.read(cx)
            .canvas
            .active
            .as_ref()
            .unwrap()
            .document
            .data
            .clone()
    })
}

#[gpui::test]
fn right_edge_tools_draw_over_cards_and_edges_and_export_in_board_coordinates(
    cx: &mut TestAppContext,
) {
    let (app, cx, fixture) = canvas_window(cx);
    let original = data(&app, cx);
    let start = position(&app, cx, 50, 60);
    let end = position(&app, cx, 420, 60);
    cx.simulate_click(start, Modifiers::default());
    let pen = cx.debug_bounds("canvas-pen").unwrap();
    let bounds = cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().scroll.bounds());
    assert!(bounds.right() - pen.right() < px(25.));
    assert!(bounds.contains(&pen.center()));
    click(cx, "canvas-pen");
    click(cx, "canvas-ink");
    click(cx, "Blue");
    click(cx, "Thick");
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        position(&app, cx, 250, 60),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert_eq!(data(&app, cx), original);
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    let drawn = data(&app, cx);
    assert_eq!(drawn.nodes, original.nodes);
    assert_eq!(drawn.edges, original.edges);
    let marks = drawn.extensions["castleDrawings"].as_array().unwrap();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0]["kind"], "pen");
    assert_eq!(marks[0]["color"], "#65b3ff");
    cx.read(|cx| {
        let board = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(board.undo.len(), 1);
        assert!(board.selected.is_empty() && board.selected_edge.is_none());
        assert_eq!(board.scroll.bounds(), bounds);
        assert!((marks[0]["width"].as_f64().unwrap() * board.viewport.zoom - 8.).abs() < 0.01);
        let area = board.drawing.bounds().unwrap();
        assert!(area.x < 50 && area.x + area.width > 420 && area.height < 30);
    });
    let path = fixture.path().join("export.canvas");
    CanvasDocument::export_local(&path, None, drawn.clone()).unwrap();
    let reopened = CanvasDocument::open_local(&path).unwrap();
    assert_eq!(reopened.data, drawn);
    app.update(cx, |view, cx| {
        view.canvas.active = Some(OpenCanvas::new(reopened, Some(path), cx.focus_handle()));
        let board = view.canvas.active.as_mut().unwrap();
        board.initial_fit = false;
        board.viewport = CanvasViewport {
            x: -40.,
            y: -70.,
            zoom: 0.75,
        };
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.simulate_next_frame(cx);
        window.render_frame(cx);
    });
    click(cx, "canvas-eraser");
    cx.read(|cx| {
        assert!(matches!(
            app.read(cx).canvas.active.as_ref().unwrap().drawing.tool,
            Some(super::super::drawing::Tool::Erase)
        ))
    });
    cx.simulate_click(position(&app, cx, 180, 60), Modifiers::default());
    assert_eq!(data(&app, cx), original);
    cx.simulate_keystrokes("cmd-z v");
    assert_eq!(data(&app, cx), drawn);
    cx.simulate_click(position(&app, cx, 100, 60), Modifiers::default());
    cx.read(|cx| {
        assert!(
            app.read(cx)
                .canvas
                .active
                .as_ref()
                .unwrap()
                .selected
                .contains("a")
        )
    });
}

#[gpui::test]
fn short_boards_keep_the_tools_and_palette_above_zoom_controls(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    cx.simulate_resize(gpui::size(px(740.), px(330.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.simulate_next_frame(cx);
        window.render_frame(cx);
    });
    click(cx, "canvas-ink");
    let board = cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().scroll.bounds());
    for id in ["canvas-pen", "canvas-eraser", "canvas-ink", "Red", "Thick"] {
        let control = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        assert!(
            control.top() >= board.top() && control.left() >= board.left(),
            "{id} {control:?} in {board:?}"
        );
        assert!(
            control.bottom() < board.bottom() - px(50.),
            "{id} {control:?} in {board:?}"
        );
    }
    click(cx, "Red");
    click(cx, "Thick");
    cx.simulate_click(board.center(), Modifiers::default());
    assert_eq!(
        data(&app, cx).extensions["castleDrawings"][0]["color"],
        "#ff746b"
    );
}

#[gpui::test]
fn an_oversized_stroke_leaves_the_board_and_history_intact(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    let start = position(&app, cx, 50, 60);
    app.update(cx, |view, _| {
        let data = &mut view.canvas.active.as_mut().unwrap().document.data;
        data.extensions.insert("metadata".into(), json!(""));
        let remaining = 8 * 1024 * 1024 - data.serialize().unwrap().len();
        data.extensions
            .insert("metadata".into(), Value::String("x".repeat(remaining)));
    });
    click(cx, "canvas-pen");
    cx.simulate_click(start, Modifiers::default());
    cx.read(|cx| {
        let canvas = &app.read(cx).canvas;
        assert!(
            canvas
                .error
                .as_ref()
                .is_some_and(|error| error.contains("8 MB"))
        );
        let board = canvas.active.as_ref().unwrap();
        assert!(board.drawing.is_empty() && board.undo.is_empty());
        assert!(
            !board
                .document
                .data
                .extensions
                .contains_key("castleDrawings")
        );
        assert!(!board.dirty(cx));
    });
}

#[gpui::test]
fn a_single_eraser_sweep_has_one_undo_and_leaves_future_marks_intact(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    app.update(cx, |view, _| {
        let board = view.canvas.active.as_mut().unwrap();
        board.document.data.extensions.insert("castleDrawings".into(), json!([
            {"kind":"stencil","version":2,"id":"drawing-1","data":{"shape":"hill"}},
            {"kind":"pen","version":1,"id":"invalid","color":"#fefefe","width":4,"points":"NaN,0"}
        ]));
        board.drawing.restore(&board.document.data);
    });
    let before = data(&app, cx);
    click(cx, "canvas-highlighter");
    drag(cx, position(&app, cx, 30, 30), position(&app, cx, 180, 30));
    cx.simulate_keystrokes("a");
    drag(cx, position(&app, cx, 30, 95), position(&app, cx, 180, 95));
    let drawn = data(&app, cx);
    let marks = &drawn.extensions["castleDrawings"];
    assert_eq!(marks[2]["kind"], "highlighter");
    assert_ne!(marks[2]["id"], "drawing-1");
    assert_eq!(marks[3]["kind"], "arrow");
    assert_eq!(
        marks[3]["points"]
            .as_str()
            .unwrap()
            .split_whitespace()
            .count(),
        2
    );
    cx.simulate_keystrokes("e");
    cx.simulate_click(position(&app, cx, 250, 150), Modifiers::default());
    drag(cx, position(&app, cx, 60, 0), position(&app, cx, 60, 125));
    assert_eq!(data(&app, cx), before);
    cx.read(|cx| assert_eq!(app.read(cx).canvas.active.as_ref().unwrap().undo.len(), 3));
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(data(&app, cx), drawn);
    cx.simulate_keystrokes("cmd-shift-z");
    assert_eq!(data(&app, cx), before);
}

#[gpui::test]
fn touch_taps_draw_dots_and_cancelled_drags_leave_no_edit(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    let start = position(&app, cx, 100, 50);
    let end = position(&app, cx, 400, 50);
    let original = data(&app, cx);
    click(cx, "canvas-pen");
    let touch = |phase, position, cx: &mut VisualTestContext| {
        cx.simulate_event(TouchEvent {
            id: TouchId(1),
            position,
            phase,
            ..Default::default()
        });
    };
    for phase in [TouchPhase::Cancelled, TouchPhase::Ended] {
        touch(TouchPhase::Started, start, cx);
        touch(TouchPhase::Moved, end, cx);
        touch(phase, end, cx);
        if phase == TouchPhase::Cancelled {
            assert_eq!(data(&app, cx), original);
        }
    }
    touch(TouchPhase::Started, start, cx);
    touch(TouchPhase::Ended, start, cx);
    let drawn = data(&app, cx);
    let marks = drawn
        .extensions
        .get("castleDrawings")
        .and_then(Value::as_array)
        .unwrap();
    assert_eq!(marks.len(), 2);
    assert_eq!(
        marks[1]["points"]
            .as_str()
            .unwrap()
            .split_whitespace()
            .count(),
        1
    );
    assert_eq!(drawn.nodes, original.nodes);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    assert_eq!(data(&app, cx), drawn);
    cx.read(|cx| {
        assert!(
            app.read(cx)
                .canvas
                .active
                .as_ref()
                .unwrap()
                .drawing
                .tool
                .is_none()
        )
    });
}

#[gpui::test]
fn fit_all_includes_ink_on_a_board_without_cards(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    cx.simulate_click(position(&app, cx, 100, 50), Modifiers::default());
    cx.simulate_keystrokes("cmd-a backspace p");
    app.update(cx, |view, cx| {
        view.canvas.active.as_mut().unwrap().viewport.x = 9_000.;
        cx.notify();
    });
    cx.run_until_parked();
    drag(
        cx,
        position(&app, cx, 9100, 40),
        position(&app, cx, 9250, 60),
    );
    cx.simulate_keystrokes("v");
    app.update(cx, |view, cx| {
        view.fit_canvas(false, cx);
        let board = view.canvas.active.as_ref().unwrap();
        assert!(board.document.data.nodes.is_empty());
        let (x, y) = board.canvas_world_point(None);
        assert!((x - 9175.).abs() < 2. && (y - 50.).abs() < 2., "{x} {y}");
    });
}

#[gpui::test]
fn ink_paints_above_the_card_and_the_toolbar_is_fixed_while_panning(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    click(cx, "canvas-pen");
    let pen = cx.debug_bounds("canvas-pen").unwrap();
    let start = position(&app, cx, 100, 50);
    cx.simulate_click(start, Modifiers::default());
    let after_dot = data(&app, cx);
    let dot_above_card = |cx: &mut VisualTestContext| {
        let center = position(&app, cx, 100, 50);
        cx.update(|window, cx| {
            window.render_frame(cx);
            let center = center.scale(window.scale_factor());
            let painted = window.painted_quads();
            // GPUI splits a rounded card into strips sharing the same outer
            // bounds. Only the strip whose mask contains the sample is visible.
            let top = painted
                .iter()
                .filter(|q| {
                    q.bounds.contains(&center)
                        && q.content_mask.bounds.contains(&center)
                        && !q.background.is_transparent()
                })
                .max_by_key(|q| q.order)
                .unwrap();
            assert_eq!(top.background, rgb(0xff746b).into());
        });
    };
    dot_above_card(cx);
    let end = start + point(px(53.), px(26.));
    cx.simulate_mouse_down(start, MouseButton::Middle, Modifiers::default());
    cx.simulate_mouse_move(end, MouseButton::Middle, Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Middle, Modifiers::default());
    assert_eq!(position(&app, cx, 100, 50), end);
    dot_above_card(cx);
    assert_eq!(cx.debug_bounds("canvas-pen"), Some(pen));
    assert_eq!(data(&app, cx), after_dot);
}

#[gpui::test]
fn drawing_on_a_live_task_control_leaves_the_task_alone(cx: &mut TestAppContext) {
    let (app, cx, _fixture, _events) = task_canvas_window(cx);
    let before = data(&app, cx);
    let status = cx.debug_bounds("canvas-task-status-a").unwrap().center();
    click(cx, "canvas-pen");
    cx.simulate_click(status, Modifiers::default());
    cx.read(|cx| {
        let board = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(board.task_menu.is_none() && board.selected.is_empty());
        assert_eq!(board.document.data.nodes, before.nodes);
        assert!(board.drawing.bounds().is_some());
    });
}

#[gpui::test]
fn a_drawing_autosaves_in_a_managed_canvas(cx: &mut TestAppContext) {
    let (app, cx, (_dir, session), _events) = task_canvas_window(cx);
    let client = session.client();
    let file = client.create_canvas("Sketch".into()).unwrap();
    let path = file.file.relative_path.clone();
    app.update(cx, |view, cx| {
        view.canvas.active = Some(OpenCanvas::new(file, None, cx.focus_handle()));
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    app.update(cx, |view, cx| view.restore_canvas_view(cx));
    cx.run_until_parked();
    click(cx, "canvas-pen");
    drag(cx, position(&app, cx, -50, 0), position(&app, cx, 60, 50));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let saved = client.open_canvas(path).unwrap().data;
    assert!(saved.extensions.contains_key("castleDrawings"));
    assert_eq!(saved, data(&app, cx));
    cx.read(|cx| assert!(!app.read(cx).canvas.active.as_ref().unwrap().dirty(cx)));
}
