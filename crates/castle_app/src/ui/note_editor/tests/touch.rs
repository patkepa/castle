//! Raw GPUI touch sequences and the range queries used by UIKit.

use super::{
    FormFactor, draw,
    header::press,
    input::{find, open, place, point_at, shown, written},
    open_in_layout, open_sized,
};
use gpui::{
    Bounds, EntityInputHandler, Focusable, Pixels, Point, TestAppContext, TouchEvent, TouchId,
    TouchPhase, VisualTestContext, point, px, size,
};
use std::time::Duration;

fn finger(phase: TouchPhase, position: Point<Pixels>, cx: &mut VisualTestContext) {
    cx.simulate_event(TouchEvent {
        id: TouchId(1),
        position,
        phase,
        ..Default::default()
    });
    draw(cx);
}

fn tap(at: Point<Pixels>, cx: &mut VisualTestContext) {
    finger(TouchPhase::Started, at, cx);
    finger(TouchPhase::Ended, at, cx);
}

fn hold(at: Point<Pixels>, cx: &mut VisualTestContext) {
    finger(TouchPhase::Started, at, cx);
    cx.executor().advance_clock(Duration::from_millis(560));
    cx.run_until_parked();
    draw(cx);
}

fn visible_height(height: f32, cx: &mut VisualTestContext) {
    let (window, width) =
        cx.update(|window, _| (window.window_handle(), window.viewport_size().width));
    cx.simulate_window_visual_viewport_change(
        window,
        Bounds::new(Point::default(), size(width, px(height))),
    );
    draw(cx);
    draw(cx);
}

#[gpui::test]
fn pulling_a_note_past_its_start_moves_the_text_then_settles_without_editing(
    cx: &mut TestAppContext,
) {
    let source = format!("First paragraph here.\n\n{}", "More text.\n\n".repeat(90));
    let (editor, cx) = open_sized(&source, 390., 600., cx);
    cx.update(|window, cx| {
        window.blur(cx);
        cx.set_reduce_motion(false);
    });
    let at = point(px(140.), px(240.));
    let pulled = at + point(px(0.), px(100.));
    let rest = point_at(&editor, "irst", cx);
    finger(TouchPhase::Started, at, cx);
    finger(TouchPhase::Moved, pulled, cx);
    let moved = point_at(&editor, "irst", cx);
    assert!(moved.y > rest.y && moved.y < rest.y + px(100.));
    finger(TouchPhase::Ended, pulled, cx);
    crate::ui::motion::advance_frame(cx, 100);
    let returning = point_at(&editor, "irst", cx);
    assert!(returning.y > rest.y && returning.y < moved.y);
    crate::ui::motion::advance_frame(cx, 800);
    assert_eq!(point_at(&editor, "irst", cx), rest);
    assert_eq!(written(&editor, cx), source);
    cx.update(|window, cx| assert!(!editor.focus_handle(cx).is_focused(window)));
}

#[gpui::test]
fn a_long_note_stretches_past_its_last_row_before_all_rows_are_measured(cx: &mut TestAppContext) {
    let source = format!("{}Last paragraph.", "More text.\n\n".repeat(200));
    let (editor, cx) = open_sized(&source, 390., 600., cx);
    cx.update(|window, cx| {
        window.blur(cx);
        cx.set_reduce_motion(true);
    });
    editor.update(cx, |editor, cx| {
        editor.list.scroll_to_end();
        cx.notify();
    });
    draw(cx);
    let rest = point_at(&editor, "ast", cx);
    let at = point(px(140.), px(354.));
    let pulled = at - point(px(0.), px(80.));
    finger(TouchPhase::Started, at, cx);
    finger(TouchPhase::Moved, pulled, cx);
    let moved = point_at(&editor, "ast", cx);
    assert!(moved.y < rest.y && moved.y > rest.y - px(80.));
    finger(TouchPhase::Cancelled, pulled, cx);
    assert_eq!(point_at(&editor, "ast", cx), rest);
}

