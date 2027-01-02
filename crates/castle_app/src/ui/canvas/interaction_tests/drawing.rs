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
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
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
fn floating_tools_draw_over_cards_and_edges_and_save_in_board_coordinates(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    let original = data(&app, cx);
    let start = position(&app, cx, 50, 60);
    let end = position(&app, cx, 420, 60);
    cx.simulate_click(start, Modifiers::default());
    let pen = cx.debug_bounds("canvas-pen").unwrap();
    let bounds = cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().scroll.bounds());
    assert!(bounds.contains(&pen.center()), "{pen:?} inside {bounds:?}");
    click(cx, "canvas-pen");
    click(cx, "canvas-ink");
    click(cx, "Blue");
    click(cx, "canvas-size");
    assert!(cx.debug_bounds("Blue").is_none());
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
    let reopened = save_and_read_board(&app, cx);
    assert_eq!(reopened.data, drawn);
    app.update(cx, |view, cx| {
        view.canvas.active = Some(OpenCanvas::new(reopened, cx.focus_handle()));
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
fn short_boards_keep_the_tools_and_palette_in_view(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    check_floating_tools(&app, cx, gpui::size(px(740.), px(330.)), px(0.));
    check_floating_tools(&app, cx, gpui::size(px(600.), px(400.)), px(50.));
    let board = cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().scroll.bounds());
    cx.simulate_click(board.center(), Modifiers::default());
    assert_eq!(
        data(&app, cx).extensions["castleDrawings"][0]["color"],
        "#ff746b"
    );
}

fn check_floating_tools(
    app: &Entity<CastleApp>,
    cx: &mut VisualTestContext,
    window: gpui::Size<gpui::Pixels>,
    foot: gpui::Pixels,
) {
    cx.simulate_resize(window);
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.simulate_next_frame(cx);
        window.render_frame(cx);
    });
    if cx.debug_bounds("Red").is_none() {
        click(cx, "canvas-ink");
    }
    let board = cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().scroll.bounds());
    let check = |cx: &mut VisualTestContext, id: &'static str| {
        let control = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        assert!(
            control.top() >= board.top() && control.left() >= board.left(),
            "{id} {control:?} in {board:?}"
        );
        assert!(
            control.bottom() < board.bottom() - foot,
            "{id} {control:?} in {board:?}"
        );
    };
    for id in [
        "canvas-pen",
        "canvas-eraser",
        "canvas-ink",
        "canvas-size",
        "Red",
        "ink-wheel",
    ] {
        check(cx, id);
    }
    click(cx, "Red");
    click(cx, "ink-wheel");
    for id in ["ink-wheel-disk", "ink-brightness", "ink-save-color"] {
        check(cx, id);
    }
    click(cx, "canvas-size");
    for id in ["Extra thin", "Thin", "Medium", "Thick", "Extra thick"] {
        check(cx, id);
    }
    click(cx, "Thick");
}

