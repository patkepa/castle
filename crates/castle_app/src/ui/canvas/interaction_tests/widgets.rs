use super::*;
use gpui_kit::test::TestWindowExt;
use serde_json::json;

fn pick(app: &Entity<CastleApp>, cx: &mut gpui::VisualTestContext, query: &str) {
    cx.simulate_click(position(app, cx, 220, 150), Modifiers::default());
    cx.simulate_keystrokes("a");
    cx.simulate_input(query);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(active.picker.is_none());
        assert!(active.live.is_some());
        assert_eq!(active.undo.len(), 1);
    });
}

#[gpui::test]
fn active_map_owns_gestures_and_pin_edits_share_the_board_history(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    pick(&app, cx, "map");
    let (x, y) = cx.read(|cx| {
        let node = app
            .read(cx)
            .canvas
            .active
            .as_ref()
            .unwrap()
            .selected_node()
            .unwrap();
        (node.x + node.width / 2, node.y + node.height / 2)
    });
    let center = position(&app, cx, x, y);
    let (zoom, before) = cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(a.live_widget_at(center, cx));
        (a.viewport.zoom, a.change)
    });
    let wheel = |cx: &mut gpui::VisualTestContext| {
        cx.simulate_event(gpui::ScrollEvent {
            position: center,
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-35.))),
            ..Default::default()
        })
    };
    wheel(cx);
    for (phase, delta) in [
        (gpui::TouchPhase::Started, 0.),
        (gpui::TouchPhase::Moved, 0.5),
        (gpui::TouchPhase::Ended, 0.),
    ] {
        cx.simulate_event(gpui::PinchEvent {
            position: center,
            phase,
            delta,
            ..Default::default()
        });
    }
    cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
    let end = center + point(px(20.), px(10.));
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!((a.viewport.zoom, a.change), (zoom, before));
        assert!(a.drag.is_none());
    });
    cx.update(|w, cx| w.click("map-place", cx));
    cx.simulate_click(center, Modifiers::default());
    cx.run_until_parked();
    cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        let card = a.selected_node().unwrap();
        assert_eq!(
            card.element().unwrap().unwrap().data["pins"][0]["label"],
            "Pin 1"
        );
        assert!(elements::resolve(card, None).matches(card, "pin 1"));
        assert_eq!(a.undo.len(), 2);
    });
    cx.simulate_keystrokes("escape");
    wheel(cx);
    cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(a.live.is_none());
        assert!(a.selected.is_empty() && a.value.is_none());
        assert!(a.viewport.zoom < zoom);
    });
    cx.simulate_keystrokes("cmd-z");
    cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(
            a.document
                .data
                .nodes
                .last()
                .unwrap()
                .element()
                .unwrap()
                .unwrap()
                .data["pins"],
            json!([])
        );
    });
}

#[gpui::test]
fn tally_buttons_edit_only_the_active_copy_and_undo_cleanly(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    pick(&app, cx, "tally");
    cx.update(|w, cx| w.click(("widget-button", 1usize), cx));
    cx.simulate_keystrokes("backspace");
    let (x, y) = cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        let card = a.selected_node().unwrap();
        assert_eq!(card.element().unwrap().unwrap().data["count"], 1);
        assert_eq!(a.undo.len(), 2);
        (card.x + card.width / 2, card.y + card.height / 2)
    });
    cx.simulate_keystrokes("escape");
    cx.simulate_click(position(&app, cx, x, y), Modifiers::default());
    cx.simulate_keystrokes("cmd-d");
    let copy = cx.read(|cx| {
        app.read(cx)
            .canvas
            .active
            .as_ref()
            .unwrap()
            .selected_node()
            .unwrap()
            .id
            .clone()
    });
    cx.update(|w, cx| app.update(cx, |this, cx| this.start_widget(&copy, w, cx)));
    cx.update(|w, cx| {
        w.render_frame(cx);
        w.click(("widget-button", 1usize), cx)
    });
    let counts = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| {
            app.read(cx)
                .canvas
                .active
                .as_ref()
                .unwrap()
                .document
                .data
                .nodes
                .iter()
                .filter_map(|n| n.element().unwrap().and_then(|e| e.data["count"].as_i64()))
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(counts(cx), vec![1, 2]);
    cx.simulate_keystrokes("escape cmd-z");
    assert_eq!(counts(cx), vec![1, 1]);
}

