use super::*;
use crate::ui::form_factor::FormFactor;
use castle_runtime::DrawingEdge::*;
use gpui::{Bounds, Pixels, Point, TouchEvent, TouchId, TouchPhase, VisualTestContext, size};
use gpui_kit::test::TestWindowExt;

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.render_frame(cx);
        window.simulate_next_frame(cx);
        window.render_frame(cx);
    });
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"))
        .center();
    cx.simulate_click(at, Modifiers::default());
    frame(cx);
}

#[gpui::test]
fn dragging_a_pin_previews_its_size_and_opens_the_map_at_the_drop(cx: &mut TestAppContext) {
    let (app, cx, _project) = canvas_window(cx);
    frame(cx);
    app.update(cx, |app, cx| {
        app.canvas.active.as_mut().unwrap().viewport = CanvasViewport {
            x: -180.,
            y: -110.,
            zoom: 0.75,
        };
        cx.notify();
    });
    frame(cx);
    let start = cx.debug_bounds("canvas-tool-map-marker").unwrap().center();
    let over = position(&app, cx, 220, 180);
    let drop = position(&app, cx, 300, 240);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(over, MouseButton::Left, Modifiers::default());
    frame(cx);
    let preview = cx.debug_bounds("canvas-placement-preview").unwrap();
    assert_eq!(preview.center(), over);
    assert_eq!(preview.size, size(px(360.), px(240.)));
    cx.read(|cx| {
        let board = app.read(cx).canvas.active.as_ref().unwrap();
        let ghost = board.gesture.as_ref().unwrap().bounds().unwrap();
        assert_eq!(
            (ghost.x, ghost.y, ghost.width, ghost.height),
            (-20, 20, 480, 320)
        );
        assert!(board.card_dialog.is_none() && board.undo.is_empty());
    });
    cx.simulate_mouse_up(drop, MouseButton::Left, Modifiers::default());
    frame(cx);
    cx.read(|cx| {
        let board = app.read(cx).canvas.active.as_ref().unwrap();
        let dialog = board.card_dialog.as_ref().unwrap();
        assert!(matches!(dialog.purpose, cards::CardPurpose::Map(_)));
        let b = dialog.bounds;
        assert_eq!((b.x, b.y, b.width, b.height), (60, 80, 480, 320));
        assert!(board.gesture.is_none() && board.tool.is_none());
        assert!(board.undo.is_empty());
    });
}