#[gpui::test]
fn older_saved_swatches_remain_reachable_from_the_color_wheel(cx: &mut TestAppContext) {
    let (app, cx, _project) = canvas_window(cx);
    app.update(cx, |app, cx| {
        let mut prefs = app.library_state.preferences().clone();
        prefs.saved_drawing_colors = (0x123450..=0x123456).collect();
        app.library_state
            .apply(RuntimeEvent::ViewPreferencesChanged {
                epoch: app.session.as_ref().unwrap().epoch(),
                preferences: Ok(prefs),
            });
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "canvas-ink");
    click(cx, "ink-wheel");
    assert!(cx.debug_bounds("ink-saved-123450").is_some());
    click(cx, "ink-previous");
    click(cx, "ink-saved-123456");
    click(cx, "ink-next");
    assert!(cx.debug_bounds("ink-saved-123450").is_some());
    let blank = position(&app, cx, 240, 160);
    cx.simulate_click(blank, Modifiers::default());
    let drawn = data(&app, cx);
    assert_eq!(drawn.extensions["castleDrawings"][0]["color"], "#123456");
}

#[gpui::test]
fn touch_adjusts_the_wheel_and_size_without_drawing_on_the_board(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    let before = data(&app, cx);
    click(cx, "canvas-eraser");
    click(cx, "canvas-pen");
    click(cx, "canvas-size");
    click(cx, "Extra thin");
    click(cx, "canvas-ink");
    // The wheel preserves brightness. Start with a full-brightness swatch.
    click(cx, "Blue");
    click(cx, "ink-wheel");
    let wheel = cx.debug_bounds("ink-wheel-disk").unwrap();
    let start = wheel.center();
    let end = start + point(wheel.size.width, px(0.));
    for (phase, position) in [
        (TouchPhase::Started, start),
        (TouchPhase::Moved, end),
        (TouchPhase::Ended, end),
    ] {
        cx.simulate_event(TouchEvent {
            id: TouchId(1),
            position,
            phase,
            ..Default::default()
        });
        cx.run_until_parked();
    }
    assert_eq!(data(&app, cx), before);
    let blank = position(&app, cx, 240, 160);
    cx.simulate_click(blank, Modifiers::default());
    assert!(cx.debug_bounds("ink-wheel-disk").is_none());
    let drawn = data(&app, cx);
    let mark = &drawn.extensions["castleDrawings"][0];
    assert_eq!(mark["kind"], "pen");
    assert_eq!(mark["color"], "#ff0000");
    let zoom = app.read_with(cx, |app, _| {
        app.canvas.active.as_ref().unwrap().viewport.zoom
    });
    assert!((mark["width"].as_f64().unwrap() * zoom - 1.).abs() < 0.01);
}

#[gpui::test]
fn stroke_history_preserves_prior_board_and_card_ink(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    app.update(cx, |app, _| {
        let board = app.canvas.active.as_mut().unwrap();
        board
            .document
            .data
            .extensions
            .insert("castleDrawings".into(), json!([]));
        board.document.data.nodes[0].properties.insert(
            "castleDrawings".into(),
            json!([{"version":99,"future":"kept"}]),
        );
    });
    let before = data(&app, cx);
    click(cx, "canvas-pen");
    let start = position(&app, cx, 50, 60);
    let card = position(&app, cx, 90, 60);
    let elsewhere = position(&app, cx, 420, 60);
    drag(cx, start, card);
    let first = data(&app, cx);
    assert_eq!(
        first.nodes[0].properties["castleDrawings"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    drag(cx, start, elsewhere);
    let both = data(&app, cx);
    assert_eq!(
        both.extensions["castleDrawings"].as_array().unwrap().len(),
        1
    );
    app.update(cx, |app, _| {
        let board = app.canvas.active.as_mut().unwrap();
        assert!(
            board
                .undo
                .iter()
                .all(|edit| matches!(edit, HistoryStep::Stroke(_)))
        );
        for (redo, expected) in [
            (false, &first),
            (false, &before),
            (true, &first),
            (true, &both),
        ] {
            assert!(board.step_history(redo));
            assert_eq!(&board.document.data, expected);
        }
    });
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
fn partial_eraser_cuts_board_and_card_ink_in_one_undoable_swipe(cx: &mut TestAppContext) {
    use crate::ui::ink::Mark;
    let (app, cx, _dir) = canvas_window(cx);
    click(cx, "canvas-pen");
    drag(cx, position(&app, cx, 30, 60), position(&app, cx, 420, 60));
    drag(cx, position(&app, cx, 30, 30), position(&app, cx, 180, 30));
    let original = data(&app, cx);
    click(cx, "canvas-eraser");
    assert!(cx.debug_bounds("ink-erase-object").is_some());
    click(cx, "ink-erase-partial");
    click(cx, "Thick");
    let a = position(&app, cx, 100, 5);
    let b = position(&app, cx, 100, 95);
    let touch = |phase, position, cx: &mut VisualTestContext| {
        cx.simulate_event(TouchEvent {
            id: TouchId(1),
            position,
            phase,
            ..Default::default()
        });
    };
    touch(TouchPhase::Started, a, cx);
    touch(TouchPhase::Moved, b, cx);
    touch(TouchPhase::Cancelled, b, cx);
    assert_eq!(data(&app, cx), original);
    drag(cx, a, b);
    let cut = data(&app, cx);
    assert!(cx.debug_bounds("ink-erase-partial").is_none());
    let board = &cut.extensions["castleDrawings"][0];
    let card = &cut.nodes[0].properties["castleDrawings"][0];
    assert_eq!(board["id"], original.extensions["castleDrawings"][0]["id"]);
    assert_eq!(
        card["anchor"],
        original.nodes[0].properties["castleDrawings"][0]["anchor"]
    );
    assert_eq!(card["contours"].as_array().unwrap().len(), 2);
    let mark = Mark::read(board).unwrap();
    let zoom = app.read_with(cx, |app, _| {
        app.canvas.active.as_ref().unwrap().viewport.zoom
    });
    let hits = |offset: f64| {
        let at = (100. + offset / zoom, 60.);
        mark.hit(at, at, 0.)
    };
    assert!(!hits(0.) && !hits(14.) && hits(18.) && hits(-18.));
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(data(&app, cx), original);
    cx.simulate_keystrokes("cmd-shift-z");
    assert_eq!(data(&app, cx), cut);
    assert_eq!(save_and_read_board(&app, cx).data, cut);
    click(cx, "canvas-eraser");
    click(cx, "ink-erase-object");
    cx.simulate_click(position(&app, cx, 320, 60), Modifiers::default());
    assert!(!data(&app, cx).extensions.contains_key("castleDrawings"));
    assert_eq!(data(&app, cx).nodes, cut.nodes);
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
        board.document.data.nodes[0].properties.insert(
            "castleDrawings".into(),
            json!([
                {"kind":"pen", "version":1, "id":"future", "color":"#fefefe", "width":4,
                 "points":"60,60", "anchor":{"type":"cell","row":1}}
            ]),
        );
        board.drawing.restore(&board.document.data);
    });
    let before = data(&app, cx);
    click(cx, "canvas-highlighter");
    // A board stroke and two card strokes share one eraser sweep.
    drag(cx, position(&app, cx, 240, 61), position(&app, cx, 30, 61));
    drag(cx, position(&app, cx, 30, 30), position(&app, cx, 180, 30));
    cx.simulate_keystrokes("a");
    drag(cx, position(&app, cx, 30, 95), position(&app, cx, 180, 95));
    let drawn = data(&app, cx);
    assert_eq!(drawn.extensions["castleDrawings"][2]["kind"], "highlighter");
    let marks = &drawn.nodes[0].properties["castleDrawings"];
    assert_eq!(marks[1]["kind"], "highlighter");
    assert_eq!(marks[2]["kind"], "arrow");
    assert_eq!(
        marks[2]["points"]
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
    cx.read(|cx| assert_eq!(app.read(cx).canvas.active.as_ref().unwrap().undo.len(), 4));
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(data(&app, cx), drawn);
    cx.simulate_keystrokes("cmd-shift-z");
    assert_eq!(data(&app, cx), before);
}

#[gpui::test]
fn touch_selects_a_drawing_tool_once_despite_motion_inside_the_button(cx: &mut TestAppContext) {
    use crate::ui::ink::{Kind, Tool};

    let (app, cx, _dir) = canvas_window(cx);
    app.update(cx, |app, cx| {
        app.form_factor = crate::ui::form_factor::FormFactor::Tablet;
        cx.notify();
    });
    cx.run_until_parked();
    let original = data(&app, cx);
    let selected = |cx: &VisualTestContext| {
        cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().drawing.tool)
    };
    let tap = |cx: &mut VisualTestContext, id, dx, phase| {
        let start = cx.debug_bounds(id).unwrap().center();
        let end = start + point(px(dx), px(0.));
        for (phase, position) in [
            (TouchPhase::Started, start),
            (TouchPhase::Moved, end),
            (phase, end),
        ] {
            cx.simulate_event(TouchEvent {
                id: TouchId(1),
                position,
                phase,
                ..Default::default()
            });
        }
    };
    tap(cx, "canvas-pen", 0., TouchPhase::Ended);
    assert!(selected(cx) == Some(Tool::Draw(Kind::Pen)));
    tap(cx, "canvas-eraser", 10., TouchPhase::Ended);
    assert!(selected(cx) == Some(Tool::Erase));
    tap(cx, "canvas-pen", 0., TouchPhase::Cancelled);
    tap(cx, "canvas-pen", -60., TouchPhase::Ended);
    assert!(selected(cx) == Some(Tool::Erase));
    tap(cx, "canvas-eraser", 0., TouchPhase::Ended);
    assert!(selected(cx).is_none());
    assert_eq!(data(&app, cx), original);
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
    assert_eq!(marks.len(), 1);
    let dot = &drawn.nodes[0].properties["castleDrawings"][0];
    assert_eq!(
        dot["points"].as_str().unwrap().split_whitespace().count(),
        1
    );
    assert_eq!(drawn.nodes[1], original.nodes[1]);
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
            assert_eq!(top.background, rgb(crate::theme::TEXT).into());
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
        let mut nodes = board.document.data.nodes.clone();
        let card = nodes.iter_mut().find(|node| node.id == "a").unwrap();
        assert_eq!(
            card.properties.remove("castleDrawings").unwrap()[0]["kind"],
            "pen"
        );
        assert_eq!(nodes, before.nodes);
        assert!(board.drawing.bounds().is_none());
    });
}

