use super::*;
use gpui_kit::test::TestWindowExt;

#[gpui::test]
fn continuous_zoom_and_marker_selection_work_without_people(cx: &mut gpui::TestAppContext) {
    cx.update(crate::theme::init_kit);
    let mut surface = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let map = cx.new(|cx| {
            let mut view = MapView::new(Path::new("unused"), cx);
            // Simulate a full queue so the test never contacts a tile server.
            view.pending = MAX_REQUESTS;
            view.set_markers(
                vec![Marker {
                    id: "venue".into(),
                    coordinate: Coordinate::new(Some(0.), Some(0.)).unwrap(),
                    precision: Precision::Address,
                    count: 1,
                    color: ACCENT,
                }],
                cx,
            );
            view
        });
        surface = Some(map.clone());
        gpui_kit::base::Root::new(map, window, cx)
    });
    let map = surface.unwrap();
    cx.update(|window, cx| window.render_frame(cx));
    cx.update(|window, cx| window.render_frame(cx));
    let center = cx.read(|cx| map.read(cx).viewport.unwrap().center());
    cx.simulate_click(center, Default::default());
    assert!(cx.read(|cx| map.read(cx).selected() == Some("venue")));
    for _ in 0..3 {
        cx.simulate_event(ScrollEvent {
            position: center,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(10.))),
            modifiers: Default::default(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
    }
    let zoom = cx.read(|cx| map.read(cx).camera.unwrap().zoom);
    assert!((zoom - 13.25).abs() < 1e-8);
}

#[test]
fn drag_requests_nearest_missing_tiles_within_budget() {
    let viewport = MapViewport {
        width: 768.,
        height: 768.,
    };
    let camera = Camera {
        center: Point {
            x: 0.5625,
            y: 0.5625,
        },
        zoom: 3.,
    };
    let mut view = MapView {
        pending: 2,
        drag: Some((UiPoint::default(), camera)),
        ..Default::default()
    };
    let positions = visible_tiles(camera, viewport, camera.level());
    let center = Tile { z: 3, x: 4, y: 4 };
    let requests = view.candidates(&positions, camera, viewport);
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], center);
    view.tiles.insert(center, TileStatus::Loading);
    assert!(
        !view
            .candidates(&positions, camera, viewport)
            .contains(&center)
    );
}

#[test]
fn parent_tile_covers_missing_detail_until_ready() {
    let viewport = MapViewport {
        width: 100.,
        height: 100.,
    };
    let camera = Camera {
        center: Point {
            x: 0.5625,
            y: 0.5625,
        },
        zoom: 3.25,
    };
    let mut view = MapView::default();
    let positions = visible_tiles(camera, viewport, camera.level());
    let ready = || {
        TileStatus::Ready(Arc::new(RenderImage::new([image::Frame::new(
            image::RgbaImage::new(1, 1),
        )])))
    };
    view.tiles.insert(Tile { z: 2, x: 2, y: 2 }, ready());
    let images = view.images(&positions, camera, viewport);
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].1, camera.tile_size(2));
    view.tiles.insert(positions[0].0, ready());
    let images = view.images(&positions, camera, viewport);
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].1, camera.tile_size(3));
}

#[gpui::test]
fn eviction_preserves_visible_and_loading_tiles(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        let map = cx.new(|cx| MapView::new(Path::new("unused"), cx));
        map.update(cx, |map, cx| {
            let tile = |x| Tile { z: 8, x, y: 1 };
            map.frame = 200;
            for x in 0..130 {
                map.tiles.insert(tile(x), TileStatus::Failed);
                map.recent.insert(tile(x), x as u64);
            }
            map.tiles.insert(tile(0), TileStatus::Loading);
            map.recent.insert(tile(1), map.frame);
            map.trim_cache(cx);
            assert_eq!(map.tiles.len(), 128);
            assert!(map.tiles.contains_key(&tile(0)));
            assert!(map.tiles.contains_key(&tile(1)));
            assert!(!map.tiles.contains_key(&tile(2)));
            assert!(!map.tiles.contains_key(&tile(3)));
        });
    });
}
