use super::*;
use crate::ui::canvas::geometry::Rect;

const POINTS: [(Side, &str); 4] = [
    (Side::Top, "canvas-port-top"),
    (Side::Right, "canvas-port-right"),
    (Side::Bottom, "canvas-port-bottom"),
    (Side::Left, "canvas-port-left"),
];

fn shown(cx: &mut gpui::VisualTestContext) -> Vec<Side> {
    POINTS
        .into_iter()
        .filter(|(_, selector)| cx.debug_bounds(selector).is_some())
        .map(|(side, _)| side)
        .collect()
}

/// The middle of a card's side in the window.
fn edge(
    app: &Entity<CastleApp>,
    cx: &gpui::VisualTestContext,
    card: &str,
    side: Side,
) -> gpui::Point<gpui::Pixels> {
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        let nodes = &active.document.data.nodes;
        let node = nodes.iter().find(|node| node.id == card).unwrap();
        active.scroll.bounds().origin + side.anchor(Rect::from(node), active.viewport)
    })
}

/// Brings the pointer to the middle of a card's side and returns where the
/// point stands.
pub(super) fn approach(
    app: &Entity<CastleApp>,
    cx: &mut gpui::VisualTestContext,
    card: &str,
    side: Side,
) -> gpui::Point<gpui::Pixels> {
    let edge = edge(app, cx, card, side);
    cx.simulate_mouse_move(edge, None, Modifiers::default());
    assert_eq!(shown(cx), [side], "only the point the pointer is near");
    let (_, selector) = POINTS.into_iter().find(|(s, _)| *s == side).unwrap();
    cx.debug_bounds(selector).unwrap().center()
}

#[gpui::test]
fn a_point_shows_outside_the_side_the_pointer_nears(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    app.update(cx, |app, cx| {
        let active = app.canvas.active.as_mut().unwrap();
        let mut group = active.document.data.nodes[0].clone();
        group.id = "group".into();
        group.kind = CanvasNodeKind::Group;
        (group.x, group.y, group.width, group.height) = (0, 260, 500, 300);
        active.document.data.nodes.push(group);
        active.change += 1;
        cx.notify();
    });
    cx.run_until_parked();
    app.update(cx, |app, cx| app.fit_canvas(false, cx));
    cx.run_until_parked();
    for card in ["a", "b", "group"] {
        for (side, selector) in POINTS {
            approach(&app, cx, card, side);
            let point = cx.debug_bounds(selector).unwrap();
            let edge = edge(&app, cx, card, side);
            let clear = match side {
                Side::Top => point.bottom() <= edge.y,
                Side::Right => point.left() >= edge.x,
                Side::Bottom => point.top() >= edge.y,
                Side::Left => point.right() <= edge.x,
            };
            assert!(clear, "{card}'s {selector} stands outside it");
            // Still there once the pointer is on it.
            cx.simulate_mouse_move(point.center(), None, Modifiers::default());
            assert_eq!(shown(cx), [side]);
        }
        let (x, y) = cx.read(|cx| {
            let nodes = &app.read(cx).canvas.active.as_ref().unwrap().document.data;
            let node = nodes.nodes.iter().find(|node| node.id == card).unwrap();
            (node.x + node.width / 2, node.y + node.height / 2)
        });
        let middle = position(&app, cx, x, y);
        cx.simulate_mouse_move(middle, None, Modifiers::default());
        assert_eq!(shown(cx), [], "none in the middle of {card}");
    }
}

#[gpui::test]
fn a_selected_cards_controls_leave_its_top_point_free(cx: &mut TestAppContext) {
    let (app, cx, _fixture, _events) = task_canvas_window(cx);
    let click = position(&app, cx, 150, 110);
    cx.simulate_click(click, Modifiers::default());
    assert!(cx.debug_bounds("canvas-duplicate").is_some());
    let point = approach(&app, cx, "a", Side::Top);
    cx.simulate_mouse_move(point, None, Modifiers::default());
    cx.simulate_mouse_down(point, MouseButton::Left, Modifiers::default());
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(active.connection.dragging());
    });
    assert_eq!(shown(cx), [], "the arrow takes over from the point");
}

#[gpui::test]
fn tapping_by_a_side_shows_its_point_and_tapping_that_connects(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    let edge = edge(&app, cx, "b", Side::Bottom);
    // A finger gives no movement before it lands.
    cx.simulate_click(edge, Modifiers::default());
    assert_eq!(shown(cx), [Side::Bottom]);
    let point = cx.debug_bounds("canvas-port-bottom").unwrap().center();
    cx.simulate_click(point, Modifiers::default());
    let first = position(&app, cx, 70, 50);
    cx.simulate_click(first, Modifiers::default());
    cx.read(|cx| {
        let edges = &app
            .read(cx)
            .canvas
            .active
            .as_ref()
            .unwrap()
            .document
            .data
            .edges;
        let edge = edges.last().unwrap();
        assert_eq!((&*edge.from_node, &*edge.to_node), ("b", "a"));
        assert_eq!(edge.properties["fromSide"], "bottom");
    });
}
