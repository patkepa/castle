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

    // UIKit delivers both axes even when GPUI also reports a vertical scroll.
    let delta = point(px(31.), px(-18.));
    let before = cx.read(|cx| map.read(cx).camera.unwrap());
    map.update(cx, |map, cx| map.pan_by(delta, cx));
    cx.simulate_event(ScrollEvent {
        position: center,
        delta: gpui::ScrollDelta::Pixels(delta),
        source: gpui::ScrollSource::Touch,
        touch_phase: gpui::TouchPhase::Moved,
        ..Default::default()
    });
    let panned = before.pan(31., -18.);
    assert!(cx.read(|cx| map.read(cx).camera == Some(panned)));
    map.update(cx, |map, cx| map.magnify(center + delta, 1., cx));
    let expected = panned.zoom_at(1., Point { x: 31., y: -18. });
    assert!(cx.read(|cx| map.read(cx).camera == Some(expected)));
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

#[test]
fn panning_a_pin_inverts_the_tile_projection_and_wraps_longitude() {
    let start = Coordinate::new(Some(52.23), Some(179.99)).unwrap();
    for (width, height) in [(478., 318.), (6000., 3000.)] {
        let map = PinnedMap::new(start, 5.25, (width, height));
        let end = map.pan(-0.1, 0.05);
        assert!(end.lat > start.lat && end.lon < 0.);
        let restored = PinnedMap::new(end, 5.25, (width, height)).pan(0.1, -0.05);
        assert!((restored.lat - start.lat).abs() < 1e-10);
        assert!((restored.lon - start.lon).abs() < 1e-10);
        for dy in [-100., 100.] {
            let pole = map.pan(0., dy);
            assert!((pole.lat.abs() - 85.05112878).abs() < 1e-7);
        }
    }
}

#[test]
fn canvas_zoom_keeps_the_same_tiles_and_projects_the_pin_to_the_current_center() {
    let mut map = MapView::default();
    let location = Coordinate::new(Some(52.23), Some(21.01)).unwrap();
    let mut previous = None;
    for scale in [1., 0.41, 0.39, 0.2, 0.05, 0.8, 2., 1.] {
        map.pin(location, 16., (478., 318.), scale, true);
        let camera = map.camera.unwrap();
        let viewport = map.pinned_viewport.unwrap();
        let positions = visible_tiles(camera, viewport, camera.level());
        assert!(!positions.is_empty());
        assert_eq!(camera.level(), 16);
        if let Some(last) = previous {
            assert_eq!(positions, last);
        }
        previous = Some(positions);
        let bounds = Bounds::new(
            point(px(53.5), px(26.)),
            size(
                px((478. * scale).round() as f32),
                px((318. * scale).round() as f32),
            ),
        );
        let center = camera.marker(location, viewport);
        let tile = pinned_tile_bounds(bounds, viewport, center, 256.);
        assert_eq!(tile.origin, bounds.center());
        let next = pinned_tile_bounds(
            bounds,
            viewport,
            Point {
                x: center.x + 256.,
                y: center.y,
            },
            256.,
        );
        assert_eq!(tile.right(), next.left());
    }
}

#[test]
fn selecting_a_canvas_map_retries_missing_tiles_and_keeps_loaded_images() {
    let mut map = MapView::default();
    let point = Coordinate::new(Some(0.), Some(0.)).unwrap();
    map.pin(point, 12., (478., 318.), 1., true);
    let loaded = Tile {
        z: 12,
        x: 2048,
        y: 2048,
    };
    let missing = Tile { x: 2047, ..loaded };
    map.tiles.insert(
        loaded,
        TileStatus::Ready(Arc::new(RenderImage::new([image::Frame::new(
            image::RgbaImage::new(1, 1),
        )]))),
    );
    map.tiles.insert(missing, TileStatus::Failed);
    map.pin(point, 12., (478., 318.), 0.2, false);
    assert!(!map.tiles.contains_key(&missing));
    map.pin(point, 12., (478., 318.), 1., true);
    assert!(matches!(map.tiles.get(&loaded), Some(TileStatus::Ready(_))));
}