#[gpui::test]
fn dragging_text_places_once_and_clicking_still_lets_you_size_it(cx: &mut TestAppContext) {
    let (app, cx, _project) = canvas_window(cx);
    frame(cx);
    let start = cx.debug_bounds("canvas-tool-text").unwrap().center();
    let drop = position(&app, cx, 220, 180);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(drop, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(drop, MouseButton::Left, Modifiers::default());
    cx.read(|cx| {
        let board = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(board.inline_text && board.tool.is_none() && board.gesture.is_none());
        let n = board.selected_node().unwrap();
        assert_eq!((n.x, n.y, n.width, n.height), (80, 90, 280, 180));
        assert_eq!((board.document.data.nodes.len(), board.undo.len()), (3, 1));
    });
    cx.simulate_keystrokes("escape cmd-z");
    click(cx, "canvas-tool-text");
    assert!(cx.debug_bounds("canvas-hint").is_some());
    let from = position(&app, cx, 30, 150);
    let to = position(&app, cx, 370, 250);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.read(|cx| {
        let board = app.read(cx).canvas.active.as_ref().unwrap();
        let n = board.selected_node().unwrap();
        assert_eq!((n.x, n.y, n.width, n.height), (30, 150, 340, 100));
        assert_eq!(board.document.data.nodes.len(), 3);
    });
}

#[gpui::test]
fn dropping_a_note_task_link_or_media_starts_the_usual_picker(cx: &mut TestAppContext) {
    let (app, cx, _project) = canvas_window(cx);
    frame(cx);
    let drop = position(&app, cx, 220, 180);
    for (id, tool) in [
        (
            "canvas-tool-note",
            PlacementTool::Card(CanvasNodeKind::File),
        ),
        ("canvas-tool-task", PlacementTool::Task),
        (
            "canvas-tool-link",
            PlacementTool::Card(CanvasNodeKind::Link),
        ),
        ("canvas-tool-media", PlacementTool::Media),
    ] {
        // A drag also works if this was already the selected tool.
        if tool == PlacementTool::Media {
            click(cx, id);
        }
        let start = cx.debug_bounds(id).unwrap().center();
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(drop, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(drop, MouseButton::Left, Modifiers::default());
        if tool == PlacementTool::Media {
            assert!(cx.did_prompt_for_paths());
            cx.simulate_path_prompt_response(|_| None);
        } else {
            cx.read(|cx| {
                let board = app.read(cx).canvas.active.as_ref().unwrap();
                let dialog = board.card_dialog.as_ref().unwrap();
                assert!(dialog.bounds == tool.bounds((220., 180.), (220., 180.)));
                assert!(board.tool.is_none() && board.undo.is_empty());
            });
            cx.simulate_keystrokes("escape");
        }
        frame(cx);
    }
}

#[gpui::test]
fn dragging_back_to_the_button_over_another_palette_or_outside_cancels(cx: &mut TestAppContext) {
    let (app, cx, _project) = canvas_window(cx);
    frame(cx);
    let start = cx.debug_bounds("canvas-tool-text").unwrap().center();
    let over = position(&app, cx, 220, 180);
    for (end, escape) in [
        (start, false),
        (cx.debug_bounds("canvas-pen").unwrap().center(), false),
        (cx.debug_bounds("board-toolbar").unwrap().center(), false),
        (over, true),
    ] {
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(over, MouseButton::Left, Modifiers::default());
        if escape {
            cx.simulate_keystrokes("escape");
            frame(cx);
            assert!(cx.debug_bounds("canvas-placement-preview").is_none());
        }
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
        frame(cx);
        cx.read(|cx| {
            let board = app.read(cx).canvas.active.as_ref().unwrap();
            assert!(board.tool.is_none() && board.drawing.tool.is_none());
            assert!(board.gesture.is_none(), "gesture at {end:?}");
            assert_eq!(
                board.document.data.nodes.len(),
                2,
                "drop at {end:?}, escape={escape}"
            );
            assert!(board.undo.is_empty());
        });
    }
}

#[gpui::test]
fn desktop_grips_move_either_palette_and_preview_swaps_before_saving(cx: &mut TestAppContext) {
    let (app, cx, _project) = canvas_window(cx);
    cx.simulate_resize(size(px(1500.), px(900.)));
    frame(cx);
    let board = cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().scroll.bounds());
    let header = cx.debug_bounds("board-toolbar").unwrap();
    let elements = cx.debug_bounds("canvas-tools").unwrap();
    let drawing = cx.debug_bounds("canvas-drawing-tools").unwrap();
    assert_eq!(elements.bottom(), board.bottom() - px(14.));
    assert_eq!(drawing.right(), board.right() - px(14.));
    for bar in [elements, drawing] {
        assert!(board.contains(&bar.center()) && !header.intersects(&bar));
    }

    for (grip, source, swapped, target, original, result) in [
        (
            "canvas-move-elements",
            "canvas-tools",
            "canvas-drawing-tools",
            drawing.center(),
            [Bottom, Right],
            [Right, Bottom],
        ),
        (
            "canvas-move-drawing",
            "canvas-drawing-tools",
            "canvas-tools",
            drawing.center(),
            [Right, Bottom],
            [Bottom, Right],
        ),
    ] {
        let at = cx.debug_bounds(grip).unwrap().center();
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        frame(cx);
        assert_eq!(cx.debug_bounds("dragging-tools"), cx.debug_bounds(source));
        assert!(cx.debug_bounds("swapping-tools").is_none());
        cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::default());
        frame(cx);
        assert_eq!(cx.debug_bounds("dragging-tools"), cx.debug_bounds(source));
        assert_eq!(cx.debug_bounds("swapping-tools"), cx.debug_bounds(swapped));
        cx.read(|cx| assert_eq!(app.read(cx).library_state.canvas_tool_edges(), original));
        cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
        frame(cx);
        assert!(cx.debug_bounds("dragging-tools").is_none());
        assert!(cx.debug_bounds("swapping-tools").is_none());
        cx.read(|cx| assert_eq!(app.read(cx).library_state.canvas_tool_edges(), result));
    }
    assert_eq!(cx.debug_bounds("canvas-tools"), Some(elements));
    assert_eq!(cx.debug_bounds("canvas-drawing-tools"), Some(drawing));
    // Returning to the starting grip cancels a preview without cycling edges.
    let start = cx.debug_bounds("canvas-move-drawing").unwrap().center();
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(elements.center(), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(start, MouseButton::Left, Modifiers::default());
    frame(cx);
    assert_eq!(cx.debug_bounds("canvas-drawing-tools"), Some(drawing));
    assert!(cx.debug_bounds("dragging-tools").is_none());
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(active.tool.is_none() && active.drawing.tool.is_none());
        assert!(active.gesture.is_none() && active.undo.is_empty());
        assert!(active.picker.is_none());
    });
}

