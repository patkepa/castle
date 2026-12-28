//! Keyboard, mouse and input methods.

use castle_runtime::{Position, Selection};
use gpui::{
    ClipboardItem, Entity, EntityInputHandler, Focusable, Modifiers, MouseButton, MouseDownEvent,
    MouseUpEvent, Pixels, Point, TestAppContext, VisualTestContext, point, px,
};
use gpui_kit::base::text::editor_host::Caret;

use super::{NoteEditor, draw, leaf_key, open_in_app, open_sized};
use crate::route::Route;

/// Opens a note 400 px wide, with the keyboard in it.
pub(super) fn open<'a>(
    markdown: &str,
    cx: &'a mut TestAppContext,
) -> (Entity<NoteEditor>, &'a mut VisualTestContext) {
    let (editor, cx) = open_sized(markdown, 480., 600., cx);
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&editor.focus_handle(cx), cx);
    });
    draw(cx);
    (editor, cx)
}

/// Every place where a text contains `part`, and its start.
pub(super) fn find(editor: &NoteEditor, part: &str) -> Position {
    let blocks = editor.state.document().blocks();
    let found = blocks.iter().find_map(|block| {
        block.leaves().find_map(|(cell, text)| {
            Some(Position {
                block: block.id(),
                cell,
                offset: text.find(part)?,
            })
        })
    });
    found.unwrap_or_else(|| panic!("{part:?} is not in the note"))
}

/// Puts the caret where `|` stands in `text`, or selects between two of them.
pub(super) fn place(editor: &Entity<NoteEditor>, text: &str, cx: &mut VisualTestContext) {
    editor.update(cx, |editor, cx| {
        let start = find(editor, &text.replace('|', ""));
        let mut carets = text
            .match_indices('|')
            .enumerate()
            .map(|(nth, (at, _))| Position {
                offset: start.offset + at - nth,
                ..start
            });
        let anchor = carets.next().expect("a caret");
        let head = carets.next().unwrap_or(anchor);
        editor.state.select(Selection { anchor, head });
        editor.goal_x = None;
        cx.notify();
    });
    draw(cx);
}

/// The text the caret is in, with `|` for the caret and `^` for the other end
/// of the selection.
pub(super) fn shown(editor: &Entity<NoteEditor>, cx: &mut VisualTestContext) -> String {
    editor.read_with(cx, |editor, _| {
        let Selection { anchor, head } = editor.state.selection();
        let mut text = editor.state.text_of(head).to_owned();
        let is_here = (anchor.block, anchor.cell) == (head.block, head.cell);
        let mut marks = vec![(head.offset, "|")];
        if is_here && anchor != head {
            marks.push((anchor.offset, "^"));
        }
        marks.sort_unstable();
        for (at, mark) in marks.into_iter().rev() {
            text.insert_str(at, mark);
        }
        if is_here {
            text
        } else {
            format!("^… {text}")
        }
    })
}

pub(super) fn written(editor: &Entity<NoteEditor>, cx: &mut VisualTestContext) -> String {
    editor.read_with(cx, |editor, _| editor.state.document().write())
}

/// The middle of the character that starts `part`.
pub(super) fn point_at(
    editor: &Entity<NoteEditor>,
    part: &str,
    cx: &mut VisualTestContext,
) -> Point<Pixels> {
    editor.read_with(cx, |editor, _| {
        let at = find(editor, part);
        let geometry = &editor.geometry[&leaf_key(at.block, at.cell)];
        let next = at.offset + part.chars().next().unwrap().len_utf8();
        let from = geometry.position_for_caret(Caret::new(at.offset));
        let to = geometry.position_for_caret(Caret::upstream(next));
        point(
            from.x + (to.x - from.x) * 0.4,
            from.y + geometry.line_height() / 2.,
        )
    })
}

