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
    drag(cx, "canvas-add-element", ink.center());
    let tools = cx.debug_bounds("canvas-tools").unwrap();
    let ink = cx.debug_bounds("canvas-drawing-tools").unwrap();
    assert_eq!(tools.left(), board.left() + px(14.));
    assert_eq!(ink.bottom(), board.bottom() - px(14.));
    assert!(!ink.intersects(&cx.debug_bounds("canvas-zoom-controls").unwrap()));
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(active.drawing.tool.is_none() && active.picker.is_none());
    });
    let color = cx.debug_bounds("canvas-ink").unwrap().center();
    cx.simulate_click(color, Modifiers::default());
    let red = cx.debug_bounds("Red").unwrap();
    assert!(red.bottom() < ink.top() && board.contains(&red.center()));
}