#[gpui::test]
fn palettes_can_be_hidden_independently_and_restored_from_canvas_actions(cx: &mut TestAppContext) {
    use gpui_kit::test::TestQueryExt;

    let (app, cx, _project) = canvas_window(cx);
    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        window.render_frame(cx);
        for label in [
            "Move element tools",
            "Move drawing tools",
            "Hide element tools",
            "Hide drawing tools",
        ] {
            window.find_by_label(label);
        }
    });
    click(cx, "canvas-move-elements");
    let left = cx.debug_bounds("canvas-tools").unwrap();
    cx.read(|cx| {
        assert_eq!(
            app.read(cx).library_state.canvas_tool_edges(),
            [Left, Right]
        )
    });
    click(cx, "canvas-ink");
    assert!(cx.debug_bounds("Red").is_some());
    click(cx, "canvas-hide-elements");
    assert!(cx.debug_bounds("canvas-tools").is_none());
    assert!(cx.debug_bounds("Red").is_some());
    click(cx, "canvas-hide-drawing");
    assert!(cx.debug_bounds("canvas-drawing-tools").is_none());
    assert!(cx.debug_bounds("Red").is_none());
    cx.read(|cx| {
        let app = app.read(cx);
        assert_eq!(app.library_state.canvas_tools_visible(), [false; 2]);
        assert!(app.canvas.active.as_ref().unwrap().drawing.tool.is_none());
    });
    click(cx, "canvas-menu");
    click(cx, "canvas-toggle-elements");
    assert_eq!(cx.debug_bounds("canvas-tools"), Some(left));
    assert!(cx.debug_bounds("canvas-drawing-tools").is_none());
    click(cx, "canvas-tool-text");
    click(cx, "canvas-menu");
    click(cx, "canvas-toggle-drawing");
    assert!(cx.debug_bounds("canvas-hint").is_some());
    assert!(cx.debug_bounds("canvas-drawing-tools").is_some());
    click(cx, "canvas-hide-elements");
    assert!(cx.debug_bounds("canvas-hint").is_none());
    cx.read(|cx| {
        let app = app.read(cx);
        assert_eq!(app.library_state.canvas_tools_visible(), [false, true]);
        let active = app.canvas.active.as_ref().unwrap();
        assert!(active.undo.is_empty() && active.gesture.is_none() && active.tool.is_none());
    });
}

