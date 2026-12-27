use super::*;
use crate::ui::canvas::{PlacementTool, interaction_tests::canvas_window};
use castle_runtime::JsonCanvas;
use gpui::{
    Modifiers, PinchEvent, ScrollDelta, ScrollEvent, TouchEvent, TouchId, TouchPhase, point,
};
use gpui_kit::test::TestWindowExt;

fn place_map(app: &gpui::Entity<CastleApp>, cx: &mut gpui::VisualTestContext) {
    app.update(cx, |this, cx| {
        let board = this.canvas.active.as_mut().unwrap();
        board.document.data.nodes[1].x = 600;
        let node = &mut board.document.data.nodes[0];
        node.width = 480;
        node.height = 320;
        let mut place = Location::coordinates("0, 0").unwrap().unwrap();
        place.zoom = 10.;
        place.write(node);
        board.viewport = crate::ui::canvas::viewport::CanvasViewport {
            x: -180.,
            y: -160.,
            zoom: 0.75,
        };
        board.change += 1;
        cx.notify();
    });
    cx.run_until_parked();
}

fn drag(cx: &mut gpui::VisualTestContext, start: Point<Pixels>, end: Point<Pixels>) {
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
}

#[gpui::test]
fn wheel_and_precise_scrolling_zoom_only_the_focused_map(cx: &mut gpui::TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    place_map(&app, cx);
    let center = cx.debug_bounds("canvas-map-a").unwrap().center();
    let wheel = |position, dy| ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0., dy)),
        ..Default::default()
    };
    let zooms = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| {
            let active = app.read(cx).canvas.active.as_ref().unwrap();
            let place = Location::read(&active.document.data.nodes[0]).unwrap();
            assert_eq!((place.point.lat, place.point.lon), (0., 0.));
            (place.zoom, active.viewport.zoom, active.undo.len())
        })
    };
    cx.simulate_event(wheel(center, 1.));
    let (zoom, board, undo) = zooms(cx);
    assert_eq!((zoom, undo), (10., 0));
    assert!(board > 0.75);
    cx.simulate_click(center, Modifiers::default());
    cx.simulate_event(wheel(center, -1.));
    assert_eq!(zooms(cx), (9., board, 1));
    for (phase, dy) in [
        (TouchPhase::Started, 12.),
        (TouchPhase::Moved, 18.),
        (TouchPhase::Ended, 0.),
    ] {
        cx.simulate_event(ScrollEvent {
            position: center + point(px(50.), px(20.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            touch_phase: phase,
            ..Default::default()
        });
    }
    assert_eq!(zooms(cx), (9.25, board, 2));
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(zooms(cx), (9., board, 1));
    cx.simulate_click(center, Modifiers::default());
    let outside = center - point(px(220.), px(0.));
    cx.simulate_event(wheel(outside, 1.));
    assert!(zooms(cx).1 > board);
    assert_eq!(zooms(cx).0, 9.);

    let (_, board, undo) = zooms(cx);
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("canvas-map-move").is_none());
    cx.simulate_event(wheel(center, 1.));
    let (map, zoom, edits) = zooms(cx);
    assert!(zoom > board);
    assert_eq!((map, edits), (9., undo));
}

#[gpui::test]
fn pinch_keeps_its_initial_target_and_stops_at_map_zoom_limits(cx: &mut gpui::TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    place_map(&app, cx);
    let center = cx.debug_bounds("canvas-map-a").unwrap().center();
    let outside = center - point(px(220.), px(0.));
    cx.simulate_click(center, Modifiers::default());
    // The first finger may already have started a map pan.
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        center + point(px(10.), px(5.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert!(cx.read(|cx| app.read(cx).canvas.active.as_ref().unwrap().drag.is_some()));
    for (position, phase, delta) in [
        (center, TouchPhase::Started, 0.),
        (center, TouchPhase::Moved, 0.25),
        (outside, TouchPhase::Moved, 0.6),
        (outside, TouchPhase::Ended, 0.),
    ] {
        cx.simulate_event(PinchEvent {
            position,
            phase,
            delta,
            ..Default::default()
        });
    }
    cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        let place = Location::read(active.selected_node().unwrap()).unwrap();
        assert_eq!((place.point.lat, place.point.lon), (0., 0.));
        assert!((place.zoom - 11.).abs() < 1e-6);
        assert_eq!(active.viewport.zoom, 0.75);
        assert_eq!(active.undo.len(), 1);
    });
    for _ in 0..10 {
        cx.simulate_event(ScrollEvent {
            position: center,
            delta: ScrollDelta::Lines(point(0., 3.)),
            ..Default::default()
        });
    }
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(
            Location::read(active.selected_node().unwrap())
                .unwrap()
                .zoom,
            19.
        );
        assert_eq!(active.viewport.zoom, 0.75);
    });
    cx.simulate_event(PinchEvent {
        position: center,
        phase: TouchPhase::Started,
        delta: -0.5,
        ..Default::default()
    });
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(
            Location::read(active.selected_node().unwrap())
                .unwrap()
                .zoom,
            18.
        );
        assert_eq!(active.viewport.zoom, 0.75);
    });
}