#[gpui::test]
fn a_pan_scrolls_without_starting_an_edit(cx: &mut TestAppContext) {
    let source = "First paragraph here.\n\n".repeat(90);
    let (editor, cx) = open_sized(&source, 390., 600., cx);
    cx.update(|window, cx| window.blur(cx));
    let at = point(px(140.), px(354.));
    finger(TouchPhase::Started, at, cx);
    finger(TouchPhase::Moved, at - point(px(0.), px(110.)), cx);
    finger(TouchPhase::Ended, at - point(px(0.), px(180.)), cx);
    cx.update(|window, cx| {
        assert!(!editor.focus_handle(cx).is_focused(window));
        assert!(editor.read(cx).list.logical_scroll_top().item_ix > 0);
    });
    assert_eq!(written(&editor, cx), source);
}

#[gpui::test]
fn double_tap_selects_a_word_and_handles_extend_and_reverse_it(cx: &mut TestAppContext) {
    let (editor, cx) = open_sized("A small garden here.\n\nMore text.", 390., 600., cx);
    let at = point_at(&editor, "arden", cx);
    tap(at, cx);
    assert_eq!(shown(&editor, cx), "A small g|arden here.");
    tap(at, cx);
    assert_eq!(shown(&editor, cx), "A small ^garden| here.");
    let (handle, start) = editor.read_with(cx, |view, _| {
        let head = view.state.selection().head;
        let geometry = view.geometry_of(head).unwrap();
        let base = geometry.position_for_index(head.offset);
        let height = geometry.line_height();
        (
            base + point(px(0.), (height + geometry.caret_height()) / 2. + px(3.)),
            base + point(px(0.), height / 2.),
        )
    });
    let second = point_at(&editor, "text.", cx) + (handle - start);
    let first = point_at(&editor, "small", cx) + (handle - start);
    finger(TouchPhase::Started, handle, cx);
    finger(TouchPhase::Moved, second, cx);
    assert_eq!(shown(&editor, cx), "^… More |text.");
    finger(TouchPhase::Moved, first, cx);
    finger(TouchPhase::Ended, first, cx);
    assert_eq!(shown(&editor, cx), "A |small ^garden here.");
    assert_eq!(written(&editor, cx), "A small garden here.\n\nMore text.");
}

#[gpui::test]
fn holding_and_sliding_moves_one_caret(cx: &mut TestAppContext) {
    let (editor, cx) = open_sized("First line\n\nSecond line", 390., 600., cx);
    let a = point_at(&editor, "irst", cx);
    let b = point_at(&editor, "ond", cx);
    hold(a, cx);
    assert_eq!(shown(&editor, cx), "F|irst line");
    finger(TouchPhase::Moved, b, cx);
    finger(TouchPhase::Ended, b, cx);
    assert_eq!(shown(&editor, cx), "Sec|ond line");
    cx.simulate_input("x");
    assert_eq!(written(&editor, cx).trim(), "First line\n\nSecxond line");
}

#[gpui::test]
fn holding_a_link_offers_edit_without_following_it_or_focusing_text(cx: &mut TestAppContext) {
    let (library, cx) = open_in_layout(
        "notes/walk.md",
        "notes/walk",
        "# Walk\n\nVisit [[Harbor]]",
        FormFactor::Tablet,
        cx,
    );
    let editor = library.editor(cx);
    let link = point_at(&editor, "\u{fffc}", cx);
    hold(link, cx);
    finger(TouchPhase::Ended, link, cx);
    cx.update(|window, cx| assert!(!editor.focus_handle(cx).is_focused(window)));
    press("note-edit-link", cx);
    assert!(cx.debug_bounds("note-link-form").is_some());
    assert_eq!(library.editor(cx), editor);
}

#[gpui::test]
fn cancelling_a_hold_dismisses_the_link_preview(cx: &mut TestAppContext) {
    let (library, cx) = open_in_layout(
        "notes/walk.md",
        "notes/walk",
        "# Walk\n\nVisit [[Harbor]]",
        FormFactor::Tablet,
        cx,
    );
    let editor = library.editor(cx);
    let link = point_at(&editor, "\u{fffc}", cx);
    hold(link, cx);
    assert!(cx.debug_bounds("note-link-preview").is_some());
    finger(TouchPhase::Cancelled, link, cx);
    assert!(cx.debug_bounds("note-link-preview").is_none());
    cx.update(|window, cx| assert!(!editor.focus_handle(cx).is_focused(window)));
    assert_eq!(library.editor(cx), editor);
}