#[gpui::test]
fn unknown_widgets_keep_their_payload_without_entering_the_text_editor(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    cx.update(|w, cx| {
        app.update(cx, |this, cx| {
            let a = this.canvas.active.as_mut().unwrap();
            a.document.data.nodes[0]
                .attach_element("publisher.unknown", 42, json!({"key":["a"]}))
                .unwrap();
            this.activate_canvas_card("a", w, cx);
            let a = this.canvas.active.as_ref().unwrap();
            assert!(!a.inline_text && a.value.is_none() && a.live.is_none());
            this.duplicate_canvas_selection(cx);
            let a = this.canvas.active.as_ref().unwrap();
            let copy = a.selected_node().unwrap();
            assert_eq!(copy.properties, a.document.data.nodes[0].properties);
            assert_ne!(copy.id, "a");
            assert!(matches!(
                elements::resolve(copy, None),
                elements::Resolved::Unavailable(_)
            ));
            assert_eq!(
                JsonCanvas::parse(&a.document.data.serialize().unwrap()).unwrap(),
                a.document.data
            );
        })
    });
}

#[gpui::test]
fn task_and_media_tools_are_available_by_shortcut(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    cx.simulate_click(position(&app, cx, 75, 30), Modifiers::default());
    for (key, tool) in [("k", PlacementTool::Task), ("m", PlacementTool::Media)] {
        cx.simulate_keystrokes(key);
        cx.read(|cx| {
            assert_eq!(
                app.read(cx).canvas.active.as_ref().unwrap().tool,
                Some(tool)
            )
        });
    }
}

#[gpui::test]
fn a_widget_and_its_wire_are_inserted_atomically(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    cx.simulate_click(position(&app, cx, 70, 50), Modifiers::default());
    let port = ports::approach(&app, cx, "a", Side::Right);
    let empty = position(&app, cx, 225, -45);
    cx.simulate_mouse_down(port, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(empty, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(empty, MouseButton::Left, Modifiers::default());
    cx.update(|w, cx| w.click("canvas-connected-element", cx));
    cx.run_until_parked();
    cx.simulate_input("map");
    cx.simulate_keystrokes("enter");
    cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(a.document.data.edges.len(), 2);
        let edge = &a.document.data.edges[1];
        assert_eq!(edge.from_node, "a");
        assert_eq!(edge.to_node, a.selected_node().unwrap().id);
        assert_eq!(a.undo.len(), 1);
    });
    app.update(cx, |this, cx| this.canvas_history_step(false, cx));
    cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(
            (a.document.data.nodes.len(), a.document.data.edges.len()),
            (2, 1)
        );
        assert!(a.live.is_none());
    });
}

#[gpui::test]
fn invalid_pin_drafts_block_saves_and_can_be_reverted(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    pick(&app, cx, "map");
    cx.update(|w, cx| w.click("map-enter", cx));
    cx.run_until_parked();
    cx.read(|cx| {
        assert!(
            app.read(cx).canvas.active.as_ref().unwrap().form.is_some(),
            "Coordinates opens the form"
        )
    });
    cx.simulate_input("Market");
    cx.simulate_keystrokes("enter");
    cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(a.form.is_some() && a.has_draft(cx));
        assert_eq!(a.undo.len(), 1);
    });
    app.update(cx, |this, cx| assert!(!this.apply_canvas_value(cx)));
    cx.simulate_keystrokes("escape");
    cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(!a.has_draft(cx));
        assert!(a.live.is_some());
        assert_eq!(a.undo.len(), 1);
    });
}