pub(super) fn click(
    at: Point<Pixels>,
    count: usize,
    modifiers: Modifiers,
    cx: &mut VisualTestContext,
) {
    for click_count in 1..=count {
        cx.simulate_event(MouseDownEvent {
            position: at,
            modifiers,
            button: MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(MouseUpEvent {
            position: at,
            modifiers,
            button: MouseButton::Left,
            click_count,
        });
    }
    draw(cx);
}

/// Of the random test. `STEPS` and `SEED` in the environment ask for others.
const STEPS: usize = 300;

const LONG: &str = "Alex and **Sofia Rossi** walked `from` the [harbor](/x) steps 👩‍👩‍👧 to the pocket \
    garden, café and all. ";

#[gpui::test]
fn the_body_caret_stays_lit_until_selection_or_blur(cx: &mut TestAppContext) {
    use std::time::Duration;

    let (editor, cx) = open("Walk", cx);
    cx.run_until_parked();
    let visible = |cx: &mut VisualTestContext| {
        draw(cx);
        cx.update(|window, cx| {
            let at = editor.read(cx);
            let line = at
                .geometry_of(at.state.selection().head)
                .unwrap()
                .caret_height();
            let scale = window.scale_factor();
            window.painted_quads().iter().any(|quad| {
                quad.background == gpui::rgb(crate::ui::brick::WHITE).into()
                    && quad.bounds.size.height == line.scale(scale)
                    && quad.bounds.size.width > px(2.).scale(scale)
            })
        })
    };
    let advance = |ms, cx: &mut VisualTestContext| {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    };

    assert!(visible(cx));
    advance(500, cx);
    assert!(visible(cx));
    advance(1_000, cx);
    assert!(visible(cx));
    cx.simulate_input("A");
    assert!(visible(cx));
    advance(300, cx);
    assert!(visible(cx));
    cx.simulate_keystrokes("left");
    assert!(visible(cx));
    advance(300, cx);
    assert!(visible(cx));
    click(point_at(&editor, "Walk", cx), 1, Modifiers::default(), cx);
    assert!(visible(cx));
    cx.simulate_keystrokes("shift-right");
    assert!(!visible(cx));
    cx.simulate_keystrokes("right");
    assert!(visible(cx));
    cx.update(|window, cx| window.blur(cx));
    assert!(!visible(cx));
    advance(500, cx);
    assert!(!visible(cx));
}

#[gpui::test]
fn typing_formats_markdown_as_it_is_completed(cx: &mut TestAppContext) {
    let (editor, cx) = open("", cx);
    cx.simulate_input("# Walk");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("- a **bold** [ ] b");
    assert_eq!(written(&editor, cx), "# Walk\n\n- a **bold** [ ] b\n");
    cx.simulate_keystrokes("enter enter");
    cx.simulate_input("end");
    assert_eq!(shown(&editor, cx), "end|");
    assert_eq!(
        written(&editor, cx),
        "# Walk\n\n- a **bold** [ ] b\n\nend\n"
    );
}

#[gpui::test]
fn clicking_a_character_puts_the_caret_beside_it(cx: &mut TestAppContext) {
    let (editor, cx) = open(&LONG.repeat(2), cx);
    let (points, position) = editor.read_with(cx, |editor, _| {
        let at = find(editor, "Alex");
        let text = editor.state.text_of(at).to_owned();
        let geometry = &editor.geometry[&leaf_key(at.block, None)];
        let points = unicode_segmentation::UnicodeSegmentation::grapheme_indices(&*text, true)
            .filter(|(_, grapheme)| *grapheme != " ")
            .map(|(start, grapheme)| {
                let end = start + grapheme.len();
                let from = geometry.position_for_caret(Caret::new(start));
                let to = geometry.position_for_caret(Caret::upstream(end));
                let y = from.y + geometry.line_height() / 2.;
                let quarter = (to.x - from.x) / 4.;
                [
                    (point(from.x + quarter, y), start),
                    (point(to.x - quarter, y), end),
                ]
            })
            .collect::<Vec<_>>();
        (points, at)
    });
    assert!(points.len() > 100);
    for (at, offset) in points.into_iter().flatten() {
        let hit = editor.read_with(cx, |editor, _| editor.hit(at).unwrap());
        assert_eq!(hit.position, Position { offset, ..position });
    }
    let at = point_at(&editor, "pocket", cx);
    click(at, 1, Modifiers::default(), cx);
    assert!(shown(&editor, cx).contains("the |pocket"));
}

#[gpui::test]
fn moving_down_then_up_returns_to_the_same_character(cx: &mut TestAppContext) {
    let source = format!("{LONG}\n\nShort\n\n| a | b |\n| - | - |\n| c | d |\n\n---\n\n{LONG}");
    let (editor, cx) = open(&source, cx);
    place(&editor, "Alex and Sofia Rossi walked fr|om", cx);
    let start = shown(&editor, cx);
    let mut seen = Vec::new();
    for _ in 0..7 {
        cx.simulate_keystrokes("down");
        draw(cx);
        seen.push(shown(&editor, cx));
    }
    assert!(seen.iter().any(|text| text.replace('|', "") == "Short"));
    assert!(
        seen.contains(&"b|".to_owned()) || seen.contains(&"|b".to_owned()),
        "{seen:?}"
    );
    assert!(
        seen.contains(&"d|".to_owned()) || seen.contains(&"|d".to_owned()),
        "{seen:?}"
    );
    for _ in 0..7 {
        cx.simulate_keystrokes("up");
        draw(cx);
    }
    assert_eq!(shown(&editor, cx), start);
}

#[gpui::test]
fn the_caret_leaves_the_page_by_line_and_the_page_follows(cx: &mut TestAppContext) {
    let source = (0..200)
        .map(|n| format!("Line {n}\n\n"))
        .collect::<String>();
    let (editor, cx) = open(&source, cx);
    place(&editor, "|Line 0", cx);
    for _ in 0..60 {
        cx.simulate_keystrokes("down");
        draw(cx);
        draw(cx);
    }
    assert_eq!(shown(&editor, cx), "|Line 60");
    editor.read_with(cx, |editor, _| {
        let at = find(editor, "Line 60");
        let geometry = &editor.geometry[&leaf_key(at.block, None)];
        assert!(geometry.bounds().bottom() <= px(600.));
    });
    cx.simulate_keystrokes("cmd-down");
    draw(cx);
    draw(cx);
    assert_eq!(shown(&editor, cx), "Line 199|");
    cx.simulate_keystrokes("up");
    draw(cx);
    assert_eq!(shown(&editor, cx), "Line 198|");
}

#[gpui::test]
fn every_shortcut_does_its_job(cx: &mut TestAppContext) {
    let (editor, cx) = open("one two three\n\nnext\n", cx);
    let cases = [
        ("one t|wo", "left", "one |two three"),
        ("one t|wo", "right", "one tw|o three"),
        ("one t|wo", "alt-left", "one |two three"),
        ("one t|wo", "alt-right", "one two| three"),
        ("one t|wo", "cmd-left", "|one two three"),
        ("one t|wo", "cmd-right", "one two three|"),
        ("one t|wo", "alt-up", "|one two three"),
        ("one t|wo", "alt-down", "one two three|"),
        ("one t|wo", "cmd-down", "next|"),
        ("n|ext", "cmd-up", "|one two three"),
        ("one t|wo", "shift-left", "one |t^wo three"),
        ("one t|wo", "shift-right", "one t^w|o three"),
        ("one t|wo", "shift-alt-left", "one |t^wo three"),
        ("one t|wo", "shift-alt-right", "one t^wo| three"),
        ("one t|wo", "shift-cmd-left", "|one t^wo three"),
        ("one t|wo", "shift-cmd-right", "one t^wo three|"),
        ("one t|wo", "shift-alt-up", "|one t^wo three"),
        ("one t|wo", "shift-alt-down", "one t^wo three|"),
        ("one t|wo", "shift-cmd-down", "^… next|"),
        ("|one", "shift-down", "^… |next"),
        ("|n|ext", "shift-up", "^… o|ne two three"),
        ("|n|ext", "left", "|next"),
        ("|n|ext", "right", "n|ext"),
        ("one t|wo", "home", "|one two three"),
        ("one t|wo", "end", "one two three|"),
        ("one t|wo", "cmd-a", "^… next|"),
    ];
    for (start, keys, expected) in cases {
        place(&editor, start, cx);
        cx.simulate_keystrokes(keys);
        draw(cx);
        assert_eq!(shown(&editor, cx), expected, "{keys} at {start:?}");
    }

    let edits = [
        ("one tw|o", "backspace", "one to three\n\nnext\n"),
        ("one t|wo", "delete", "one to three\n\nnext\n"),
        ("one two| three", "alt-backspace", "one  three\n\nnext\n"),
        ("one |two", "alt-delete", "one  three\n\nnext\n"),
        ("one |two", "cmd-backspace", "two three\n\nnext\n"),
        ("|one| two", "cmd-b", "**one** two three\n\nnext\n"),
        ("|one| two", "cmd-i", "*one* two three\n\nnext\n"),
        ("|one| two", "shift-cmd-x", "~~one~~ two three\n\nnext\n"),
        ("|one| two", "cmd-e", "`one` two three\n\nnext\n"),
        ("one| two", "enter", "one\n\ntwo three\n\nnext\n"),
        ("one| two", "shift-enter", "one\ntwo three\n\nnext\n"),
        ("|one |two", "cmd-x", "two three\n\nnext\n"),
    ];
    for (start, keys, expected) in edits {
        place(&editor, start, cx);
        cx.simulate_keystrokes(keys);
        assert_eq!(written(&editor, cx), expected, "{keys} at {start:?}");
        cx.simulate_keystrokes("cmd-z");
        assert_eq!(written(&editor, cx), "one two three\n\nnext\n");
        cx.simulate_keystrokes("shift-cmd-z");
        assert_eq!(written(&editor, cx), expected, "{keys} again");
        cx.simulate_keystrokes("cmd-z");
    }
}

#[gpui::test]
fn copies_and_pastes_markdown(cx: &mut TestAppContext) {
    let (editor, cx) = open("a **bold** b\n\nend\n", cx);
    place(&editor, "|a bold| b", cx);
    cx.simulate_keystrokes("cmd-c");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("a **bold**"));
    place(&editor, "end|", cx);
    cx.simulate_keystrokes("cmd-v");
    assert_eq!(written(&editor, cx), "a **bold** b\n\nenda **bold**\n");
    cx.write_to_clipboard(ClipboardItem::new_string("*x*".into()));
    cx.simulate_keystrokes("cmd-z shift-cmd-v");
    assert_eq!(written(&editor, cx), "a **bold** b\n\nend\\*x\\*\n");
}

#[gpui::test]
fn tab_indents_and_stays_in_the_note(cx: &mut TestAppContext) {
    let (editor, cx) = open("- a\n- b\n\nend\n", cx);
    place(&editor, "b|", cx);
    cx.simulate_keystrokes("tab");
    assert_eq!(written(&editor, cx), "- a\n  - b\n\nend\n");
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(written(&editor, cx), "- a\n- b\n\nend\n");
    place(&editor, "en|d", cx);
    cx.simulate_keystrokes("tab x");
    assert_eq!(written(&editor, cx), "- a\n- b\n\nenxd\n");
}

#[gpui::test]
fn dragging_selects_across_blocks(cx: &mut TestAppContext) {
    let (editor, cx) = open("one two\n\nthree four\n", cx);
    let from = point_at(&editor, "two", cx);
    let to = point_at(&editor, "four", cx);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    assert_eq!(shown(&editor, cx), "^… three |four");
    cx.simulate_mouse_move(from, None, Modifiers::default());
    assert_eq!(shown(&editor, cx), "^… three |four");
    cx.simulate_keystrokes("backspace");
    assert_eq!(written(&editor, cx), "one four\n");
}

#[gpui::test]
fn dragging_below_the_view_scrolls_and_selects_on(cx: &mut TestAppContext) {
    let source = (0..200)
        .map(|n| format!("Line {n}\n\n"))
        .collect::<String>();
    let (editor, cx) = open(&source, cx);
    let from = point_at(&editor, "Line 0", cx);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        point(from.x, px(640.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    for _ in 0..120 {
        draw(cx);
        cx.run_until_parked();
    }
    cx.simulate_mouse_up(
        point(from.x, px(640.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    let line = shown(&editor, cx);
    let line = line.trim_start_matches("^… ").replace('|', "");
    let number: usize = line.trim_start_matches("Line ").parse().unwrap();
    assert!(number > 20, "{line}");
}

#[gpui::test]
fn double_click_selects_a_word_and_triple_click_the_block(cx: &mut TestAppContext) {
    let (editor, cx) = open("one two, three\n\nnext one\n", cx);
    let two = point_at(&editor, "wo,", cx);
    click(two, 2, Modifiers::default(), cx);
    assert_eq!(shown(&editor, cx), "one ^two|, three");
    click(two, 3, Modifiers::default(), cx);
    assert_eq!(shown(&editor, cx), "^one two, three|");

    // Dragging after a double click goes by words.
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            position: two,
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count,
            first_mouse: false,
        });
    }
    let next = point_at(&editor, "ext", cx);
    cx.simulate_mouse_move(next, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(next, MouseButton::Left, Modifiers::default());
    assert_eq!(shown(&editor, cx), "^… next| one");
}

#[gpui::test]
fn shift_click_extends_the_selection(cx: &mut TestAppContext) {
    let (editor, cx) = open("one two\n\nthree\n", cx);
    place(&editor, "one| two", cx);
    let at = point_at(&editor, "hree", cx);
    click(at, 1, Modifiers::shift(), cx);
    assert_eq!(shown(&editor, cx), "^… t|hree");
}

#[gpui::test]
fn composed_text_stays_marked_until_it_is_committed(cx: &mut TestAppContext) {
    let (editor, cx) = open("Hi **there** you", cx);
    place(&editor, "there| you", cx);
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let marked = |editor: &NoteEditor, window: &mut _, cx: &mut _| {
                editor.marked_text_range(window, cx)
            };
            editor.replace_and_mark_text_in_range(None, "に", Some(1..1), window, cx);
            assert_eq!(marked(editor, window, cx), Some(8..9));
            editor.replace_and_mark_text_in_range(None, "**", Some(2..2), window, cx);
            assert_eq!(marked(editor, window, cx), Some(8..10));
            assert_eq!(
                editor.selected_text_range(false, window, cx).unwrap().range,
                10..10
            );
            editor.replace_text_in_range(None, "日本", window, cx);
            assert_eq!(marked(editor, window, cx), None);
        });
    });
    assert_eq!(written(&editor, cx), "Hi **there日本** you");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(written(&editor, cx), "Hi **there** you");
}

