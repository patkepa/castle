use super::*;
use crate::ui::canvas::geometry::Rect;

fn rect(app: &Entity<CastleApp>, cx: &gpui::VisualTestContext, card: &str) -> Rect {
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        let nodes = &active.document.data.nodes;
        Rect::from(nodes.iter().find(|node| node.id == card).unwrap())
    })
}

/// Shows the first card alone at full size and selects it.
fn select_first(
    app: &Entity<CastleApp>,
    cx: &mut gpui::VisualTestContext,
    (width, height): (i64, i64),
    zoom: f64,
) {
    app.update(cx, |app, cx| {
        let active = app.canvas.active.as_mut().unwrap();
        let node = &mut active.document.data.nodes[0];
        (node.width, node.height) = (width, height);
        active.change += 1;
        active.viewport = CanvasViewport {
            x: -200. / zoom,
            y: -200. / zoom,
            zoom,
        };
        cx.notify();
    });
    cx.run_until_parked();
    let middle = position(app, cx, width / 2, height / 2);
    cx.simulate_click(middle, Modifiers::default());
}

fn drag(
    cx: &mut gpui::VisualTestContext,
    from: gpui::Point<gpui::Pixels>,
    (x, y): (f32, f32),
    modifiers: Modifiers,
) {
    let to = from + point(px(x), px(y));
    cx.simulate_mouse_move(from, None, modifiers);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, MouseButton::Left, modifiers);
    cx.simulate_mouse_up(to, MouseButton::Left, modifiers);
}

#[gpui::test]
fn a_corner_can_be_taken_from_just_outside_the_card(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    select_first(&app, cx, (200, 120), 1.);
    let corner = position(&app, cx, 200, 120) + point(px(6.), px(6.));
    drag(cx, corner, (40., 20.), Modifiers::default());
    let card = rect(&app, cx, "a");
    assert_eq!((card.width, card.height), (240, 140));
}

#[gpui::test]
fn a_side_can_be_taken_anywhere_along_it(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    select_first(&app, cx, (200, 120), 1.);
    for y in [25, 95] {
        let width = rect(&app, cx, "a").width;
        let side = position(&app, cx, width, y);
        drag(cx, side, (30., 40.), Modifiers::default());
        let card = rect(&app, cx, "a");
        assert_eq!((card.width, card.height), (width + 30, 120));
    }
}

#[gpui::test]
fn resizing_a_low_card_sideways_keeps_its_height(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    // The size of a new text card in Obsidian.
    select_first(&app, cx, (250, 60), 1.);
    let corner = position(&app, cx, 250, 60) - point(px(6.), px(6.));
    drag(cx, corner, (40., 0.), Modifiers::default());
    let card = rect(&app, cx, "a");
    assert_eq!((card.width, card.height), (290, 60));
}

#[gpui::test]
fn shift_follows_the_pointer_inwards_along_either_axis(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };
    for pull in [(-100., 0.), (0., -100.)] {
        select_first(&app, cx, (400, 300), 1.);
        let corner = position(&app, cx, 400, 300) - point(px(6.), px(6.));
        drag(cx, corner, pull, shift);
        let card = rect(&app, cx, "a");
        assert!(card.width < 400 && card.height < 300);
        assert!((card.width * 3 - card.height * 4).abs() <= 4);
        cx.simulate_keystrokes("cmd-z");
    }
}

#[gpui::test]
fn corners_keep_their_reach_on_a_zoomed_out_board(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    select_first(&app, cx, (200, 120), 0.25);
    let corner = position(&app, cx, 200, 120) + point(px(6.), px(6.));
    drag(cx, corner, (10., 10.), Modifiers::default());
    let card = rect(&app, cx, "a");
    assert_eq!((card.width, card.height), (240, 160));
    // Even this small, the card can still be moved by its middle.
    let middle = position(&app, cx, 120, 80);
    drag(cx, middle, (10., 10.), Modifiers::default());
    let moved = rect(&app, cx, "a");
    assert_eq!((moved.x, moved.y), (40, 40));
    assert_eq!((moved.width, moved.height), (240, 160));
}

#[gpui::test]
fn handles_belong_to_a_single_selected_card(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    assert!(cx.debug_bounds("canvas-selected-bottom-right").is_none());
    select_first(&app, cx, (200, 120), 1.);
    assert!(cx.debug_bounds("canvas-selected-bottom-right").is_some());
    cx.simulate_keystrokes("cmd-a");
    assert!(cx.debug_bounds("canvas-selected-bottom-right").is_none());
    // So a corner moves the selection rather than breaking it up.
    let corner = position(&app, cx, 200, 120) - point(px(6.), px(6.));
    drag(cx, corner, (40., 0.), Modifiers::default());
    assert_eq!(rect(&app, cx, "a").width, 200);
    assert_eq!((rect(&app, cx, "a").x, rect(&app, cx, "b").x), (40, 340));
}

#[gpui::test]
fn a_resize_can_be_abandoned_and_a_press_alone_changes_nothing(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    select_first(&app, cx, (200, 120), 1.);
    let corner = position(&app, cx, 200, 120);
    cx.simulate_click(corner, Modifiers::default());
    cx.simulate_mouse_down(corner, MouseButton::Left, Modifiers::default());
    let away = corner + point(px(60.), px(60.));
    cx.simulate_mouse_move(away, MouseButton::Left, Modifiers::default());
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(away, MouseButton::Left, Modifiers::default());
    let card = rect(&app, cx, "a");
    assert_eq!((card.width, card.height), (200, 120));
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(active.undo.is_empty() && active.drag.is_none());
    });
}

#[gpui::test]
fn a_finger_takes_a_selected_cards_corner_but_not_its_side(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    let corner = |cx: &gpui::VisualTestContext, x, y, reach: f32| {
        let finger = position(&app, cx, x, y) + point(px(reach), px(reach));
        cx.read(|cx| {
            let active = app.read(cx).canvas.active.as_ref().unwrap();
            let (id, handle) = active.touched_corner(finger)?;
            Some((id.to_owned(), handle.name))
        })
    };
    assert_eq!(corner(cx, 200, 120, 15.), None, "nothing is selected");
    select_first(&app, cx, (200, 120), 1.);
    let expected = Some(("a".to_owned(), "bottom-right"));
    assert_eq!(corner(cx, 200, 120, 15.), expected);
    assert_eq!(corner(cx, 200, 120, -15.), expected);
    assert_eq!(corner(cx, 200, 60, 0.), None);
    assert_eq!(corner(cx, 100, 60, 0.), None);
}
