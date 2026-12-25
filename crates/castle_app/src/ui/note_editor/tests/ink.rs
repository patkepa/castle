//! Drawing on a note, and where its ink is after the page changes.
use std::time::Duration;

use castle_runtime::DrawingPage;
use gpui::{
    Bounds, Focusable, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext,
    point, px, size,
};
use gpui_kit::base::text::editor_host::Caret;
use serde_json::Value;

use super::{
    Library,
    input::{click, find, place, point_at, shown, written},
    open_in_app, open_in_layout,
};
use crate::{route::Route, ui::form_factor::FormFactor};

const LONG: &str = "Alex and Sofia walked from the harbor steps to the pocket garden and back \
    again before the rain came over the old bridge.";

fn walk() -> String {
    format!("# Walk\n\nFirst.\n\n{LONG}\n\nLast one.\n")
}

impl Library {
    fn press(&self, id: &'static str, cx: &mut VisualTestContext) {
        self.settle(cx);
        let button = cx.debug_bounds(id);
        let at = button.unwrap_or_else(|| panic!("{id} is not on screen"));
        cx.simulate_click(at.center(), Modifiers::default());
        self.settle(cx);
    }

    /// Where a word is on the screen.
    fn word(&self, word: &str, cx: &mut VisualTestContext) -> Bounds<Pixels> {
        let editor = self.editor(cx);
        editor.read_with(cx, |editor, _| {
            let at = find(editor, word);
            let geometry = editor.geometry_of(at).expect("a word in view");
            let from = geometry.position_for_caret(Caret::new(at.offset));
            let to = geometry.position_for_caret(Caret::upstream(at.offset + word.len()));
            assert_eq!(from.y, to.y, "{word} is on one line");
            Bounds::new(from, size(to.x - from.x, geometry.line_height()))
        })
    }

    /// Two ends of a line just beneath a word.
    fn beneath(&self, word: &str, cx: &mut VisualTestContext) -> [Point<Pixels>; 2] {
        let word = self.word(word, cx);
        let y = word.bottom() + px(2.);
        [point(word.left(), y), point(word.right(), y)]
    }

    fn underline(&self, word: &str, cx: &mut VisualTestContext) {
        let line = self.beneath(word, cx);
        drag(line, cx);
        self.settle(cx);
    }

    fn strokes(&self, cx: &mut VisualTestContext) -> Vec<Value> {
        self.settle(cx);
        let page = DrawingPage::Note("notes/walk".into());
        self.session.client().drawings(page).unwrap().strokes
    }

    /// Sweeps the eraser over a point and tells whether it took a stroke.
    fn erases(&self, at: Point<Pixels>, cx: &mut VisualTestContext) -> bool {
        let before = self.strokes(cx).len();
        self.press("note-ink-eraser", cx);
        let reach = point(px(0.), px(3.));
        drag([at - reach, at + reach], cx);
        self.strokes(cx).len() < before
    }

    fn erases_beneath(&self, word: &str, cx: &mut VisualTestContext) -> bool {
        let [from, to] = self.beneath(word, cx);
        self.erases(from + (to - from) / 2., cx)
    }

    fn go(&self, note: &str, cx: &mut VisualTestContext) {
        let route = Route::Note(note.into());
        self.app.update(cx, |app, cx| app.navigate(route, cx));
        self.settle(cx);
    }

    /// Lets the pause pass after which typing is saved.
    fn save(&self, cx: &mut VisualTestContext) {
        self.settle(cx);
        cx.executor().advance_clock(Duration::from_millis(1_100));
        self.settle(cx);
    }

    fn focus(&self, cx: &mut VisualTestContext) {
        let editor = self.editor(cx);
        cx.update(|window, cx| {
            window.activate_window();
            window.focus(&editor.focus_handle(cx), cx);
        });
    }
}

/// Presses at the first point and lets go at the second.
fn drag([from, to]: [Point<Pixels>; 2], cx: &mut VisualTestContext) {
    let none = Modifiers::default();
    cx.simulate_mouse_down(from, MouseButton::Left, none);
    for step in 1..=4 {
        let at = from + (to - from) * (step as f32 / 4.);
        cx.simulate_mouse_move(at, MouseButton::Left, none);
    }
    cx.simulate_mouse_up(to, MouseButton::Left, none);
}