fn tablet(app: &Entity<CastleApp>, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    app.update(cx, |app, cx| {
        app.form_factor = FormFactor::Tablet;
        cx.notify();
    });
    cx.simulate_resize(size(px(860.), px(900.)));
    frame(cx);
    cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().scroll.bounds())
}

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, position: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(1),
        position,
        phase,
        ..Default::default()
    });
}

fn hold(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx.debug_bounds(id).unwrap().center();
    touch(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(550));
    frame(cx);
}

#[gpui::test]
fn a_quick_touch_drag_places_an_element_and_a_tap_selects_the_tool(cx: &mut TestAppContext) {
    let (app, cx, _project) = canvas_window(cx);
    let board = tablet(&app, cx);
    click(cx, "canvas-pen");
    let start = cx.debug_bounds("canvas-tool-map-marker").unwrap().center();
    let drop = board.center();
    for finish in [TouchPhase::Cancelled, TouchPhase::Ended] {
        touch(cx, TouchPhase::Started, start);
        touch(cx, TouchPhase::Moved, drop);
        frame(cx);
        assert!(cx.debug_bounds("canvas-placement-preview").is_some());
        cx.executor().advance_clock(Duration::from_millis(550));
        touch(cx, finish, drop);
        frame(cx);
        cx.read(|cx| {
            let app = app.read(cx);
            let board = app.canvas.active.as_ref().unwrap();
            assert_eq!(board.card_dialog.is_some(), finish == TouchPhase::Ended);
            assert_eq!(
                board.drawing.tool.is_some(),
                finish == TouchPhase::Cancelled
            );
            assert!(board.gesture.is_none() && board.tool.is_none());
            assert_eq!(app.library_state.canvas_tool_edges(), [Bottom, Right]);
        });
    }
    cx.simulate_keystrokes("escape");
    frame(cx);
    touch(cx, TouchPhase::Started, start);
    touch(cx, TouchPhase::Ended, start);
    cx.read(|cx| {
        let board = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(board.tool, Some(PlacementTool::Map));
        assert!(board.gesture.is_none() && board.card_dialog.is_none());
    });
}

#[gpui::test]
fn tablet_centers_tools_in_the_board_without_zoom_buttons(cx: &mut TestAppContext) {
    let (app, cx, _project) = canvas_window(cx);
    assert!(cx.debug_bounds("canvas-zoom-controls").is_some());
    let board = tablet(&app, cx);
    let tools = cx.debug_bounds("canvas-tools").unwrap();
    let ink = cx.debug_bounds("canvas-drawing-tools").unwrap();
    assert!((tools.center().x - board.center().x).abs() <= px(1.));
    assert_eq!(tools.bottom(), board.bottom() - px(14.));
    assert!((ink.center().y - board.center().y).abs() <= px(1.));
    assert_eq!(ink.right(), board.right() - px(14.));
    assert!(cx.debug_bounds("canvas-zoom-controls").is_none());
    assert!(!ink.intersects(&tools));
    let add = cx.debug_bounds("canvas-add-element").unwrap();
    assert!(tools.contains(&add.center()));
    touch(cx, TouchPhase::Started, add.center());
    touch(cx, TouchPhase::Ended, add.center());
    cx.read(|cx| {
        assert!(
            app.read(cx)
                .canvas
                .active
                .as_ref()
                .unwrap()
                .picker
                .is_some()
        )
    });
}

#[gpui::test]
fn tapping_a_tablet_grip_moves_one_edge_and_close_only_hides_its_palette(cx: &mut TestAppContext) {
    let (app, cx, _project) = canvas_window(cx);
    tablet(&app, cx);
    for id in ["canvas-move-drawing", "canvas-hide-drawing"] {
        let at = cx.debug_bounds(id).unwrap().center();
        touch(cx, TouchPhase::Started, at);
        touch(cx, TouchPhase::Ended, at);
        frame(cx);
    }
    assert!(cx.debug_bounds("canvas-drawing-tools").is_none());
    assert!(cx.debug_bounds("canvas-tools").is_some());
    cx.read(|cx| {
        let app = app.read(cx);
        assert_eq!(app.library_state.canvas_tool_edges(), [Right, Bottom]);
        assert_eq!(app.library_state.canvas_tools_visible(), [true, false]);
        assert!(app.canvas.active.as_ref().unwrap().undo.is_empty());
    });
}