#[gpui::test]
fn a_composed_symbol_formats_when_it_is_committed(cx: &mut TestAppContext) {
    let (editor, cx) = open("", cx);
    cx.simulate_input("a `b");
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_and_mark_text_in_range(None, "`", Some(1..1), window, cx);
        });
    });
    assert_eq!(shown(&editor, cx), "a `b`|");
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_text_in_range(None, "`", window, cx)
        });
    });
    assert_eq!(shown(&editor, cx), "a b|");
    assert_eq!(written(&editor, cx), "a `b`\n");
}

#[gpui::test]
fn the_accent_popup_replaces_the_letter_before_the_caret(cx: &mut TestAppContext) {
    let (editor, cx) = open("👋 cafe", cx);
    place(&editor, "👋 cafe|", cx);
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let bounds = editor.bounds_for_range(6..7, Default::default(), window, cx);
            assert!(bounds.unwrap().size.height > px(0.));
            editor.replace_text_in_range(Some(6..7), "é", window, cx);
        });
    });
    assert_eq!(shown(&editor, cx), "👋 café|");
}

#[gpui::test]
fn clicking_a_checkbox_ticks_it_and_keeps_the_caret(cx: &mut TestAppContext) {
    let (editor, cx) = open("- [ ] one\n- [ ] two\n", cx);
    place(&editor, "on|e", cx);
    // Click the center of the checkbox in the second list item's marker column.
    let marker = editor.read_with(cx, |editor, _| {
        let line = editor.geometry_of(find(editor, "two")).unwrap().bounds();
        point(
            line.left() - px(crate::ui::reading::ITEM_INDENT) + px(8.),
            line.center().y,
        )
    });
    click(marker, 1, Modifiers::default(), cx);
    assert_eq!(written(&editor, cx), "- [ ] one\n- [x] two\n");
    assert_eq!(shown(&editor, cx), "on|e");
    cx.simulate_input("x");
    assert_eq!(written(&editor, cx), "- [ ] onxe\n- [x] two\n");
}