#[gpui::test]
fn selected_map_pans_under_the_pin_and_commits_one_undoable_change(cx: &mut gpui::TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    assert!(cx.debug_bounds("canvas-map-credit").is_none());
    place_map(&app, cx);
    let bounds = cx.debug_bounds("canvas-map-a").unwrap();
    assert!(!bounds.contains(&cx.debug_bounds("canvas-map-credit").unwrap().center()));
    let start = bounds.center();
    cx.simulate_click(start, Modifiers::default());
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
    let end = start + point(px(60.), px(30.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        start + point(px(45.), px(24.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(active.document.data, before);
        assert!(
            active
                .drag
                .as_ref()
                .unwrap()
                .map_pan_for("a")
                .unwrap()
                .point
                .is_some()
        );
    });
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(active.undo.len(), 1);
        assert!(!active.has_draft(cx));
        let node = active.selected_node().unwrap();
        let place = Location::read(node).unwrap();
        assert_eq!((node.x, node.y, node.width, node.height), (0, 0, 480, 320));
        assert_eq!(place.zoom, 10.);
        assert!((place.point.lon + 80. * 360. / (256. * 1024.)).abs() < 1e-8);
        assert!(place.point.lat > 0.);
        assert_eq!(place.label, place.coordinate_text());
        assert_eq!(active.viewport.zoom, 0.75);
    });
    cx.simulate_keystrokes("cmd-z");
    cx.read(|cx| {
        assert_eq!(
            app.read(cx).canvas.active.as_ref().unwrap().document.data,
            before
        )
    });
}

#[gpui::test]
fn map_card_move_resize_zoom_and_cancel_keep_their_own_gestures(cx: &mut gpui::TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    place_map(&app, cx);
    let center = cx.debug_bounds("canvas-map-a").unwrap().center();
    let delta = point(px(30.), px(15.));
    drag(cx, center, center + delta);
    let grip = cx.debug_bounds("canvas-map-move").unwrap().center();
    drag(cx, grip, grip + delta);
    let corner = cx
        .debug_bounds("canvas-selected-bottom-right")
        .unwrap()
        .center();
    drag(cx, corner, corner + delta);
    let center = cx.debug_bounds("canvas-map-a").unwrap().center();
    drag(cx, center, center + point(px(1.), px(1.)));
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(center + delta, MouseButton::Left, Modifiers::default());
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(center + delta, MouseButton::Left, Modifiers::default());
    assert!(cx.debug_bounds("map-zoom-1").is_none());
    cx.simulate_click(center, Modifiers::default());
    let zoom = cx.debug_bounds("map-zoom-1").unwrap().center();
    cx.simulate_click(zoom, Modifiers::default());
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(active.undo.len(), 4);
        let node = active.selected_node().unwrap();
        let place = Location::read(node).unwrap();
        assert_eq!(
            (node.x, node.y, node.width, node.height),
            (80, 40, 520, 340)
        );
        assert_eq!(
            (place.point.lat, place.point.lon, place.zoom),
            (0., 0., 11.)
        );
    });
}

#[gpui::test]
fn preview_pan_and_zoom_use_displayed_size_and_wait_for_save(cx: &mut gpui::TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    place_map(&app, cx);
    cx.update(|window, cx| {
        app.update(cx, |this, cx| {
            let node = &mut this.canvas.active.as_mut().unwrap().document.data.nodes[0];
            node.set_text("text", "Market");
            let rect = Rect::from(&*node);
            this.request_map(rect, Some("a".into()), window, cx);
        });
    });
    cx.run_until_parked();
    let bounds = cx.debug_bounds("canvas-map-preview").unwrap();
    let start = bounds.center();
    let end = start + point(bounds.size.width / 4., px(0.));
    for (id, finish) in [(1, TouchPhase::Cancelled), (2, TouchPhase::Ended)] {
        let down = start + point(px(0.), px(25.));
        for (phase, position) in [
            (TouchPhase::Started, start),
            (TouchPhase::Moved, down),
            (finish, down),
        ] {
            cx.simulate_event(TouchEvent {
                id: TouchId(id),
                position,
                phase,
                ..Default::default()
            });
        }
        app.update(cx, |this, _| {
            let picker = this.picker().unwrap();
            assert!(picker.drag.is_none());
            assert_eq!(
                picker.selected.as_ref().unwrap().point.lat > 0.,
                finish == TouchPhase::Ended
            );
        });
    }
    drag(cx, start, end);
    cx.simulate_event(ScrollEvent {
        position: start,
        delta: ScrollDelta::Lines(point(0., 1.)),
        ..Default::default()
    });
    cx.simulate_event(PinchEvent {
        position: start,
        phase: TouchPhase::Ended,
        delta: 1.,
        ..Default::default()
    });
    cx.update(|window, cx| {
        app.update(cx, |this, cx| {
            let active = this.canvas.active.as_ref().unwrap();
            assert!(active.undo.is_empty());
            assert_eq!(active.viewport.zoom, 0.75);
            assert_eq!(
                Location::read(&active.document.data.nodes[0]).unwrap().zoom,
                10.
            );
            assert_eq!(
                Location::read(&active.document.data.nodes[0])
                    .unwrap()
                    .point
                    .lon,
                0.
            );
            this.save_map(window, cx);
            let active = this.canvas.active.as_ref().unwrap();
            let place = Location::read(active.selected_node().unwrap()).unwrap();
            assert_eq!(place.label, "Market");
            assert_eq!(place.zoom, 12.);
            assert!((place.point.lon + 478. / 4. * 360. / (256. * 1024.)).abs() < 1e-6);
            assert_eq!(active.undo.len(), 1);
        });
    });
}