#[gpui::test]
fn passive_maps_are_searchable_without_becoming_live(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    app.update(cx, |this, cx| {
        let a = this.canvas.active.as_mut().unwrap();
        for index in 0..100 {
            let mut n = a.document.data.nodes[0].clone();
            n.id = format!("map-{index}");
            n.x = (index % 10) * 480;
            n.y = (index / 10) * 320;
            let pin = json!({
                "id": "p", "label": format!("Site {index}"),
                "latitude": 52.0, "longitude": 21.0
            });
            n.attach_element("castle.map", 1, json!({"pins": [pin]}))
                .unwrap();
            a.document.data.nodes.push(n);
        }
        this.change_canvas(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| app.update(cx, |this, cx| this.open_canvas_find(window, cx)));
    cx.simulate_input("site 99");
    cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(a.selected_node().unwrap().id, "map-99");
        assert!(a.live.is_none());
        assert_eq!(a.change, 1);
    });
}

#[gpui::test]
fn panning_a_live_map_offscreen_releases_it_without_editing(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    pick(&app, cx, "map");
    app.update(cx, |this, cx| {
        let a = this.canvas.active.as_mut().unwrap();
        a.initial_fit = false;
        a.viewport.x += 100000.;
        assert!(!a.visible_rect(a.rect_for(a.selected_node().unwrap())));
        cx.notify();
    });
    cx.update(|window, cx| window.render_frame(cx));
    cx.run_until_parked();
    cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(a.live.is_none());
        assert_eq!(a.undo.len(), 1);
    });
}