#[gpui::test]
fn shrinking_the_page_for_the_keyboard_reveals_the_caret(cx: &mut TestAppContext) {
    let source = (0..60).map(|i| format!("Line {i}\n\n")).collect::<String>();
    let (editor, cx) = open_sized(&source, 390., 800., cx);
    let at = point_at(&editor, "Line 12", cx);
    assert!(at.y > px(220.));
    tap(at, cx);
    cx.simulate_resize(size(px(390.), px(220.)));
    for _ in 0..5 {
        draw(cx);
    }
    assert_eq!(shown(&editor, cx), "|Line 12");
    editor.read_with(cx, |view, _| {
        let head = view.state.selection().head;
        let geometry = view.geometry_of(head).unwrap();
        let top = geometry.position_for_index(head.offset).y;
        assert!(top >= px(0.) && top + geometry.line_height() <= px(221.));
    });
}

#[gpui::test]
fn a_touch_link_tap_does_not_focus_the_body(cx: &mut TestAppContext) {
    let (editor, cx) = open_sized("Visit [[Harbor]].", 390., 600., cx);
    cx.update(|window, cx| window.blur(cx));
    let link = point_at(&editor, "\u{fffc}", cx);
    tap(link, cx);
    cx.update(|window, cx| assert!(!editor.focus_handle(cx).is_focused(window)));
}

#[gpui::test]
fn native_input_reports_utf16_selections_and_wrapped_lines(cx: &mut TestAppContext) {
    let source = "A 🪴 pot in the garden. ".repeat(10);
    let (editor, cx) = open_sized(&source, 280., 620., cx);
    let at = point_at(&editor, "pot", cx);
    tap(at, cx);
    cx.update(|window, cx| {
        editor.update(cx, |view, cx| {
            let len = source.trim_end().encode_utf16().count();
            assert_eq!(view.text_length_utf16(window, cx), Some(len));
            view.set_selected_text_range(2..4, window, cx);
            assert_eq!(
                view.selected_text_range(false, window, cx).unwrap().range,
                2..4
            );
            assert_eq!(
                view.text_for_range(2..4, &mut None, window, cx).as_deref(),
                Some("🪴")
            );
            let rects = view.selection_bounds_for_range(0..len, Bounds::default(), window, cx);
            assert!(rects.len() >= 2 && rects.windows(2).all(|pair| pair[0].top() < pair[1].top()));
            view.replace_text_in_range(None, "clay", window, cx);
        });
    });
    assert!(shown(&editor, cx).starts_with("A clay| pot"));
}

#[gpui::test]
fn native_return_and_backspace_cross_the_block_boundary(cx: &mut TestAppContext) {
    let (editor, cx) = open_sized("First item", 390., 600., cx);
    let at = point_at(&editor, "item", cx);
    tap(at, cx);
    cx.update(|window, cx| {
        editor.update(cx, |view, cx| {
            view.replace_text_in_range(None, "\n", window, cx);
            assert_eq!(view.text_length_utf16(window, cx), Some(5));
            assert_eq!(
                view.text_for_range(0..5, &mut None, window, cx).as_deref(),
                Some("\nitem")
            );
            assert_eq!(
                view.selected_text_range(false, window, cx).unwrap().range,
                1..1
            );
            view.replace_text_in_range(Some(0..1), "", window, cx);
        });
    });
    // Enter trims a trailing space. Backspace joins the two remaining
    // pieces, and undoing both steps restores that space as well.
    assert_eq!(shown(&editor, cx), "First|item");
    cx.simulate_keystrokes("cmd-z cmd-z");
    assert_eq!(written(&editor, cx), "First item");
}

#[gpui::test]
fn native_backspace_preserves_the_full_selection_until_deletion(cx: &mut TestAppContext) {
    let source = "sunset\n\nwater";
    let (editor, cx) = open(source, cx);
    let at = point_at(&editor, "water", cx);
    tap(at, cx);
    cx.update(|window, cx| {
        editor.update(cx, |view, cx| {
            let anchor = find(view, "set");
            let head = find(view, "water");
            view.state
                .select(castle_runtime::Selection { anchor, head });
            let projection = view.selected_text_range(false, window, cx).unwrap().range;
            assert_eq!(projection, 1..1);
            view.set_selected_text_range(projection, window, cx);
            assert_eq!(view.state.selection().anchor, anchor);
            view.replace_text_in_range(Some(0..1), "", window, cx);
        });
    });
    assert_eq!(shown(&editor, cx), "sun|water");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(written(&editor, cx), source);
}