#[gpui::test]
fn opening_a_note_does_not_take_the_keyboard(cx: &mut TestAppContext) {
    let (editor, cx) = open_sized("one\n", 480., 600., cx);
    assert!(!cx.update(|window, cx| editor.focus_handle(cx).is_focused(window)));
    let one = point_at(&editor, "one", cx);
    click(one, 1, Modifiers::default(), cx);
    assert!(cx.update(|window, cx| editor.focus_handle(cx).is_focused(window)));
    cx.simulate_keystrokes("escape");
    assert!(!cx.update(|window, cx| editor.focus_handle(cx).is_focused(window)));
}

#[gpui::test]
fn clicking_below_the_text_types_at_the_end(cx: &mut TestAppContext) {
    let (editor, cx) = open_sized("one\n\ntwo\n", 480., 600., cx);
    click(point(px(60.), px(560.)), 1, Modifiers::default(), cx);
    cx.simulate_input("!");
    assert_eq!(written(&editor, cx), "one\n\ntwo!\n");
}

#[gpui::test]
fn an_empty_note_can_be_clicked_and_typed_into(cx: &mut TestAppContext) {
    let (editor, cx) = open_sized("", 480., 600., cx);
    click(point(px(200.), px(300.)), 1, Modifiers::default(), cx);
    cx.simulate_input("Hi");
    assert_eq!(written(&editor, cx), "Hi\n");
}