#[gpui::test]
fn holding_either_toolbar_swaps_its_edge_without_editing_the_board(cx: &mut TestAppContext) {
    let (app, cx, _project) = canvas_window(cx);
    let board = tablet(&app, cx);
    let before = cx.read(|cx| {
        app.read(cx)
            .canvas
            .active
            .as_ref()
            .unwrap()
            .document
            .data
            .clone()
    });
    let tools = cx.debug_bounds("canvas-tools").unwrap();
    let ink = cx.debug_bounds("canvas-drawing-tools").unwrap();

    hold(cx, "canvas-tool-text");
    assert_eq!(cx.debug_bounds("dragging-tools"), Some(tools));
    touch(cx, TouchPhase::Moved, ink.center());
    frame(cx);
    let moved_tools = cx.debug_bounds("canvas-tools").unwrap();
    let moved_ink = cx.debug_bounds("canvas-drawing-tools").unwrap();
    assert_eq!(moved_tools.right(), ink.right());
    assert_eq!(moved_ink.bottom(), tools.bottom());
    assert!(moved_tools.size.height > moved_tools.size.width);
    assert!(moved_ink.size.width > moved_ink.size.height);
    assert!(!moved_ink.intersects(&moved_tools));
    // Crossing an occupied edge during a drag must not commit the swap early.
    touch(cx, TouchPhase::Moved, point(board.left(), board.center().y));
    frame(cx);
    assert_eq!(cx.debug_bounds("canvas-drawing-tools"), Some(ink));
    touch(cx, TouchPhase::Ended, ink.center());
    frame(cx);
    assert_eq!(cx.debug_bounds("canvas-tools"), Some(moved_tools));
    assert_eq!(cx.debug_bounds("canvas-drawing-tools"), Some(moved_ink));
    cx.read(|cx| {
        assert_eq!(
            app.read(cx).library_state.canvas_tool_edges(),
            [Right, Bottom]
        )
    });

    hold(cx, "canvas-pen");
    assert_eq!(cx.debug_bounds("dragging-tools"), Some(moved_ink));
    touch(cx, TouchPhase::Moved, moved_tools.center());
    touch(cx, TouchPhase::Ended, moved_tools.center());
    frame(cx);
    assert_eq!(cx.debug_bounds("canvas-tools"), Some(tools));
    assert_eq!(cx.debug_bounds("canvas-drawing-tools"), Some(ink));
    cx.read(|cx| {
        let app = app.read(cx);
        let active = app.canvas.active.as_ref().unwrap();
        assert_eq!(app.library_state.canvas_tool_edges(), [Bottom, Right]);
        assert!(active.tool.is_none() && active.drawing.tool.is_none());
        assert!(active.gesture.is_none() && active.undo.is_empty());
        assert_eq!(active.document.data, before);
    });
}

#[gpui::test]
fn dropping_on_the_end_of_a_narrow_toolbar_takes_priority_over_the_nearest_edge(
    cx: &mut TestAppContext,
) {
    let (app, cx, _project) = canvas_window(cx);
    tablet(&app, cx);
    cx.simulate_resize(size(px(470.), px(900.)));
    frame(cx);

    let pen = cx.debug_bounds("canvas-pen").unwrap().center();
    touch(cx, TouchPhase::Started, pen);
    touch(cx, TouchPhase::Ended, pen);
    frame(cx);
    let board = cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().scroll.bounds());
    let close = cx.debug_bounds("canvas-hide-elements").unwrap();
    let at = point(close.right() - px(4.), close.center().y);
    assert!(board.right() - at.x < board.bottom() - at.y);
    hold(cx, "canvas-pen");
    touch(cx, TouchPhase::Moved, at);
    frame(cx);
    touch(cx, TouchPhase::Ended, at);
    frame(cx);
    cx.read(|cx| {
        let app = app.read(cx);
        assert_eq!(app.library_state.canvas_tool_edges(), [Right, Bottom]);
        assert_eq!(app.library_state.canvas_tools_visible(), [true; 2]);
        let active = app.canvas.active.as_ref().unwrap();
        assert!(active.drawing.tool.is_some() && active.picker.is_none());
        assert!(active.drawing.is_empty());
    });
}

