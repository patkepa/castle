use super::*;
use crate::ui::canvas::{CanvasViewport, interaction_tests::canvas_window};
use gpui::{Entity, Modifiers, ScrollDelta, ScrollSource, TestAppContext, VisualTestContext};
use std::fs;

fn show_pdf(app: &Entity<CastleApp>, cx: &mut VisualTestContext) {
    app.update(cx, |this, cx| {
        let root = this.library_state.snapshot().unwrap().library_root();
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/canvas/field_notes.pdf"),
            root.join("assets/report.PDF"),
        )
        .unwrap();
        let board = this.canvas.active.as_mut().unwrap();
        board.initial_fit = false;
        board.viewport = CanvasViewport {
            x: -40.,
            y: -40.,
            zoom: 1.,
        };
        board.document.data.nodes.truncate(1);
        board.document.data.edges.clear();
        let card = &mut board.document.data.nodes[0];
        card.kind = CanvasNodeKind::File;
        card.width = 302;
        card.height = 208;
        card.set_text("file", "assets/report.PDF");
        cx.notify();
    });
    cx.run_until_parked();
}

fn scroll(cx: &mut VisualTestContext, delta: f32, alt: bool, source: ScrollSource) {
    let position = cx.debug_bounds("canvas-pdf-body").unwrap().center();
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
        modifiers: Modifiers {
            alt,
            ..Default::default()
        },
        source,
        ..Default::default()
    });
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let position = cx.debug_bounds(selector).unwrap().center();
    cx.simulate_click(position, Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn reads_the_entire_pdf_without_zooming_or_editing_the_board(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    show_pdf(&app, cx);
    let body = cx.debug_bounds("canvas-pdf-body").unwrap();
    let first = cx.debug_bounds("canvas-pdf-image-0").unwrap();
    assert_eq!(first.size, size(px(300.), px(450.)));
    assert_eq!(first.origin, body.origin);
    assert!(cx.debug_bounds("canvas-pdf-image-2").is_none());

    scroll(cx, -40., true, ScrollSource::Pointer);
    assert_eq!(
        cx.debug_bounds("canvas-pdf-image-0").unwrap().top(),
        first.top() - px(40.)
    );
    click(cx, "canvas-pdf-body");
    scroll(cx, -300., false, ScrollSource::Pointer);
    let second = cx.debug_bounds("canvas-pdf-image-1").unwrap();
    assert_eq!(second.size, size(px(300.), px(200.)));
    assert!(second.top() < body.bottom());
    assert!(second.top() > cx.debug_bounds("canvas-pdf-image-0").unwrap().bottom());

    scroll(cx, -2000., false, ScrollSource::Touch);
    scroll(cx, -50., false, ScrollSource::Pointer);
    let last = cx.debug_bounds("canvas-pdf-image-2").unwrap();
    assert_eq!(last.bottom(), body.bottom());
    assert_eq!(last.size, size(px(300.), px(300.)));
    assert!(cx.debug_bounds("canvas-pdf-image-0").is_none());

    click(cx, "pdf-previous");
    assert_eq!(
        cx.debug_bounds("canvas-pdf-image-1").unwrap().top(),
        body.top()
    );
    click(cx, "pdf-next");
    assert_eq!(
        cx.debug_bounds("canvas-pdf-image-2").unwrap().top(),
        body.top()
    );
    cx.simulate_keystrokes("home pagedown");
    assert_eq!(
        cx.debug_bounds("canvas-pdf-image-0").unwrap().top(),
        body.top() - px(162.)
    );
    cx.simulate_keystrokes("pageup");
    assert_eq!(
        cx.debug_bounds("canvas-pdf-image-0").unwrap().top(),
        body.top()
    );
    cx.simulate_keystrokes("end");
    assert_eq!(
        cx.debug_bounds("canvas-pdf-image-2").unwrap().bottom(),
        body.bottom()
    );
    cx.read(|cx| {
        let board = app.read(cx).canvas.active.as_ref().unwrap();
        assert_eq!(board.viewport.zoom, 1.);
        assert_eq!(board.change, 0);
        assert!(board.undo.is_empty());
    });
}

#[gpui::test]
fn scrollbar_moves_only_the_selected_pdf_and_wheel_on_the_header_zooms_the_board(
    cx: &mut TestAppContext,
) {
    let (app, cx, _dir) = canvas_window(cx);
    show_pdf(&app, cx);
    click(cx, "canvas-pdf-body");
    let body = cx.debug_bounds("canvas-pdf-body").unwrap();
    let grab = point(body.right() - px(5.), body.top() + px(12.));
    let end = point(grab.x, body.bottom() - px(4.));
    cx.simulate_mouse_down(grab, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(cx.debug_bounds("canvas-pdf-body").unwrap(), body);
    assert!(cx.debug_bounds("canvas-pdf-image-2").is_some());
    cx.simulate_event(ScrollEvent {
        position: point(body.center().x, body.top() - px(12.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-20.))),
        ..Default::default()
    });
    cx.read(|cx| {
        let board = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(board.viewport.zoom < 1.);
        assert_eq!(board.change, 0);
    });
}

#[gpui::test]
fn keeps_the_reading_position_across_zoom_and_culling_and_resets_it_on_replacement(
    cx: &mut TestAppContext,
) {
    let (app, cx, _dir) = canvas_window(cx);
    show_pdf(&app, cx);
    click(cx, "pdf-next");
    scroll(cx, -40., true, ScrollSource::Pointer);
    for x in [5000., -40.] {
        app.update(cx, |this, cx| {
            let board = this.canvas.active.as_mut().unwrap();
            board.viewport = CanvasViewport {
                x,
                y: -40.,
                zoom: 0.5,
            };
            cx.notify();
        });
        cx.run_until_parked();
    }
    let body = cx.debug_bounds("canvas-pdf-body").unwrap();
    assert_eq!(
        cx.debug_bounds("canvas-pdf-image-1").unwrap().top(),
        body.top() - px(20.)
    );

    app.update(cx, |this, cx| {
        let board = this.canvas.active.as_mut().unwrap();
        board.document.data.nodes[0].set_text("file", "../not-in-library.pdf");
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("canvas-pdf-status").is_some());
    assert!(cx.debug_bounds("canvas-pdf-image-1").is_none());
    cx.read(|cx| {
        let board = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(board.pdf_reading(&board.document.data.nodes[0]).is_none());
    });
}

#[gpui::test]
fn ink_on_a_pdf_follows_the_page_while_scrolling(cx: &mut TestAppContext) {
    let (app, cx, _dir) = canvas_window(cx);
    show_pdf(&app, cx);
    click(cx, "canvas-pen");
    let start = cx.debug_bounds("canvas-pdf-body").unwrap().center();
    let end = start + point(px(50.), px(0.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    let has_ink = |cx: &VisualTestContext| {
        cx.read(|cx| {
            let board = app.read(cx).canvas.active.as_ref().unwrap();
            board.document.data.nodes[0]
                .properties
                .contains_key("castleDrawings")
        })
    };
    assert!(has_ink(cx));
    scroll(cx, -50., true, ScrollSource::Pointer);
    click(cx, "canvas-eraser");
    cx.simulate_click(start, Modifiers::default());
    assert!(has_ink(cx));
    cx.simulate_click(start - point(px(0.), px(50.)), Modifiers::default());
    assert!(!has_ink(cx));
}