#[gpui::test]
fn clicking_a_link_follows_it(cx: &mut TestAppContext) {
    let source = "# Walk\n\nTo the [[harbor]] and [back](harbor.md) again.\n";
    let (library, cx) = open_in_app(source, cx);
    for part in ["\u{fffc}", "back"] {
        library.app.update(cx, |app, cx| {
            app.route = Route::Note("notes/walk".into());
            cx.notify();
        });
        library.settle(cx);
        let editor = library.editor(cx);
        let link = point_at(&editor, part, cx);
        click(link, 1, Modifiers::default(), cx);
        library.app.read_with(cx, |app, _| {
            assert_eq!(app.route, Route::Note("notes/harbor".into()), "{part:?}");
        });
    }
}

#[gpui::test]
fn dragging_from_a_link_selects_instead_of_following_it(cx: &mut TestAppContext) {
    let (editor, cx) = open("to the [harbor](/x) again\n", cx);
    let from = point_at(&editor, "rbor", cx);
    let to = point_at(&editor, "again", cx);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    assert_eq!(shown(&editor, cx), "to the ha^rbor |again");
}

#[gpui::test]
fn typing_keeps_the_scroll_position(cx: &mut TestAppContext) {
    let source = (0..200)
        .map(|n| format!("Line {n}\n\n"))
        .collect::<String>();
    let (editor, cx) = open(&source, cx);
    place(&editor, "Line 5|", cx);
    let top = |cx: &mut VisualTestContext| point_at(&editor, "Line 5", cx).y;
    let before = top(cx);
    cx.simulate_input(" x");
    draw(cx);
    assert_eq!(top(cx), before);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(top(cx), before);
}