#[gpui::test]
fn marked_input_after_an_emoji_respects_the_native_paragraph_boundary(cx: &mut TestAppContext) {
    let (editor, cx) = open("First\n\n🪴!", cx);
    let at = point_at(&editor, "!", cx);
    tap(at, cx);
    cx.update(|window, cx| {
        editor.update(cx, |view, cx| {
            view.replace_and_mark_text_in_range(None, "にほん", Some(3..3), window, cx);
            assert_eq!(view.marked_text_range(window, cx), Some(3..6));
            view.set_selected_text_range(4..4, window, cx);
            assert_eq!(
                view.selected_text_range(false, window, cx).unwrap().range,
                4..4
            );
            assert_eq!(view.marked_text_range(window, cx), Some(3..6));
            view.replace_text_in_range(None, "日本", window, cx);
            assert_eq!(view.marked_text_range(window, cx), None);
        });
    });
    assert_eq!(shown(&editor, cx), "🪴日本|!");
    assert_eq!(written(&editor, cx).trim(), "First\n\n🪴日本!");
}

#[gpui::test]
fn filtering_the_insert_menu_keeps_the_caret_clear_at_phone_width(cx: &mut TestAppContext) {
    let (editor, cx) = open_sized("Start here", 320., 700., cx);
    let at = point_at(&editor, "here", cx);
    tap(at, cx);
    visible_height(360., cx);
    press("note-key-Insert", cx);
    let panel = cx.debug_bounds("note-commands").unwrap();
    assert!(
        panel.left() >= px(0.) && panel.right() <= px(320.),
        "{panel:?}"
    );
    assert!(panel.top() > at.y || panel.bottom() < at.y, "{panel:?}");
    cx.simulate_input("check");
    draw(cx);
    assert!(cx.debug_bounds("note-commands").is_some());
    cx.update(|window, cx| {
        editor.update(cx, |view, cx| {
            view.replace_text_in_range(None, "\n", window, cx)
        });
    });
    assert_eq!(written(&editor, cx).trim(), "- [ ] Start here");
}

#[gpui::test]
fn keyboard_backing_extends_below_the_buttons_at_phone_and_tablet_widths(cx: &mut TestAppContext) {
    let (_editor, cx) = open("Harbor", cx);
    for width in [390., 1024.] {
        cx.simulate_resize(size(px(width), px(600.)));
        visible_height(320., cx);
        let bar = cx.debug_bounds("note-keyboard-bar").unwrap();
        let backing = cx.debug_bounds("note-keyboard-backing").unwrap();
        let hide = cx.debug_bounds("note-key-Hide keyboard").unwrap();
        assert_eq!(backing.size.width, bar.size.width);
        assert!(backing.top() > bar.top());
        let underlay = cx.debug_bounds("note-keyboard-underlay").unwrap();
        assert_eq!(underlay.top(), backing.bottom());
        assert_eq!(underlay.top(), bar.bottom());
        assert_eq!(underlay.size.width, bar.size.width);
        assert_eq!(hide.size.height, px(44.));
        assert_eq!(hide.bottom(), bar.bottom());
    }
}

#[gpui::test]
fn keyboard_controls_format_undo_and_hide_with_the_keyboard(cx: &mut TestAppContext) {
    let (editor, cx) = open("Harbor", cx);
    place(&editor, "|Harbor|", cx);
    visible_height(556., cx);
    assert!(cx.debug_bounds("note-keyboard-bar").is_none());
    visible_height(320., cx);
    press("note-key-Format text", cx);
    press("note-key-Bold", cx);
    assert_eq!(written(&editor, cx).trim(), "**Harbor**");
    press("note-key-Format text", cx);
    press("note-key-Undo", cx);
    assert_eq!(written(&editor, cx), "Harbor");
    press("note-key-Checklist", cx);
    assert_eq!(written(&editor, cx).trim(), "- [ ] Harbor");
    press("note-key-Insert", cx);
    let panel = cx.debug_bounds("note-commands").unwrap();
    assert!(
        panel.top() >= px(0.) && panel.bottom() <= px(320. - 44.),
        "{panel:?}"
    );
    press("note-key-Hide keyboard", cx);
    visible_height(600., cx);
    assert!(cx.debug_bounds("note-keyboard-bar").is_none());
    assert!(cx.debug_bounds("note-commands").is_none());
    cx.update(|window, cx| assert!(editor.focus_handle(cx).is_focused(window)));
}