#[gpui::test]
fn an_underline_follows_its_word_when_the_page_gets_narrower(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    library.press("note-draw", cx);
    library.underline("garden", cx);
    let strokes = library.strokes(cx);
    assert_eq!(strokes.len(), 1);
    let start = LONG.find("garden").unwrap() as u64;
    let pin = &strokes[0]["pin"];
    // The heading is block 0 of the file.
    assert_eq!((&pin["on"], &pin["block"]), (&"text".into(), &2.into()));
    let offset = pin["offset"].as_u64().unwrap();
    assert!((start..start + 6).contains(&offset), "{pin}");

    let before = library.word("garden", cx);
    cx.simulate_resize(size(px(620.), px(1000.)));
    library.settle(cx);
    assert_ne!(library.word("garden", cx).top(), before.top());
    for word in ["steps", "First", "Last"] {
        assert!(!library.erases_beneath(word, cx), "{word}");
    }
    assert!(library.erases_beneath("garden", cx));
}

#[gpui::test]
fn rewriting_words_leaves_the_ink(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    library.press("note-draw", cx);
    library.underline("garden", cx);
    let drawn = library.strokes(cx);
    let before = library.word("garden", cx);
    library.press("note-draw", cx);
    library.focus(cx);
    place(&library.editor(cx), "|garden|", cx);
    cx.simulate_input("square");
    library.save(cx);
    assert!(
        library
            .read("notes/walk.md", cx)
            .contains("pocket square and")
    );
    assert_eq!(library.strokes(cx), drawn);
    library.press("note-draw", cx);
    assert_eq!(library.word("square", cx).origin, before.origin);
    assert!(library.erases_beneath("square", cx));
}

#[gpui::test]
fn drawing_selects_no_text_and_does_not_edit_the_note(cx: &mut TestAppContext) {
    let source = "# Walk\n\n- [ ] Find the harbor\n\nSee [[Harbor]] first.\n";
    let (library, cx) = open_in_app(source, cx);
    library.focus(cx);
    let editor = library.editor(cx);
    place(&editor, "Find| the", cx);
    let text = written(&editor, cx);
    library.press("note-draw", cx);
    let word = library.word("Find", cx);
    let checkbox = point(word.left() - px(14.), word.center().y);
    drag([checkbox, checkbox], cx);
    let link = point_at(&editor, "first", cx) - point(px(30.), px(0.));
    drag([link, link], cx);
    drag([word.origin, library.word("harbor", cx).center()], cx);
    cx.simulate_input("x");
    cx.simulate_keystrokes("backspace enter");
    library.save(cx);
    assert_eq!(library.strokes(cx).len(), 3);
    assert_eq!(shown(&editor, cx), "Find| the harbor");
    assert_eq!(written(&editor, cx), text);
    assert_eq!(library.read("notes/walk.md", cx), source);
    library.app.read_with(cx, |app, _| {
        assert_eq!(app.route, Route::Note("notes/walk".into()));
    });

    // Afterwards the ink is in nobody's way.
    cx.simulate_keystrokes("escape");
    library.settle(cx);
    assert!(cx.debug_bounds("note-ink-pen").is_none());
    let at = point_at(&editor, "harbor", cx);
    click(at, 1, Modifiers::default(), cx);
    assert_eq!(shown(&editor, cx), "Find the |harbor");
    cx.simulate_input("old ");
    assert_eq!(shown(&editor, cx), "Find the old |harbor");
}

#[gpui::test]
fn undo_steps_through_strokes_only_while_drawing(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    library.focus(cx);
    let editor = library.editor(cx);
    place(&editor, "First|.", cx);
    cx.simulate_input("ly");
    library.save(cx);
    library.press("note-draw", cx);
    library.underline("garden", cx);
    library.underline("Last", cx);
    let both = library.strokes(cx);
    assert_eq!(both.len(), 2);
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(library.strokes(cx), both[..1]);
    cx.simulate_keystrokes("cmd-z cmd-z cmd-z");
    assert!(library.strokes(cx).is_empty());
    assert_eq!(shown(&editor, cx), "Firstly|.");
    cx.simulate_keystrokes("shift-cmd-z");
    assert_eq!(library.strokes(cx), both[..1]);

    cx.simulate_keystrokes("escape");
    library.focus(cx);
    cx.simulate_keystrokes("cmd-z");
    library.save(cx);
    assert_eq!(shown(&editor, cx), "First|.");
    assert_eq!(library.strokes(cx), both[..1]);
}