#[gpui::test]
fn selecting_all_while_composing_ends_the_composition(cx: &mut TestAppContext) {
    let (editor, cx) = open("a long first paragraph\n\nb\n", cx);
    place(&editor, "a long first paragr|aph", cx);
    let compose = |text: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                editor.replace_and_mark_text_in_range(None, text, None, window, cx);
            });
        });
    };
    compose("´", cx);
    cx.simulate_keystrokes("cmd-a");
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            assert_eq!(editor.marked_text_range(window, cx), None);
            assert_eq!(
                editor.selected_text_range(false, window, cx).unwrap().range,
                0..1
            );
        });
    });
    compose("é", cx);
    assert_eq!(written(&editor, cx), "é\n");
    // A range that no longer fits must not bring the app down.
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.replace_text_in_range(Some(7..90), "x", window, cx);
            let mut adjusted = None;
            editor.text_for_range(5..80, &mut adjusted, window, cx);
        });
    });
    assert_eq!(written(&editor, cx), "éx\n");
}

#[gpui::test]
fn a_note_that_ends_with_a_divider_can_be_continued(cx: &mut TestAppContext) {
    let (editor, cx) = open("one\n\n---\n", cx);
    click(point(px(60.), px(560.)), 1, Modifiers::default(), cx);
    cx.simulate_input("two");
    assert_eq!(written(&editor, cx), "one\n\n---\n\ntwo\n");
    for keys in ["down", "cmd-down"] {
        let (editor, cx) = open("one\n\n---\n", cx);
        place(&editor, "one|", cx);
        cx.simulate_keystrokes(keys);
        cx.simulate_input("two");
        assert_eq!(written(&editor, cx), "one\n\n---\n\ntwo\n", "{keys}");
    }
    let (editor, cx) = open("```\na\n```\n", cx);
    place(&editor, "a|", cx);
    cx.simulate_keystrokes("shift-down shift-up up");
    cx.simulate_input("above");
    assert_eq!(written(&editor, cx), "above\n\n```\na\n```\n");
}

