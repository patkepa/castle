use super::*;
use gpui::{ClipboardItem, Image, ImageFormat};

fn browser_image() -> ClipboardItem {
    let mut buffer = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(8, 4)
        .write_to(&mut buffer, image::ImageFormat::Tiff)
        .unwrap();
    let image = Image::from_bytes(ImageFormat::Tiff, buffer.into_inner());
    ClipboardItem {
        entries: vec![
            "https://example.test/garden.jpg".to_owned().into(),
            image.into(),
        ],
    }
}

#[gpui::test]
fn pasting_an_image_creates_a_selected_undoable_card_and_saves_it(cx: &mut TestAppContext) {
    let (app, cx, (_dir, session), _events) = task_canvas_window(cx);
    let client = session.client();
    let file = client.create_canvas("Garden".into()).unwrap();
    let path = file.file.relative_path.clone();
    app.update(cx, |view, cx| {
        view.canvas.active = Some(OpenCanvas::new(file, None, cx.focus_handle()));
        cx.notify();
    });
    cx.run_until_parked();
    let at = cx.debug_bounds("canvas-scroll").unwrap().center();
    cx.simulate_click(at, Modifiers::default());
    let is_empty = |cx: &gpui::VisualTestContext| {
        cx.read(|cx| {
            let board = app.read(cx).canvas.active.as_ref().unwrap();
            board.document.data.nodes.is_empty()
        })
    };
    let center = app.read_with(cx, |view, _| {
        view.canvas
            .active
            .as_ref()
            .unwrap()
            .canvas_world_point(None)
    });
    cx.write_to_clipboard(ClipboardItem::new_string(
        "https://example.test/garden.jpg".into(),
    ));
    cx.simulate_keystrokes("cmd-v");
    cx.run_until_parked();
    assert!(is_empty(cx));
    cx.write_to_clipboard(browser_image());
    cx.simulate_keystrokes("cmd-v");
    cx.run_until_parked();
    let pasted = app.read_with(cx, |view, _| {
        assert!(view.canvas.error.is_none(), "{:?}", view.canvas.error);
        let board = view.canvas.active.as_ref().unwrap();
        assert_eq!(board.document.data.nodes.len(), 1);
        let node = board.selected_node().unwrap();
        assert_eq!(node.kind, CanvasNodeKind::File);
        assert!((node.x as f64 + node.width as f64 / 2. - center.0).abs() <= 5.);
        assert!((node.y as f64 + node.height as f64 / 2. - center.1).abs() <= 5.);
        let asset = node.text("file").unwrap();
        assert!(asset.starts_with("assets/canvas/") && asset.ends_with(".png"));
        let root = view.library_state.snapshot().unwrap().library_root();
        assert_eq!(image::image_dimensions(root.join(asset)).unwrap(), (8, 4));
        board.document.data.clone()
    });
    cx.simulate_keystrokes("cmd-z");
    assert!(is_empty(cx));
    cx.simulate_keystrokes("shift-cmd-z");
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(client.open_canvas(path).unwrap().data, pasted);
}

#[gpui::test]
fn pasting_an_image_inside_a_text_card_edits_only_that_card(cx: &mut TestAppContext) {
    let (app, cx, _fixture, _events) = task_canvas_window(cx);
    let at = cx.debug_bounds("canvas-scroll").unwrap().center();
    cx.simulate_click(at, Modifiers::default());
    cx.simulate_keystrokes("t");
    cx.simulate_click(at, Modifiers::default());
    cx.simulate_input("Flowers");
    cx.write_to_clipboard(browser_image());
    cx.simulate_keystrokes("cmd-v");
    cx.run_until_parked();
    cx.read(|cx| {
        let board = app.read(cx).canvas.active.as_ref().unwrap();
        assert!(board.inline_text);
        assert_eq!(board.document.data.nodes.len(), 3);
        assert!(
            board
                .selected_text()
                .unwrap()
                .starts_with("Flowers![](/assets/")
        );
    });
}