#[gpui::test]
fn a_drawing_autosaves_in_a_managed_canvas(cx: &mut TestAppContext) {
    let (app, cx, (_dir, session), _events) = task_canvas_window(cx);
    let client = session.client();
    let file = client.create_canvas("Sketch".into()).unwrap();
    let path = file.file.relative_path.clone();
    app.update(cx, |view, cx| {
        view.canvas.active = Some(OpenCanvas::new(file, cx.focus_handle()));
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

#[gpui::test]
fn same_card_ink_copies_moves_deletes_and_undoes_with_its_owner(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    let initial = data(&app, cx);
    click(cx, "canvas-pen");
    drag(cx, position(&app, cx, 20, 78), position(&app, cx, 165, 78));
    let owned = data(&app, cx);
    assert!(owned.extensions.is_empty());
    let saved = &owned.nodes[0].properties["castleDrawings"];
    assert_eq!(saved[0]["anchor"]["type"], "card");
    assert_eq!(saved[0]["points"], "20,78 92.5,78 165,78");
    cx.simulate_keystrokes("v");
    drag(cx, position(&app, cx, 80, 40), position(&app, cx, 180, 120));
    let moved = data(&app, cx);
    assert_eq!(moved.nodes[0].x, 100);
    assert_eq!(moved.nodes[0].properties["castleDrawings"], *saved);
    cx.simulate_keystrokes("cmd-d");
    let copied = data(&app, cx);
    assert_eq!(copied.nodes.len(), 3);
    assert_eq!(copied.nodes[2].properties["castleDrawings"], *saved);
    cx.simulate_keystrokes("backspace");
    assert_eq!(data(&app, cx), moved);
    cx.simulate_keystrokes("e");
    cx.simulate_click(position(&app, cx, 50, 78), Modifiers::default());
    assert_eq!(data(&app, cx), moved);
    cx.simulate_click(position(&app, cx, 150, 158), Modifiers::default());
    assert_eq!(
        data(&app, cx).nodes[0].properties,
        initial.nodes[0].properties
    );
    cx.simulate_keystrokes("cmd-z cmd-z");
    assert_eq!(data(&app, cx), copied);
    cx.simulate_click(position(&app, cx, 220, 188), Modifiers::default());
    let erased = data(&app, cx);
    assert_eq!(erased.nodes[0], copied.nodes[0]);
    assert!(!erased.nodes[2].properties.contains_key("castleDrawings"));
}

#[gpui::test]
fn only_the_two_endpoints_decide_ownership_and_the_front_card_wins(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    app.update(cx, |view, cx| {
        let board = view.canvas.active.as_mut().unwrap();
        board.document.data.nodes[1].x = 100;
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "canvas-pen");
    let on_top = position(&app, cx, 150, 70);
    let on_a = position(&app, cx, 45, 70);
    let blank = position(&app, cx, 70, 160);
    drag(cx, blank, on_top);
    drag(cx, on_a, on_top);
    drag(cx, on_a, blank);
    cx.simulate_mouse_down(on_top, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(blank, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(
        position(&app, cx, 190, 80),
        MouseButton::Left,
        Modifiers::default(),
    );
    let drawn = data(&app, cx);
    assert_eq!(
        drawn.extensions["castleDrawings"].as_array().unwrap().len(),
        3
    );
    assert!(!drawn.nodes[0].properties.contains_key("castleDrawings"));
    assert_eq!(
        drawn.nodes[1].properties["castleDrawings"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let reloaded = JsonCanvas::parse(&drawn.serialize().unwrap()).unwrap();
    assert_eq!(reloaded, drawn);
}

#[gpui::test]
fn geographic_ink_tracks_live_pan_zoom_reopen_and_erase(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    app.update(cx, |view, cx| {
        let board = view.canvas.active.as_mut().unwrap();
        board.initial_fit = false;
        board.viewport = CanvasViewport {
            x: -55.,
            y: -45.,
            zoom: 1.,
        };
        let data = &mut board.document.data;
        data.edges.clear();
        data.nodes.truncate(1);
        let map = &mut data.nodes[0];
        map.width = 480;
        map.height = 320;
        let pin = json!({"id": "p1", "latitude": 52.23, "longitude": 21.01});
        map.properties.insert(
            "castleElement".into(),
            json!({
                "kind": "castle.map", "version": 1, "data": {"zoom": 12, "pins": [pin]}
            }),
        );
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "canvas-pen");
    cx.simulate_click(position(&app, cx, 260, 170), Modifiers::default());
    cx.simulate_keystrokes("v");
    let drawn = data(&app, cx);
    let mark = &drawn.nodes[0].properties["castleDrawings"][0];
    assert_eq!(mark["anchor"]["type"], "map");
    let ink_at = |cx: &mut VisualTestContext, x, y| {
        let center = position(&app, cx, x, y);
        cx.update(|window, cx| {
            window.render_frame(cx);
            let center = center.scale(window.scale_factor());
            window.painted_quads().iter().any(|q| {
                q.bounds.contains(&center)
                    && q.content_mask.bounds.contains(&center)
                    && q.background == rgb(crate::theme::TEXT).into()
            })
        })
    };
    assert!(ink_at(cx, 260, 170));
    let pan_start = position(&app, cx, 100, 130);
    let pan_end = position(&app, cx, 150, 150);
    cx.simulate_click(pan_start, Modifiers::default());
    cx.simulate_mouse_down(pan_start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(pan_end, MouseButton::Left, Modifiers::default());
    assert!(ink_at(cx, 310, 190));
    cx.simulate_mouse_up(pan_end, MouseButton::Left, Modifiers::default());
    assert!(ink_at(cx, 310, 190));
    assert!(!ink_at(cx, 260, 170));
    click(cx, "map-zoom-1");
    assert!(ink_at(cx, 380, 220));
    let zoomed = data(&app, cx);
    assert_eq!(zoomed.nodes[0].x, 0);
    assert_eq!(zoomed.nodes[0].properties["castleDrawings"][0], *mark);
    assert_eq!(
        zoomed.nodes[0].properties["castleElement"]["data"]["zoom"],
        13
    );
    app.update(cx, |view, cx| {
        let board = view.canvas.active.as_mut().unwrap();
        board.document.data = JsonCanvas::parse(&zoomed.serialize().unwrap()).unwrap();
        board.drawing.restore(&board.document.data);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(ink_at(cx, 380, 220));
    click(cx, "canvas-eraser");
    cx.simulate_click(position(&app, cx, 260, 170), Modifiers::default());
    assert!(ink_at(cx, 380, 220));
    cx.simulate_click(position(&app, cx, 380, 220), Modifiers::default());
    assert!(
        !data(&app, cx).nodes[0]
            .properties
            .contains_key("castleDrawings")
    );
    cx.simulate_keystrokes("cmd-z");
    assert!(ink_at(cx, 380, 220));
}

#[gpui::test]
fn underlines_scroll_with_virtual_note_blocks(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    app.update(cx, |view, cx| {
        let board = view.canvas.active.as_mut().unwrap();
        board.initial_fit = false;
        board.viewport = CanvasViewport {
            x: -70.,
            y: -50.,
            zoom: 1.,
        };
        let data = &mut board.document.data;
        data.nodes.truncate(1);
        data.edges.clear();
        data.nodes[0].height = 210;
        data.nodes[0].set_text("text", "Paragraph.\n\n".repeat(36));
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "canvas-pen");
    let line = cx.debug_bounds("canvas-markdown-block-3").unwrap();
    let start = point(line.left() + px(6.), line.bottom() - px(1.));
    drag(cx, start, start + point(px(65.), px(0.)));
    let drawn = data(&app, cx);
    let mark = &drawn.nodes[0].properties["castleDrawings"][0];
    assert_eq!(mark["anchor"], json!({"type":"block","index":3}));
    cx.simulate_keystrokes("v");
    let pointer = position(&app, cx, 100, 95);
    // The virtual list measures newly exposed rows incrementally.
    for _ in 0..4 {
        cx.simulate_event(gpui::ScrollEvent {
            position: pointer,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-16.))),
            modifiers: Modifiers {
                alt: true,
                ..Default::default()
            },
            ..Default::default()
        });
        cx.run_until_parked();
    }
    let moved = cx.debug_bounds("canvas-markdown-block-3").unwrap();
    assert!(
        moved.bottom() < line.bottom() - px(12.),
        "{line:?} {moved:?}"
    );
    click(cx, "canvas-eraser");
    cx.simulate_click(start, Modifiers::default());
    assert_eq!(data(&app, cx), drawn);
    cx.simulate_click(
        point(start.x, moved.bottom() - px(1.)),
        Modifiers::default(),
    );
    assert!(
        !data(&app, cx).nodes[0]
            .properties
            .contains_key("castleDrawings")
    );
}

#[gpui::test]
fn a_file_note_underline_uses_the_rendered_paragraph_after_moving_and_zooming(
    cx: &mut TestAppContext,
) {
    let (app, cx, _dir) = canvas_fixture(cx, true);
    let path = "notes/research/third_places.md";
    app.update(cx, |view, cx| {
        let board = view.canvas.active.as_mut().unwrap();
        board.initial_fit = false;
        board.viewport = CanvasViewport {
            x: -25.,
            y: -50.,
            zoom: 1.,
        };
        let data = &mut board.document.data;
        data.nodes.truncate(1);
        data.edges.clear();
        let card = &mut data.nodes[0];
        card.kind = CanvasNodeKind::File;
        card.width = 580;
        card.height = 500;
        card.set_text("file", path);
        cx.notify();
    });
    cx.run_until_parked();
    let before = data(&app, cx);
    click(cx, "canvas-pen");
    let row = cx.debug_bounds("canvas-markdown-block-0").unwrap();
    let start = point(row.left() + px(15.), row.bottom() - px(1.));
    drag(cx, start, start + point(px(100.), px(0.)));
    let drawn = data(&app, cx);
    assert_eq!(drawn.nodes[0].text("file"), Some(path));
    assert_eq!(
        drawn.nodes[0].properties["castleDrawings"][0]["anchor"]["type"],
        "block"
    );
    app.update(cx, |view, cx| {
        let board = view.canvas.active.as_mut().unwrap();
        board.viewport.zoom = 0.75;
        board.document.data.nodes[0].x += 125;
        board.document.data.nodes[0].y += 90;
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "canvas-eraser");
    let row = cx.debug_bounds("canvas-markdown-block-0").unwrap();
    cx.simulate_click(
        point(row.left() + px(30.), row.bottom() - px(1.)),
        Modifiers::default(),
    );
    assert_eq!(
        data(&app, cx).nodes[0].properties,
        before.nodes[0].properties
    );
}

#[gpui::test]
fn web_ink_survives_reopening_and_is_inactive_on_a_different_page(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    let address = "https://example.test/one";
    app.update(cx, |view, cx| {
        let board = view.canvas.active.as_mut().unwrap();
        let node = &mut board.document.data.nodes[0];
        node.kind = CanvasNodeKind::Link;
        node.set_text("url", address);
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "canvas-pen");
    let p = position(&app, cx, 70, 50);
    cx.simulate_click(p, Modifiers::default());
    let saved = data(&app, cx);
    assert_eq!(
        saved.nodes[0].properties["castleDrawings"][0]["anchor"]["type"],
        "page"
    );
    let loaded = save_and_read_board(&app, cx);
    app.update(cx, |view, cx| {
        let board = view.canvas.active.as_mut().unwrap();
        board.document = loaded;
        board.drawing.restore(&board.document.data);
        board.document.data.nodes[0].set_text("url", "https://example.test/two");
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, "canvas-eraser");
    cx.simulate_click(p, Modifiers::default());
    assert!(
        data(&app, cx).nodes[0]
            .properties
            .contains_key("castleDrawings")
    );
    app.update(cx, |view, cx| {
        view.canvas.active.as_mut().unwrap().document.data.nodes[0].set_text("url", address);
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_click(p, Modifiers::default());
    assert!(
        !data(&app, cx).nodes[0]
            .properties
            .contains_key("castleDrawings")
    );
}

#[gpui::test]
fn pencil_resumes_the_canvas_tool_without_turning_a_finger_tap_into_ink(cx: &mut TestAppContext) {
    use crate::ui::{
        form_factor::FormFactor,
        ink::{Kind, Pointer, Tool, pencil},
    };
    let (app, cx, _dir) = canvas_window(cx);
    app.update(cx, |app, cx| {
        app.form_factor = FormFactor::Tablet;
        cx.notify();
    });
    cx.run_until_parked();
    let original = data(&app, cx);
    click(cx, "canvas-highlighter");
    click(cx, "canvas-ink");
    click(cx, "Blue");
    click(cx, "canvas-size");
    click(cx, "Thick");
    click(cx, "canvas-tool-select");
    let start = position(&app, cx, 50, 60);
    let end = position(&app, cx, 420, 60);
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        cx.simulate_event(TouchEvent {
            id: TouchId(1),
            position: start,
            phase,
            ..Default::default()
        });
    }
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let board = app.canvas.active.as_ref().unwrap();
            assert!(board.drawing.tool.is_none());
            assert!(board.selected.contains("a"));
            // Hover activates the rail, with no mark or history until contact.
            let tools = app.resume_canvas_drawing(window, cx).unwrap();
            assert!(tools.tool == Some(Tool::Draw(Kind::Highlighter)));
            let board = app.canvas.active.as_ref().unwrap();
            assert!(board.focus.is_focused(window) && board.selected.is_empty());
            assert!(board.gesture.is_none() && board.undo.is_empty());
            assert_eq!(board.document.data, original);
            pencil::test_stroke(start, end, Pointer::Up, |event, at| {
                app.draw_on_canvas(event, at, window, cx)
            });
        });
    });
    let drawn = data(&app, cx);
    let stroke = &drawn.extensions["castleDrawings"][0];
    assert_eq!(stroke["kind"], "highlighter");
    assert_eq!(stroke["color"], "#65b3ff");
    let zoom = app.read_with(cx, |app, _| app.canvas.zoom());
    assert!((stroke["width"].as_f64().unwrap() * zoom - 32.).abs() < 0.01);
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(data(&app, cx), original);
}

#[gpui::test]
fn pencil_leaves_placement_and_editing_alone(cx: &mut TestAppContext) {
    use crate::ui::form_factor::FormFactor;
    let (app, cx, _dir) = canvas_window(cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            assert!(app.resume_canvas_drawing(window, cx).is_none());
            app.form_factor = FormFactor::Tablet;
            let text = PlacementTool::Card(CanvasNodeKind::Text);
            app.choose_canvas_tool(Some(text), cx);
            assert!(app.resume_canvas_drawing(window, cx).is_none());
            assert_eq!(app.canvas.active.as_ref().unwrap().tool, Some(text));
            app.choose_canvas_tool(None, cx);
            app.select_canvas_node("a", cx);
            app.canvas.active.as_mut().unwrap().inline_text = true;
            assert!(app.resume_canvas_drawing(window, cx).is_none());
            let board = app.canvas.active.as_ref().unwrap();
            assert!(board.inline_text && board.selected.contains("a"));
            assert!(board.drawing.tool.is_none() && board.undo.is_empty());
        });
    });
}

#[gpui::test]
fn pencil_cancellation_and_card_ink_share_board_history(cx: &mut TestAppContext) {
    use crate::ui::{
        form_factor::FormFactor,
        ink::{Kind, Pointer, Tool, pencil},
    };
    let (app, cx, _dir) = canvas_window(cx);
    let start = position(&app, cx, 50, 60);
    let end = position(&app, cx, 100, 60);
    let original = data(&app, cx);
    for finish in [Pointer::Cancel, Pointer::Up] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                // No prior hover or toolbar press. The first sample starts the stroke.
                app.form_factor = FormFactor::Tablet;
                let tools = app.resume_canvas_drawing(window, cx).unwrap();
                assert!(tools.tool == Some(Tool::Draw(Kind::Pen)));
                pencil::test_stroke(start, end, finish, |event, at| {
                    app.draw_on_canvas(event, at, window, cx)
                });
            });
        });
        if finish == Pointer::Cancel {
            assert_eq!(data(&app, cx), original);
        }
    }
    let drawn = data(&app, cx);
    let mark = &drawn.nodes[0].properties["castleDrawings"][0];
    assert_eq!(mark["nibs"], "a0002d00");
    assert_eq!(
        JsonCanvas::parse(&drawn.serialize().unwrap()).unwrap(),
        drawn
    );
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(data(&app, cx), original);
    cx.simulate_keystrokes("cmd-shift-z");
    assert_eq!(data(&app, cx), drawn);
}

#[gpui::test]
fn solo_tablet_batches_cursor_updates_and_stops_presence_in_background(cx: &mut TestAppContext) {
    use crate::ui::form_factor::FormFactor;
    let (app, cx, _fixture, _events) = task_canvas_window(cx);
    cx.run_until_parked();
    // Let the tablet toolbar settle before mapping the first pointer to the board.
    app.update(cx, |view, cx| {
        view.form_factor = FormFactor::Tablet;
        cx.notify();
    });
    cx.run_until_parked();
    let samples = app.update(cx, |view, _| view.project_cloud.capture_presence());
    cx.simulate_mouse_move(position(&app, cx, 30, 50), None, Modifiers::default());
    cx.run_until_parked();
    let start = samples.try_recv().unwrap();
    cx.simulate_mouse_move(position(&app, cx, 100, 50), None, Modifiers::default());
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(50));
    cx.run_until_parked();
    assert!(samples.is_empty());
    cx.executor().advance_clock(Duration::from_millis(50));
    cx.run_until_parked();
    let last = samples.try_recv().unwrap();
    assert_ne!(start, last);
    assert_eq!(last, app.read_with(cx, |app, cx| app.canvas_presence(cx)));
    app.update(cx, |app, _| {
        app.project_cloud.peers.push(castle_runtime::LivePeer {
            id: "guest".into(),
            device: None,
            label: "Guest".into(),
            view: castle_runtime::LiveView::Project,
        });
    });
    cx.simulate_mouse_move(position(&app, cx, 30, 50), None, Modifiers::default());
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(17));
    cx.run_until_parked();
    let shared = samples.try_recv().unwrap();
    assert_ne!(shared, last);
    assert_eq!(shared, app.read_with(cx, |app, cx| app.canvas_presence(cx)));
    app.update(cx, |app, cx| {
        app.lifecycle_changed(gpui::AppLifecyclePhase::Inactive, cx);
        assert!(!samples.is_closed());
        app.lifecycle_changed(gpui::AppLifecyclePhase::Background, cx);
        assert!(samples.is_closed());
        assert!(app.project_cloud.peers.is_empty());
        app.lifecycle_changed(gpui::AppLifecyclePhase::Foreground, cx);
        assert!(!app.backgrounded);
    });
}