#[gpui::test]
fn ink_on_the_title_and_on_an_image_returns_after_reopening(cx: &mut TestAppContext) {
    let source = "# Walk\n\nFirst.\n\n![a map](map.png)\n\n---\n\nLast.\n";
    let (library, cx) = open_in_app(source, cx);
    library.press("note-draw", cx);
    let title = |cx: &mut VisualTestContext| {
        let title = cx.debug_bounds("note-title").unwrap();
        point(title.left() + px(20.), title.center().y)
    };
    let image = |library: &Library, cx: &mut VisualTestContext| {
        let (above, below) = (library.word("First", cx), library.word("Last", cx));
        point(
            above.left() + px(10.),
            above.bottom() + (below.top() - above.bottom()) * 0.4,
        )
    };
    let across = point(px(40.), px(0.));
    let at = title(cx);
    drag([at, at + across], cx);
    let at = image(&library, cx);
    drag([at, at + across], cx);
    let strokes = library.strokes(cx);
    let pins: Vec<_> = strokes.iter().map(|stroke| &stroke["pin"]).collect();
    assert_eq!(pins[0]["on"], "header", "{pins:?}");
    assert_eq!(
        (&pins[1]["on"], &pins[1]["block"]),
        (&"block".into(), &2.into()),
        "{pins:?}"
    );

    library.go("notes/harbor", cx);
    assert!(
        cx.debug_bounds("note-ink-pen").is_none(),
        "another note is not drawn on"
    );
    cx.simulate_resize(size(px(1500.), px(1000.)));
    library.go("notes/walk", cx);
    library.press("note-draw", cx);
    let at = image(&library, cx) + point(px(20.), px(0.));
    assert!(library.erases(at, cx));
    let at = title(cx) + point(px(20.), px(0.));
    assert!(library.erases(at, cx));
}

#[gpui::test]
fn leaving_the_note_keeps_the_last_stroke(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    library.press("note-draw", cx);
    let line = library.beneath("garden", cx);
    drag(line, cx);
    library.go("notes/harbor", cx);
    assert_eq!(library.strokes(cx).len(), 1);

    // Quitting does not wait for other threads.
    library.go("notes/walk", cx);
    library.press("note-draw", cx);
    let line = library.beneath("Last", cx);
    drag(line, cx);
    library
        .app
        .update(cx, |app, cx| app.save_before_quitting(cx));
    let page = DrawingPage::Note("notes/walk".into());
    let file = library.session.client().drawings(page).unwrap();
    assert_eq!(file.strokes.len(), 2);
}

#[gpui::test]
fn a_stroke_that_cannot_be_saved_is_reported_and_taken_back(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    library.press("note-draw", cx);
    library.underline("garden", cx);
    let notes = library.path("castle-drawings/notes", cx);
    let file = std::fs::read_dir(notes)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::write(&file, "{").unwrap();
    library.underline("Last", cx);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{");
    assert!(cx.debug_bounds("feedback-toast").is_some());
    library.app.read_with(cx, |app, _| {
        let message = app.library_context_feedback.clone().unwrap_or_default();
        assert!(message.contains("could not save the drawing"), "{message}");
    });
    let editor = library.editor(cx);
    assert!(!editor.read_with(cx, |editor, _| editor.has_ink()));
}

#[gpui::test]
fn the_phone_note_has_the_drawing_tools_on_the_screen(cx: &mut TestAppContext) {
    let (path, id) = ("notes/walk.md", "notes/walk");
    let (library, cx) = open_in_layout(path, id, &walk(), FormFactor::Phone, cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(390.), px(844.)));
    // Opening it from another note selects the Documents tab.
    library.go("notes/harbor", cx);
    library.go(id, cx);
    library.press("note-draw", cx);
    for id in [
        "note-draw",
        "note-ink-pen",
        "note-ink-eraser",
        "note-ink-ink",
    ] {
        let button = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}"));
        assert!(
            button.left() >= px(0.) && button.right() <= px(390.),
            "{id} {button:?}"
        );
    }
    library.underline("Last", cx);
    assert_eq!(library.strokes(cx).len(), 1);
}
