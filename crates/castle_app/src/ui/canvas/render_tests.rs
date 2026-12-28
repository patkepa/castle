use super::{
    cards::{canvas_note_heading, canvas_web_url},
    edge_path::{EdgePath, Side},
    geometry::Rect,
    viewport::CanvasViewport,
};
use castle_runtime::{CanvasEdge, CanvasNode, CanvasNodeKind};
use gpui::{point, px};
#[test]
fn canvas_card_links_normalize_bare_hosts_and_require_web_schemes() {
    assert_eq!(
        canvas_web_url("example.com/path").unwrap().as_str(),
        "https://example.com/path"
    );
    assert_eq!(
        canvas_web_url("HTTP://Example.com").unwrap().as_str(),
        "http://example.com/"
    );
    assert_eq!(
        canvas_web_url("example.com/?next=https://example.net")
            .unwrap()
            .as_str(),
        "https://example.com/?next=https://example.net",
    );
    assert!(canvas_web_url("file:///private/notes.md").is_none());
    assert!(canvas_web_url("javascript:alert(1)").is_none());
}

#[test]
fn canvas_note_links_decode_heading_fragments() {
    let mut node = CanvasNode {
        id: "note".into(),
        kind: CanvasNodeKind::File,
        x: 0,
        y: 0,
        width: 240,
        height: 150,
        properties: Default::default(),
    };
    node.set_text("subpath", "#Release%20Notes-1");
    assert_eq!(
        canvas_note_heading(&node).as_deref(),
        Some("release-notes-1")
    );
    node.set_text("subpath", "#");
    assert!(canvas_note_heading(&node).is_none());
}

#[test]
fn canvas_pointer_and_preview_share_the_zoomed_coordinates() {
    let view = CanvasViewport {
        x: -350.,
        y: 120.,
        zoom: 0.5,
    };
    let canvas_position = view.position(-100, 280);
    assert_eq!(canvas_position, point(px(125.), px(80.)));
    assert_eq!(view.world_at(canvas_position), (-100., 280.));
}

#[test]
fn connector_uses_vertical_anchors_and_hit_testing_follows_the_line() {
    let view = CanvasViewport {
        x: 0.,
        y: 0.,
        zoom: 1.,
    };
    let from = Rect {
        x: 40,
        y: 40,
        width: 100,
        height: 70,
    };
    let to = Rect {
        x: 80,
        y: 280,
        width: 100,
        height: 70,
    };
    let mut edge = CanvasEdge {
        id: "edge".into(),
        from_node: "a".into(),
        to_node: "b".into(),
        properties: Default::default(),
    };
    let inferred = EdgePath::new(from, to, &edge, view);
    assert_eq!(inferred.start(), point(px(90.), px(110.)));
    assert_eq!(inferred.end(), point(px(130.), px(280.)));
    edge.properties.insert("fromSide".into(), "right".into());
    let path = EdgePath::new(from, to, &edge, view);
    assert_eq!(path.start(), point(px(140.), px(75.)));
    assert!(path.distance_to(path.at(0.5)) < 0.1);
    assert!(path.distance_to(point(px(300.), px(300.))) > 20.);
}

#[test]
fn edge_culling_keeps_crossings_bends_labels_and_click_tolerance() {
    let room = gpui::size(px(300.), px(200.));
    let between = |from: f32, to: f32, sides: (Side, Side)| {
        let at = |x| point(px(x), px(100.));
        EdgePath::between(at(from), at(to), sides.0, sides.1, 1.)
    };
    let facing = (Side::Right, Side::Left);
    assert!(between(-100., 400., facing).visible_in(room, 1., false));
    // Both cards are out of view, and the line between them comes back in.
    assert!(between(-10., -30., (Side::Right, Side::Right)).visible_in(room, 1., false));
    let out = between(-100., -60., facing);
    assert!(!out.visible_in(room, 1., false));
    assert!(out.visible_in(room, 1., true));
    assert!(between(-100., -7., facing).visible_in(room, 0.25, false));
}