#[gpui::test]
fn live_cursor_sends_the_first_position_then_the_latest_in_each_frame(cx: &mut TestAppContext) {
    let (app, cx, _fixture, _events) = task_canvas_window(cx);
    cx.run_until_parked();
    let samples = app.update(cx, |view, _| view.project_cloud.capture_presence());
    let first = position(&app, cx, 30, 50);
    let last = position(&app, cx, 100, 50);
    cx.simulate_mouse_move(first, None, Modifiers::default());
    cx.run_until_parked();
    let start = samples.try_recv().unwrap();
    assert_eq!(start, app.read_with(cx, |app, cx| app.canvas_presence(cx)));
    for step in [0.2, 0.6, 1.] {
        cx.simulate_mouse_move(first + (last - first) * step, None, Modifiers::default());
    }
    cx.run_until_parked();
    assert!(samples.is_empty());
    cx.executor().advance_clock(Duration::from_millis(17));
    cx.run_until_parked();
    let end = samples.try_recv().unwrap();
    assert_ne!(start, end);
    assert_eq!(end, app.read_with(cx, |app, cx| app.canvas_presence(cx)));
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.simulate_mouse_move(last, None, Modifiers::default());
    cx.run_until_parked();
    assert!(samples.is_empty(), "idle movement shouldn't echo");
    cx.simulate_mouse_move(first, None, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(samples.try_recv().unwrap(), start);
}

#[gpui::test]
fn live_cursor_paints_between_samples_and_stops_at_the_reported_point(cx: &mut TestAppContext) {
    use castle_runtime::{LivePeer, LiveView};
    let (app, cx, _fixture, _events) = task_canvas_window(cx);
    cx.update(|_, cx| cx.set_reduce_motion(false));
    cx.run_until_parked();
    let update = |cx: &mut VisualTestContext, x| {
        app.update(cx, |view, cx| {
            let board = view.canvas.active.as_ref().unwrap();
            view.project_cloud.peers = vec![LivePeer {
                id: "pencil".into(),
                label: "Tablet".into(),
                device: None,
                view: LiveView::Canvas {
                    path: board.document.file.relative_path.clone(),
                    cursor: Some((x, 60.)),
                    ink: Vec::new(),
                },
            }];
            cx.notify();
        });
    };
    let painted_x = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            let view = app.read(cx);
            let area = view
                .canvas
                .active
                .as_ref()
                .unwrap()
                .scroll
                .bounds()
                .scale(window.scale_factor());
            window
                .painted_quads()
                .iter()
                .find(|q| {
                    q.background == rgb(crate::ui::brick::GUEST).into()
                        && area.contains(&q.bounds.center())
                })
                .unwrap()
                .bounds
                .center()
                .x
        })
    };
    update(cx, 340.);
    let first = painted_x(cx);
    cx.executor().advance_clock(Duration::from_millis(40));
    update(cx, 420.);
    let between = painted_x(cx);
    cx.executor().advance_clock(Duration::from_millis(16));
    let next = painted_x(cx);
    // The strips of the cursor arrive one after the other, then rest.
    let mut end = next;
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_millis(16));
        end = painted_x(cx);
    }
    assert!(
        first < between && between < next && next < end,
        "{first:?} {between:?} {next:?} {end:?}"
    );
    let way = position(&app, cx, 420, 60).x - position(&app, cx, 340, 60).x;
    let scale = cx.update(|window, _| window.scale_factor());
    assert_eq!(end - first, way.scale(scale));
    cx.update(|_, cx| cx.set_reduce_motion(true));
    update(cx, 340.);
    assert_eq!(painted_x(cx), first);
}

