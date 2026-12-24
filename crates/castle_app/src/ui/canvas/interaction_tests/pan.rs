use super::*;

/// The cards selected, and where the corner of the view is on the board.
fn state(app: &Entity<CastleApp>, cx: &gpui::VisualTestContext) -> (Vec<String>, (f64, f64)) {
    cx.read(|cx| {
        let active = app.read(cx).canvas.active.as_ref().unwrap();
        let mut selected: Vec<_> = active.selected.iter().cloned().collect();
        selected.sort();
        (selected, (active.viewport.x, active.viewport.y))
    })
}

fn drag(cx: &mut gpui::VisualTestContext, from: gpui::Point<gpui::Pixels>, steps: &[(f32, f32)]) {
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    let mut to = from;
    for (x, y) in steps {
        to = from + point(px(*x), px(*y));
        cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    }
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
}

#[gpui::test]
fn dragging_the_board_keeps_the_selection_and_clicking_it_clears_it(cx: &mut TestAppContext) {
    let (app, cx, _fixture) = canvas_window(cx);
    let card = position(&app, cx, 100, 50);
    let empty = position(&app, cx, 250, 220);
    for (keys, selected) in [("", vec!["a"]), ("cmd-a", vec!["a", "b"])] {
        cx.simulate_click(card, Modifiers::default());
        cx.simulate_keystrokes(keys);
        let before = state(&app, cx);
        assert_eq!(before.0, selected);
        // A few pixels are enough, even when the pointer comes back.
        for steps in [&[(5., 0.)][..], &[(30., 20.), (0., 0.)]] {
            drag(cx, empty, steps);
            assert_eq!(state(&app, cx).0, selected, "kept after {steps:?}");
        }
        let after = state(&app, cx);
        assert_ne!(after.1, before.1, "the board moved");
        // An unsteady click is still a click, and leaves the board in place.
        drag(cx, empty, &[(1., 1.)]);
        assert_eq!(state(&app, cx), (vec![], after.1));
        app.update(cx, |app, cx| app.fit_canvas(false, cx));
        cx.run_until_parked();
    }
}

#[gpui::test]
fn dragging_across_an_image_keeps_the_selection_and_clicking_it_selects_it(
    cx: &mut TestAppContext,
) {
    let (app, cx, _fixture) = canvas_fixture(cx, true);
    app.update(cx, |app, cx| {
        let active = app.canvas.active.as_mut().unwrap();
        let node = &mut active.document.data.nodes[1];
        node.kind = CanvasNodeKind::File;
        node.set_text("file", "assets/images/atlas-open-studio.webp");
        active.change += 1;
        cx.notify();
    });
    cx.run_until_parked();
    let card = position(&app, cx, 100, 50);
    cx.simulate_click(card, Modifiers::default());
    let before = state(&app, cx);
    let image = position(&app, cx, 400, 50);
    drag(cx, image, &[(20., 0.), (40., 10.)]);
    let after = state(&app, cx);
    assert_eq!(after.0, ["a"]);
    assert_ne!(after.1, before.1, "the board moved");
    let image = position(&app, cx, 400, 50);
    let bounds = cx.debug_bounds("canvas-card-image").unwrap();
    cx.simulate_click(image, Modifiers::default());
    assert_eq!(state(&app, cx), (vec!["b".to_owned()], after.1));
    assert_eq!(cx.debug_bounds("canvas-card-image"), Some(bounds));
    drag(cx, image, &[(20., 0.)]);
    assert_eq!(state(&app, cx).0, ["b"]);
}