/// Everything the view keeps beside the note has to follow every edit.
#[gpui::test]
fn random_input_keeps_the_view_in_step_with_the_note(cx: &mut TestAppContext) {
    let path = super::repository().join("fixtures/markdown/reader-parity.md");
    let source = std::fs::read_to_string(path).unwrap();
    let source = format!("{source}\n\n{LONG}\n\n- a\n  1. b\n  1. [ ] c\n\n> q[^n]\n\n[^n]: x\n");
    let (editor, cx) = open(&source, cx);
    let keys = "left right up down shift-up shift-down alt-left shift-alt-right cmd-right cmd-a cmd-down \
        cmd-up shift-cmd-down pagedown shift-pageup enter enter enter shift-enter tab shift-tab \
        backspace backspace delete alt-backspace cmd-backspace cmd-b cmd-e cmd-c cmd-x cmd-v \
        cmd-v shift-cmd-v cmd-z cmd-z shift-cmd-z";
    let keys = keys.split_whitespace().collect::<Vec<_>>();
    let texts = [
        "word ",
        "# ",
        "- ",
        "1. ",
        "[ ] ",
        "> ",
        "**b** ",
        "`c`",
        "```",
        "---",
        "é",
        "👩‍👩‍👧",
        "[^n]",
        "[a](b)",
        "| ",
    ];
    let setting = |name| std::env::var(name).ok()?.parse::<u64>().ok();
    let steps = setting("STEPS").map_or(STEPS, |steps| steps as usize);
    let mut random = 0x2545_f491_4f6c_dd1d ^ setting("SEED").unwrap_or(0);
    let mut next = |below: usize| {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        usize::try_from(random % below as u64).unwrap()
    };
    for step in 0..steps {
        let done = match next(10) {
            0..6 => {
                let key = keys[next(keys.len())];
                cx.simulate_keystrokes(key);
                key.to_owned()
            }
            6..9 => {
                let text = texts[next(texts.len())];
                for character in text.chars() {
                    cx.simulate_input(&character.to_string());
                }
                text.to_owned()
            }
            _ => {
                let at = point(px(next(480) as f32), px(next(600) as f32));
                let modifiers = if next(3) == 0 {
                    Modifiers::shift()
                } else {
                    Modifiers::default()
                };
                click(at, 1 + next(3), modifiers, cx);
                format!("click at {at:?}")
            }
        };
        draw(cx);
        editor.read_with(cx, |editor, _| {
            let blocks = editor.state.document().blocks();
            assert_eq!(editor.rows.len(), blocks.len(), "{step}: {done}");
            assert_eq!(editor.list.item_count(), blocks.len() + 2, "{step}: {done}");
            for block in blocks {
                for (cell, text) in block.leaves() {
                    if let Some(geometry) = editor.geometry.get(&leaf_key(block.id(), cell)) {
                        assert_eq!(geometry.len(), text.len(), "{step}: {done}: {text:?}");
                    }
                }
            }
        });
        if step % 500 == 499 {
            // Keeps the note from growing without end.
            cx.simulate_keystrokes("cmd-a backspace");
            cx.write_to_clipboard(ClipboardItem::new_string(source.clone()));
            cx.simulate_keystrokes("cmd-v");
        }
    }
}

#[gpui::test]
fn dropping_a_note_tab_inserts_an_undoable_wiki_link_at_the_pointer(cx: &mut TestAppContext) {
    use crate::ui::top_bar::tests::{drag_first_tab_to, drag_into_tabs};
    let (library, cx) = open_in_app("# Walk\n\nSee here.\n", cx);
    library.app.update(cx, |app, cx| {
        app.navigate(Route::Note("notes/harbor".into()), cx)
    });
    library.settle(cx);
    drag_into_tabs(cx, "note-toolbar");
    let walk = Route::Note("notes/walk".into());
    library
        .app
        .update(cx, |app, cx| app.navigate(walk.clone(), cx));
    library.settle(cx);
    let editor = library.editor(cx);
    let before = written(&editor, cx);
    let at = point_at(&editor, "here", cx) - point(px(2.), px(0.));
    drag_first_tab_to(cx, at);
    assert_eq!(library.app.read_with(cx, |app, _| app.route.clone()), walk);
    assert_eq!(
        written(&editor, cx),
        before.replace("here", "[[notes/harbor]]here")
    );
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(written(&editor, cx), before);
    library.session.shutdown();
}