#[gpui::test]
fn live_ink_previews_then_merges_an_incoming_board_without_moving_the_camera(
    cx: &mut TestAppContext,
) {
    use castle_runtime::{LivePeer, LiveView};
    let (app, cx, (_dir, session), _events) = task_canvas_window(cx);
    let client = session.client();
    let file = client.create_canvas("Sketch".into()).unwrap();
    let path = file.file.relative_path.clone();
    app.update(cx, |view, cx| {
        view.project_cloud.simulate_linked_project();
        view.canvas.active = Some(OpenCanvas::new(file.clone(), cx.focus_handle()));
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    app.update(cx, |view, cx| view.restore_canvas_view(cx));
    cx.run_until_parked();
    click(cx, "canvas-pen");
    let start = position(&app, cx, 20, 20);
    let end = position(&app, cx, 90, 50);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    let live = app.read_with(cx, |view, cx| view.canvas_presence(cx).unwrap());
    let LiveView::Canvas { cursor, ink, .. } = &live else {
        panic!("no preview")
    };
    assert!(cursor.is_some());
    assert_eq!(ink.len(), 1);
    assert_eq!(ink[0].points, [(20., 20.), (90., 50.)]);
    assert_eq!(data(&app, cx), file.data);
    let camera = app.read_with(cx, |view, _| view.canvas.active.as_ref().unwrap().viewport);

    // A second device draws while our pen is still down.
    let mut other = file.data;
    let mut stroke = (*ink[0]).clone();
    stroke.id = "other".into();
    stroke.points = vec![(0., 0.), (30., 30.)];
    let saved = crate::ui::ink::Mark::from_preview(&stroke).write(&stroke.id);
    other
        .extensions
        .insert("castleDrawings".into(), json!([saved]));
    client
        .save_canvas(path.clone(), file.revision, other)
        .unwrap();
    app.update(cx, |view, cx| {
        view.project_cloud.peers = vec![LivePeer {
            id: "another".into(),
            label: "iPad".into(),
            device: None,
            view: LiveView::Canvas {
                path: path.clone(),
                cursor: Some((30., 30.)),
                ink: vec![stroke.into()],
            },
        }];
        view.apply_runtime_event(
            RuntimeEvent::FilesSynced {
                epoch: session.epoch(),
                path: Some(format!("canvas/{path}")),
            },
            cx,
        );
        assert!(
            view.canvas_peers(view.canvas.active.as_ref().unwrap(), cx)
                .is_some()
        );
    });
    cx.run_until_parked();
    let remote_at = position(&app, cx, 30, 30);
    cx.update(|window, cx| {
        window.render_frame(cx);
        let at = remote_at.scale(window.scale_factor());
        assert!(window.painted_quads().iter().any(|q| {
            q.background == rgb(crate::ui::brick::GUEST).into()
                && q.bounds.contains(&at)
                && q.content_mask.bounds.contains(&at)
        }));
    });
    assert!(!data(&app, cx).extensions.contains_key("castleDrawings"));
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let preview = app.read_with(cx, |view, cx| view.canvas_presence(cx).unwrap());
    assert!(matches!(preview, LiveView::Canvas {ink: ref recent, ..} if recent == ink));
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    let saved = client.open_canvas(path).unwrap().data;
    assert_eq!(saved, data(&app, cx));
    assert_eq!(saved.extensions["castleDrawings"][0]["id"], "other");
    assert_eq!(saved.extensions["castleDrawings"][1]["id"], ink[0].id);
    app.read_with(cx, |view, cx| {
        let board = view.canvas.active.as_ref().unwrap();
        assert_eq!(board.viewport, camera);
        assert!(!board.dirty(cx));
    });
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(
        data(&app, cx).extensions["castleDrawings"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        data(&app, cx).extensions["castleDrawings"][0]["id"],
        "other"
    );
}

#[gpui::test]
fn canvas_home_has_no_board_presence(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    app.update(cx, |view, cx| {
        assert!(view.canvas_presence(cx).is_some());
        view.show_canvas_home();
        assert!(view.canvas_presence(cx).is_none());
    });
}

#[gpui::test]
fn lasso_duplicates_card_ink_and_transforms_the_copy_in_one_step(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    click(cx, "canvas-shapes");
    click(cx, "ink-rectangle");
    let start = position(&app, cx, 32, 28);
    let end = position(&app, cx, 126, 82);
    drag(cx, start, end);
    let before = data(&app, cx);
    let original = &before.nodes[0].properties["castleDrawings"][0];
    assert_eq!(
        original["points"]
            .as_str()
            .unwrap()
            .split_whitespace()
            .count(),
        5
    );
    click(cx, "canvas-lasso");
    let a = position(&app, cx, 12, 10);
    let b = position(&app, cx, 150, 106);
    cx.simulate_mouse_down(a, MouseButton::Left, Modifiers::default());
    for at in [point(b.x, a.y), b, point(a.x, b.y)] {
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
    }
    cx.simulate_mouse_up(a, MouseButton::Left, Modifiers::default());
    assert_eq!(before, data(&app, cx));
    click(cx, "ink-copy");
    let copy = data(&app, cx);
    let strokes = copy.nodes[0].properties["castleDrawings"]
        .as_array()
        .unwrap();
    assert_eq!(strokes.len(), 2);
    assert_eq!(&strokes[0], original);
    assert_ne!(strokes[0]["id"], strokes[1]["id"]);
    click(cx, "ink-turn");
    let rotated = data(&app, cx);
    let edited = &rotated.nodes[0].properties["castleDrawings"][1];
    assert_ne!(edited["points"], strokes[1]["points"]);
    assert_eq!(edited["id"], strokes[1]["id"]);
    assert_eq!(edited["anchor"], strokes[1]["anchor"]);
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(data(&app, cx), copy);
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(data(&app, cx), before);
}

#[gpui::test]
fn more_tools_keeps_the_ink_utilities_and_pen_choices(cx: &mut TestAppContext) {
    let (_app, cx, _fixture) = canvas_window(cx);
    click(cx, "canvas-more-ink");
    for id in [
        "ink-pens",
        "ink-laser",
        "ink-picker",
        "ink-fill",
        "ink-stamps",
    ] {
        assert!(cx.debug_bounds(id).is_some(), "{id}");
    }
    for id in [
        "ink-ruler",
        "ink-tint",
        "ink-scratch",
        "ink-tape",
        "ink-favorites",
    ] {
        assert!(cx.debug_bounds(id).is_none(), "{id}");
    }
    click(cx, "ink-pens");
    assert!(cx.debug_bounds("ink-favorites").is_none());
    for id in ["ink-regular", "ink-pencil", "ink-marker", "ink-fountain"] {
        assert!(cx.debug_bounds(id).is_some(), "{id}");
    }
}

#[gpui::test]
fn linked_ink_moves_saves_and_reopens_a_note(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_fixture(cx, true);
    let start = position(&app, cx, 30, 50);
    let end = position(&app, cx, 435, 50);
    let select = position(&app, cx, 110, 50);
    let moved = position(&app, cx, 110, 84);
    click(cx, "canvas-pen");
    drag(cx, start, end);
    click(cx, "canvas-lasso");
    cx.simulate_click(select, Modifiers::default());
    click(cx, "ink-link");
    click(cx, "ink-links-0");
    click(cx, "ink-target-0");
    let linked = data(&app, cx);
    let stroke = &linked.extensions["castleDrawings"][0];
    let note = stroke["inkLink"]["note"].as_str().unwrap();
    drag(cx, select, moved);
    let saved = save_and_read_board(&app, cx);
    let ink = &saved.data.extensions["castleDrawings"][0];
    assert_eq!(ink["id"], stroke["id"]);
    assert_eq!(ink["inkLink"], stroke["inkLink"]);
    assert_ne!(ink["points"], stroke["points"]);
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(data(&app, cx), linked);
    cx.simulate_keystrokes("cmd-shift-z");
    assert_eq!(data(&app, cx), saved.data);
    cx.simulate_click(moved, Modifiers::default());
    click(cx, "ink-open");
    cx.run_until_parked();
    app.read_with(cx, |app, _| assert_eq!(app.route, Route::Note(note.into())));
}

#[gpui::test]
fn shared_laser_expires_from_presence_without_a_board_edit(cx: &mut TestAppContext) {
    use castle_runtime::LiveView;
    let (app, cx, _fixture) = canvas_window(cx);
    app.update(cx, |app, _| app.project_cloud.simulate_linked_project());
    let before = data(&app, cx);
    let start = position(&app, cx, 35, 40);
    let end = position(&app, cx, 420, 40);
    click(cx, "canvas-more-ink");
    click(cx, "ink-laser");
    click(cx, "canvas-ink");
    click(cx, "Green");
    click(cx, "canvas-size");
    click(cx, "Thick");
    cx.simulate_keystrokes("p z");
    drag(cx, start, end);
    let live_ink = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, cx| {
            let Some(LiveView::Canvas { ink, .. }) = app.canvas_presence(cx) else {
                panic!("expected canvas presence")
            };
            ink
        })
    };
    let ink = live_ink(cx);
    assert_eq!(ink.len(), 1);
    assert!(ink[0].id.starts_with("laser-up-"));
    let zoom = app.read_with(cx, |app, _| app.canvas.zoom());
    assert_eq!(ink[0].color, 0x62d997);
    assert!((ink[0].width * zoom - 5.).abs() < 0.01);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    assert!(live_ink(cx).is_empty());
    assert_eq!(data(&app, cx), before);
}

#[gpui::test]
fn successive_laser_trails_expire_independently_without_editing_history(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    let original = data(&app, cx);
    let start = position(&app, cx, 30, 50);
    let end = position(&app, cx, 435, 50);
    click(cx, "canvas-more-ink");
    click(cx, "ink-laser");
    let step = |cx: &mut VisualTestContext, ms, count| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(ms));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.render_frame(cx);
        });
        app.read_with(cx, |app, _| {
            let board = app.canvas.active.as_ref().unwrap();
            assert!(board.undo.is_empty());
            assert_eq!(board.drawing.lasers.count(), count);
        });
    };
    drag(cx, start, end);
    step(cx, 800, 1);
    cx.simulate_click(start, Modifiers::default());
    step(cx, 600, 2);
    step(cx, 200, 1);
    step(cx, 800, 0);
    assert_eq!(original, data(&app, cx));
}