#[gpui::test]
fn keyboard_coordinates_can_be_edited_and_removed_from_the_pin_list(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    pick(&app, cx, "map");
    cx.update(|w, cx| w.click("map-enter", cx));
    cx.run_until_parked();
    cx.simulate_input("Market");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("52.25");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("21.01");
    cx.simulate_keystrokes("enter");
    let pins = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| {
            let a = app.read(cx).canvas.active.as_ref().unwrap();
            assert!(a.form.is_none());
            a.selected_node().unwrap().element().unwrap().unwrap().data["pins"].clone()
        })
    };
    assert_eq!(
        pins(cx),
        json!([{
            "id":"p1", "label":"Market", "latitude":52.25, "longitude":21.01
        }])
    );
    cx.update(|w, cx| {
        w.render_frame(cx);
        w.click("map-list", cx);
        w.render_frame(cx);
        w.click(("edit-pin", 0usize), cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("Park");
    cx.simulate_keystrokes("enter");
    assert_eq!(pins(cx)[0]["label"], "Park");
    cx.update(|w, cx| {
        w.render_frame(cx);
        w.click(("remove-pin", 0usize), cx);
    });
    assert_eq!(pins(cx), json!([]));
    cx.read(|cx| assert_eq!(app.read(cx).canvas.active.as_ref().unwrap().undo.len(), 4));
}

#[gpui::test]
fn model_body_drag_cancels_or_commits_one_step_and_footer_moves_the_card(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    app.update(cx, |this, cx| {
        let a = this.canvas.active.as_mut().unwrap();
        let card = &mut a.document.data.nodes[0];
        card.kind = CanvasNodeKind::File;
        card.properties.clear();
        card.set_text("file", "assets/house.glb");
        this.change_canvas(cx);
    });
    let start = position(&app, cx, 90, 40);
    let end = start + point(px(44.), px(16.));
    let drag = |cx: &mut gpui::VisualTestContext| {
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    };
    drag(cx);
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(a.undo.is_empty());
        assert!(!a.document.data.nodes[0].properties.contains_key("castle3d"));
    });
    drag(cx);
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(a.undo.len(), 1);
        assert!(a.document.data.nodes[0].properties.contains_key("castle3d"));
    });
    let footer = position(&app, cx, 36, 110);
    let dest = footer + point(px(48.), px(12.));
    cx.simulate_mouse_down(footer, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(dest, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(dest, MouseButton::Left, Modifiers::default());
    cx.read(|cx| {
        let a = app.read(cx).canvas.active.as_ref().unwrap();
        assert_ne!(a.document.data.nodes[0].x, 0);
        assert_eq!(a.undo.len(), 2);
    });
}

#[gpui::test]
fn unavailable_widgets_keep_metadata_and_block_content_edits(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    cx.update(|w, cx| {
        app.update(cx, |this, cx| {
            let a = this.canvas.active.as_mut().unwrap();
            let card = &mut a.document.data.nodes[0];
            for raw in [
                json!(false),
                json!({"kind":"castle.map","version":2,"data":{"pins":[]}}),
                json!({"kind":"castle.map","version":1,"data":{"pins":[{"id":"p"}]}}),
                json!({"kind":"atlas.field-tally","version":1,"data":{"count":-1}}),
            ] {
                card.properties.insert("castleElement".into(), raw.clone());
                assert!(matches!(
                    elements::resolve(card, None),
                    elements::Resolved::Unavailable(_)
                ));
                assert_eq!(card.properties["castleElement"], raw);
            }
            this.start_widget("a", w, cx);
            let a = this.canvas.active.as_ref().unwrap();
            assert!(a.live.is_none() && a.value.is_none() && a.undo.is_empty());
        })
    });
}

#[gpui::test]
fn oversized_widget_edits_leave_history_and_data_intact(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    pick(&app, cx, "map");
    app.update(cx, |this, cx| {
        let a = this.canvas.active.as_ref().unwrap();
        let mut candidate = a.selected_node().unwrap().clone();
        let original = candidate.clone();
        candidate.set_text("text", "z".repeat(8 * 1024 * 1024));
        assert!(this.commit_card(candidate, cx).is_err());
        let a = this.canvas.active.as_ref().unwrap();
        assert_eq!(a.selected_node().unwrap(), &original);
        assert_eq!(a.undo.len(), 1);
        assert_eq!(a.change, 1);
    });
}

#[gpui::test]
fn dragging_a_pin_is_a_single_edit_and_escape_cancels_the_preview(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    pick(&app, cx, "map");
    cx.update(|w, cx| w.click("map-place", cx));
    let center = cx.debug_bounds("map-surface").unwrap().center();
    cx.simulate_click(center, Modifiers::default());
    cx.run_until_parked();
    let pin = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| {
            let a = app.read(cx).canvas.active.as_ref().unwrap();
            let node = a.document.data.nodes.last().unwrap();
            (
                a.undo.len(),
                node.element().unwrap().unwrap().data["pins"][0].clone(),
            )
        })
    };
    let original = pin(cx);
    assert_eq!(original.0, 2);
    let dest = center + point(px(48.), px(12.));
    let drag = |cx: &mut gpui::VisualTestContext| {
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(dest, MouseButton::Left, Modifiers::default());
        assert_eq!(pin(cx), original);
    };
    drag(cx);
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(dest, MouseButton::Left, Modifiers::default());
    assert_eq!(pin(cx), original);
    cx.update(|window, cx| {
        app.update(cx, |this, cx| {
            let active = this.canvas.active.as_ref().unwrap();
            assert!(active.live.is_none() && active.selected.is_empty());
            let id = active.document.data.nodes.last().unwrap().id.clone();
            this.start_widget(&id, window, cx);
        });
    });
    cx.run_until_parked();
    drag(cx);
    cx.simulate_mouse_up(dest, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let moved = pin(cx);
    assert_eq!(moved.0, 3);
    assert_eq!(moved.1["id"], original.1["id"]);
    assert_ne!(moved.1["longitude"], original.1["longitude"]);
    app.update(cx, |this, cx| this.canvas_history_step(false, cx));
    assert_eq!(pin(cx), original);
    app.update(cx, |this, cx| this.canvas_history_step(true, cx));
    assert_eq!(pin(cx), moved);
}