#[gpui::test]
fn dropped_calendar_link_reopens_its_week_after_closing_the_tab(cx: &mut TestAppContext) {
    use crate::ui::top_bar::tests::{drag_first_tab_to, drag_into_tabs};
    let (library, cx) = open_in_app("# Walk\n\nSee here.\n", cx);
    let calendar = |day| Route::Calendar {
        date: chrono::NaiveDate::from_ymd_opt(2026, 12, day),
        event: None,
    };
    library
        .app
        .update(cx, |app, cx| app.navigate(calendar(23), cx));
    library.settle(cx);
    drag_into_tabs(cx, "calendar-toolbar");
    library
        .app
        .update(cx, |app, cx| app.navigate(calendar(1), cx));
    library.app.update(cx, |app, cx| {
        app.navigate(Route::Note("notes/walk".into()), cx)
    });
    library.settle(cx);
    let editor = library.editor(cx);
    let at = point_at(&editor, "here", cx);
    drag_first_tab_to(cx, at);
    let close = cx.debug_bounds("close-document-0").unwrap().center();
    cx.simulate_click(close, Modifiers::default());
    library.settle(cx);
    assert!(cx.debug_bounds("document-tab-0").is_none());
    let label = "21 to 27 December 2026";
    assert!(written(&editor, cx).contains("/calendar?date=2026-12-23&view=week"));
    click(point_at(&editor, label, cx), 1, Modifiers::default(), cx);
    library.settle(cx);
    library.app.read_with(cx, |app, _| {
        assert!(matches!(app.route, Route::Calendar { .. }));
        assert_eq!(app.calendar.period().label(), label);
        assert!(!app.calendar.viewing_tab());
    });
    library.session.shutdown();
}

#[gpui::test]
fn dictation_in_notes_is_literal_cancelable_and_one_undo_step(cx: &mut TestAppContext) {
    use crate::ui::dictation::TestEvent;
    let (library, cx) = open_in_app("# Walk\n\nOne two three.\n", cx);
    let editor = library.editor(cx);
    cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
    place(&editor, "One |two| three.", cx);
    cx.simulate_keystrokes("ctrl-shift-d");
    let speech = library.app.read_with(cx, |app, _| app.speech_events());
    speech.try_send(TestEvent::Preview("dwa".into())).unwrap();
    cx.simulate_keystrokes("escape");
    let _ = speech.try_send(TestEvent::Final("wrong".into()));
    cx.run_until_parked();
    assert_eq!(shown(&editor, cx), "One ^two| three.");
    cx.simulate_keystrokes("ctrl-shift-d");
    let speech = library.app.read_with(cx, |app, _| app.speech_events());
    speech.try_send(TestEvent::Preview("one".into())).unwrap();
    speech
        .try_send(TestEvent::Preview("one more".into()))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(shown(&editor, cx), "One ^two| three.");
    cx.simulate_keystrokes("enter");
    speech
        .try_send(TestEvent::Final("żółć **dos**".into()))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(shown(&editor, cx), "One żółć **dos**| three.");
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(shown(&editor, cx), "One ^two| three.");
    library.session.shutdown();
}

#[gpui::test]
fn pencil_dictation_commits_on_second_release_and_discards_cancellation(cx: &mut TestAppContext) {
    use crate::ui::dictation::TestEvent;
    use gpui::TouchPhase::{Cancelled, Ended, Started};

    let (library, cx) = open_in_app("# Walk\n\nOne two three.\n", cx);
    let editor = library.editor(cx);
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&editor.focus_handle(cx), cx);
    });
    place(&editor, "One |two| three.", cx);
    let squeeze = |phase, time, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            library
                .app
                .update(cx, |app, cx| app.pencil_squeeze(phase, time, window, cx));
        });
        cx.run_until_parked();
    };
    squeeze(Started, 0., cx);
    squeeze(Ended, 0.1, cx);
    assert!(cx.debug_bounds("dictation-preview").is_none());
    squeeze(Started, 1., cx);
    assert!(cx.debug_bounds("dictation-preview").is_none());
    squeeze(Ended, 1.1, cx);
    squeeze(Started, 1.3, cx);
    let speech = library.app.read_with(cx, |app, _| app.speech_events());
    squeeze(Cancelled, 2., cx);
    assert!(cx.debug_bounds("dictation-preview").is_none());
    let _ = speech.try_send(TestEvent::Final("wrong".into()));
    squeeze(Started, 3., cx);
    squeeze(Ended, 3.1, cx);
    squeeze(Started, 3.3, cx);
    let speech = library.app.read_with(cx, |app, _| app.speech_events());
    speech.try_send(TestEvent::Preview("new".into())).unwrap();
    cx.run_until_parked();
    assert_eq!(shown(&editor, cx), "One ^two| three.");
    squeeze(Ended, 5., cx);
    speech.try_send(TestEvent::Final("new".into())).unwrap();
    cx.run_until_parked();
    assert_eq!(shown(&editor, cx), "One new| three.");
    library.session.shutdown();
}