#[gpui::test]
fn shapes_remember_fill_and_lasso_can_change_it_after_saving(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    let start = position(&app, cx, 35, 25);
    let end = position(&app, cx, 150, 94);
    let center = (start + end) * 0.5;
    click(cx, "canvas-shapes");
    click(cx, "ink-filled");
    click(cx, "ink-ellipse");
    drag(cx, start, end);
    let solid = save_and_read_board(&app, cx).data;
    let item = &solid.nodes[0].properties["castleDrawings"][0];
    assert_eq!(item["version"], 2);
    assert_eq!(item["kind"], "pen");
    assert_eq!(item["contours"].as_array().unwrap().len(), 1);
    click(cx, "canvas-lasso");
    cx.simulate_click(center, Modifiers::default());
    click(cx, "ink-remove-fill");
    let outline = data(&app, cx);
    let ring = &outline.nodes[0].properties["castleDrawings"][0];
    assert_eq!(ring["version"], 1);
    assert_eq!(ring["id"], item["id"]);
    assert_eq!(ring["color"], item["color"]);
    assert_eq!(ring["anchor"], item["anchor"]);
    click(cx, "ink-add-fill");
    assert_eq!(data(&app, cx), solid);
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(data(&app, cx), outline);
    click(cx, "canvas-more-ink");
    click(cx, "ink-fill");
    cx.simulate_click(center, Modifiers::default());
    assert_eq!(data(&app, cx), solid);
    for (i, (style, shape, version)) in [
        (None, "ink-triangle", 2),
        (None, "ink-line", 1),
        (Some("ink-outline"), "ink-diamond", 1),
        (None, "ink-rectangle", 1),
    ]
    .into_iter()
    .enumerate()
    {
        click(cx, "canvas-shapes");
        if let Some(style) = style {
            click(cx, style);
        }
        click(cx, shape);
        drag(cx, start, end);
        let drawn = data(&app, cx);
        assert_eq!(
            drawn.nodes[0].properties["castleDrawings"][i + 1]["version"],
            version
        );
    }
}