#[gpui::test]
fn cancelled_holds_and_quick_swipes_do_not_move_or_activate_tools(cx: &mut TestAppContext) {
    let (app, cx, _project) = canvas_window(cx);
    let board = tablet(&app, cx);
    let target = point(board.center().x, board.top());
    let original = cx.debug_bounds("canvas-drawing-tools").unwrap();
    let at = cx.debug_bounds("canvas-eraser").unwrap().center();
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Moved, target);
    cx.executor().advance_clock(Duration::from_millis(550));
    touch(cx, TouchPhase::Ended, target);
    frame(cx);
    assert_eq!(cx.debug_bounds("canvas-drawing-tools"), Some(original));
    hold(cx, "canvas-eraser");
    touch(cx, TouchPhase::Moved, target);
    frame(cx);
    assert_eq!(
        cx.debug_bounds("canvas-drawing-tools").unwrap().top(),
        board.top() + px(14.)
    );
    touch(cx, TouchPhase::Cancelled, target);
    frame(cx);
    assert_eq!(cx.debug_bounds("canvas-drawing-tools"), Some(original));
    hold(cx, "canvas-eraser");
    touch(cx, TouchPhase::Ended, at);
    frame(cx);
    assert_eq!(cx.debug_bounds("canvas-drawing-tools"), Some(original));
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
fn desktop_alt_drag_moves_tools_and_opens_the_palette_inward(cx: &mut TestAppContext) {
    let (app, cx, _project) = canvas_window(cx);
    let board = cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().scroll.bounds());
    let alt = Modifiers {
        alt: true,
        ..Default::default()
    };
    let drag = |cx: &mut VisualTestContext, id, target| {
        let from = cx.debug_bounds(id).unwrap().center();
        cx.simulate_mouse_down(from, MouseButton::Left, alt);
        cx.simulate_mouse_move(target, MouseButton::Left, alt);
        cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
        frame(cx);
    };
    drag(cx, "canvas-eraser", point(board.left(), board.center().y));
    let ink = cx.debug_bounds("canvas-drawing-tools").unwrap();
    assert_eq!(ink.left(), board.left() + px(14.));
    drag(
        cx,
        "canvas-add-element",
        point(board.center().x, board.top()),
    );
    assert_eq!(
        cx.debug_bounds("canvas-tools").unwrap().top(),
        board.top() + px(14.)
    );
    drag(
        cx,
        "canvas-tool-map-marker",
        point(board.center().x, board.bottom()),
    );
    drag(cx, "canvas-tool-map-marker", ink.center());
    let tools = cx.debug_bounds("canvas-tools").unwrap();
    let ink = cx.debug_bounds("canvas-drawing-tools").unwrap();
    assert_eq!(tools.left(), board.left() + px(14.));
    assert_eq!(ink.bottom(), board.bottom() - px(14.));
    assert!(!ink.intersects(&cx.debug_bounds("canvas-zoom-controls").unwrap()));
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(active.drawing.tool.is_none() && active.picker.is_none());
        assert!(active.tool.is_none() && active.card_dialog.is_none());
    });
    let color = cx.debug_bounds("canvas-ink").unwrap().center();
    cx.simulate_click(color, Modifiers::default());
    let red = cx.debug_bounds("Red").unwrap();
    assert!(red.bottom() < ink.top() && board.contains(&red.center()));
}