#[test]
fn search_results_use_longitude_first_and_choose_an_area_for_the_place() {
    let results = places(&json!({"features":[
        {"geometry":{"coordinates":[21.0122,52.2297]},"properties":{"name":"Warsaw","city":"Warsaw","country":"Poland","type":"city"}},
        {"geometry":{"coordinates":[21.01,52.2]},"properties":{"street":"Marszałkowska","housenumber":"1","city":"Warsaw","type":"house"}},
        {"geometry":{"coordinates":[21,91]}}
    ]}));
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].label, "Warsaw, Poland");
    assert_eq!(results[0].point.lat, 52.2297);
    assert_eq!(results[1].label, "Marszałkowska 1, Warsaw");
    assert!(results[0].zoom < results[1].zoom);
}

#[test]
fn map_round_trips_coordinates_and_preserves_extension_fields() {
    assert!(Location::coordinates("Marszałkowska, Warsaw").is_none());
    for invalid in ["NaN, 0", "91,0", "0,181"] {
        assert!(Location::coordinates(invalid).unwrap().is_err());
    }
    let mut board = JsonCanvas::parse(
        r#"{"nodes":[{"id":"map","type":"text","text":"","x":1,"y":1,"width":480,"height":320}]}"#,
    )
    .unwrap();
    let mut place = Location::coordinates("-33.87, 151.21").unwrap().unwrap();
    place.write(&mut board.nodes[0]);
    let pin = &mut board.nodes[0].properties.get_mut("castleElement").unwrap()["data"]["pins"][0];
    pin["extra"] = json!(42);
    pin["label"] = json!("Harbour");
    place.zoom = 12.25;
    place.write(&mut board.nodes[0]);
    assert_eq!(
        board.nodes[0].properties["castleElement"]["data"]["zoom"],
        12
    );
    let board = JsonCanvas::parse(&board.serialize().unwrap()).unwrap();
    let saved = Location::read(&board.nodes[0]).unwrap();
    assert_eq!(
        (saved.point.lat, saved.point.lon, saved.zoom),
        (-33.87, 151.21, 12.25)
    );
    let pin = &board.nodes[0].properties["castleElement"]["data"]["pins"][0];
    assert_eq!(pin["extra"], 42);
    assert_eq!(pin["label"], "Harbour");
    let mut node = board.nodes[0].clone();
    place.zoom_by(-0.25);
    place.write(&mut node);
    assert!(
        node.properties["castleElement"]["data"]
            .get("zoomFraction")
            .is_none()
    );
    assert_eq!(Location::read(&node).unwrap().zoom, 12.);
}

#[gpui::test]
fn map_placement_and_edit_are_independent_undo_steps(cx: &mut gpui::TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    let bounds = PlacementTool::Map.bounds((240., 160.), (240., 160.));
    cx.update(|window, cx| {
        app.update(cx, |this, cx| {
            this.place_canvas_tool(PlacementTool::Map, bounds, window, cx);
        })
    });
    cx.run_until_parked();
    for (index, query) in ["52.23, 21.01", "51.51, -0.12"].into_iter().enumerate() {
        cx.update(|window, cx| {
            app.update(cx, |this, cx| {
                if index == 1 {
                    let id = this
                        .canvas
                        .active
                        .as_ref()
                        .unwrap()
                        .selected_node()
                        .unwrap()
                        .id
                        .clone();
                    this.request_map(bounds, Some(id), window, cx);
                }
                let dialog = this
                    .canvas
                    .active
                    .as_ref()
                    .unwrap()
                    .card_dialog
                    .as_ref()
                    .unwrap();
                dialog
                    .input
                    .update(cx, |input, cx| input.set_text(query, cx));
                this.search_map(cx);
            });
            window.render_frame(cx);
            app.update(cx, |this, cx| {
                this.save_map(window, cx);
                let active = this.canvas.active.as_ref().unwrap();
                assert_eq!(active.document.data.nodes.len(), 3);
                assert_eq!(active.selected_text(), Some(query));
            })
        });
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
    }
    app.update(cx, |this, cx| {
        this.canvas_history_step(false, cx);
        assert_eq!(
            this.canvas.active.as_ref().unwrap().document.data.nodes[2].text("text"),
            Some("52.23, 21.01")
        );
        this.canvas_history_step(false, cx);
        assert_eq!(
            this.canvas
                .active
                .as_ref()
                .unwrap()
                .document
                .data
                .nodes
                .len(),
            2
        );
    });
}
