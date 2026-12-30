//! Drawing on a note, and where its ink is after the page changes.
use std::time::Duration;

use castle_runtime::{DrawingChange, DrawingPage};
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
use crate::{
    route::Route,
    ui::{form_factor::FormFactor, ink::Pointer},
};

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
fn alt_drag_docks_the_pencil_and_open_tools_without_drawing(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    let page = cx.debug_bounds("note-ink-area").unwrap();
    let pencil = cx.debug_bounds("note-ink").unwrap();
    assert_eq!(pencil.right(), page.right() - px(14.));
    assert_eq!(pencil.center().y, page.center().y);
    let alt = Modifiers {
        alt: true,
        ..Default::default()
    };
    let center = page.center();
    let targets = [
        point(center.x, page.bottom()),
        point(page.left(), center.y),
        point(center.x, page.top()),
        point(page.right(), center.y),
    ];
    for (i, target) in targets.into_iter().enumerate() {
        if i == 1 {
            library.press("note-draw", cx);
        }
        let button = if i == 2 {
            "note-ink-eraser"
        } else {
            "note-draw"
        };
        let start = cx.debug_bounds(button).unwrap().center();
        cx.simulate_mouse_down(start, MouseButton::Left, alt);
        cx.simulate_mouse_move(target, MouseButton::Left, alt);
        library.settle(cx);
        let preview = cx.debug_bounds("note-ink").unwrap();
        assert!(
            (preview.center() - target).magnitude() < 45.,
            "{i} {preview:?}"
        );
        cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
        assert!(library.strokes(cx).is_empty());
        library.settle(cx);
        assert_eq!(cx.debug_bounds("note-ink"), Some(preview));
        assert_eq!(cx.debug_bounds("note-ink-pen").is_some(), i != 0);
        if i != 0 {
            library.press("note-ink-ink", cx);
            let red = cx.debug_bounds("Red").unwrap();
            assert!(page.contains(&red.center()) && !red.intersects(&preview));
            assert_eq!(cx.debug_bounds("note-ink"), Some(preview));
            library.press("note-ink-ink", cx);
        }
    }
    library.underline("garden", cx);
    assert_eq!(library.strokes(cx).len(), 1);
}

#[gpui::test]
fn tablet_hold_moves_the_note_pencil_without_opening_it(cx: &mut TestAppContext) {
    use gpui::{TouchEvent, TouchId, TouchPhase};

    let (library, cx) = open_in_layout(
        "notes/walk.md",
        "notes/walk",
        &walk(),
        FormFactor::Tablet,
        cx,
    );
    let page = cx.debug_bounds("note-ink-area").unwrap();
    let from = cx.debug_bounds("note-draw").unwrap().center();
    let to = point(page.left(), page.center().y);
    for (phase, position) in [
        (TouchPhase::Started, from),
        (TouchPhase::Moved, to),
        (TouchPhase::Ended, to),
    ] {
        cx.simulate_event(TouchEvent {
            id: TouchId(1),
            position,
            phase,
            ..Default::default()
        });
        if phase == TouchPhase::Started {
            cx.executor().advance_clock(Duration::from_millis(550));
        }
        library.settle(cx);
    }
    assert_eq!(
        cx.debug_bounds("note-ink").unwrap().left(),
        page.left() + px(14.)
    );
    assert!(cx.debug_bounds("note-ink-pen").is_none());
    assert!(library.strokes(cx).is_empty());
}

#[gpui::test]
fn note_tools_fit_a_short_window_without_resizing_the_page(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    for height in [350., 278.] {
        cx.simulate_resize(size(px(650.), px(height)));
        library.settle(cx);
        let before = cx.debug_bounds("note-editor").unwrap();
        library.press("note-draw", cx);
        assert_eq!(cx.debug_bounds("note-editor"), Some(before));
        let tools = cx.debug_bounds("note-ink").unwrap();
        assert!(
            tools.top() >= before.top() && tools.bottom() <= before.bottom(),
            "{tools:?} {before:?}"
        );
        library.press("note-ink-ink", cx);
        for id in ["Red", "ink-wheel", "note-ink-eraser", "note-draw"] {
            let button = cx.debug_bounds(id).unwrap();
            assert!(before.contains(&button.center()), "{id} {button:?}");
        }
        library.press("note-ink-size", cx);
        assert!(before.contains(&cx.debug_bounds("Thick").unwrap().center()));
        library.press("note-draw", cx);
    }
}

#[gpui::test]
fn hiding_the_note_pencil_stops_drawing_and_keeps_strokes(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    library.press("note-draw", cx);
    library.underline("garden", cx);
    let before = library.strokes(cx);
    assert_eq!(before.len(), 1);
    for show in [false, true] {
        library.press("note-actions", cx);
        library.press("toggle-drawing-tools", cx);
        assert_eq!(library.strokes(cx), before);
        library.settle(cx);
        assert_eq!(cx.debug_bounds("note-draw").is_some(), show);
        assert!(cx.debug_bounds("note-ink-pen").is_none());
        assert!(
            library
                .editor(cx)
                .read_with(cx, |editor, _| editor.has_ink())
        );
    }
    library.press("note-draw", cx);
    assert!(library.erases_beneath("garden", cx));
}

#[gpui::test]
fn notes_and_calendar_share_each_tools_last_style(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    for action in ["note-draw", "note-ink-ink", "Blue", "note-ink-size", "Thin"] {
        library.press(action, cx);
    }
    library.app.update(cx, |app, cx| {
        app.navigate(
            Route::Calendar {
                date: None,
                event: None,
            },
            cx,
        );
    });
    for action in [
        "calendar-draw",
        "calendar-ink-arrow",
        "calendar-ink-ink",
        "Red",
        "calendar-ink-size",
        "Thick",
    ] {
        library.press(action, cx);
    }
    library.go("notes/walk", cx);
    library.press("note-draw", cx);
    library.underline("garden", cx);
    library.press("note-ink-arrow", cx);
    library.underline("harbor", cx);
    let strokes = library.strokes(cx);
    assert_eq!(strokes[0]["color"], "#65b3ff");
    assert_eq!(strokes[0]["width"].as_f64(), Some(2.));
    assert_eq!(strokes[1]["color"], "#ff746b");
    assert_eq!(strokes[1]["width"].as_f64(), Some(8.));
}

#[gpui::test]
fn partial_eraser_preserves_the_word_pin_and_can_undo_the_cut(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    library.press("note-draw", cx);
    library.underline("garden", cx);
    let original = library.strokes(cx);
    let [from, to] = library.beneath("garden", cx);
    let middle = from + (to - from) / 2.;
    library.press("note-ink-eraser", cx);
    library.press("ink-erase-partial", cx);
    library.press("Thin", cx);
    cx.simulate_click(middle, Modifiers::default());
    let cut = library.strokes(cx);
    assert_eq!(cut.len(), 1);
    assert_eq!(cut[0]["id"], original[0]["id"]);
    assert_eq!(cut[0]["pin"], original[0]["pin"]);
    assert_eq!(cut[0]["contours"].as_array().unwrap().len(), 2);
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(library.strokes(cx), original);
    cx.simulate_keystrokes("shift-cmd-z");
    assert_eq!(library.strokes(cx), cut);
    library.press("note-ink-eraser", cx);
    library.press("ink-erase-object", cx);
    cx.simulate_click(from, Modifiers::default());
    assert!(library.strokes(cx).is_empty());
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
fn lasso_tracks_the_selected_word_through_reflow(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    library.press("note-draw", cx);
    library.underline("garden", cx);
    let before = library.strokes(cx);
    library.press("note-ink-lasso", cx);
    let [a, b] = library.beneath("garden", cx);
    cx.simulate_click(a + (b - a) * 0.5, Modifiers::default());
    library.settle(cx);
    assert!(cx.debug_bounds("ink-turn").is_some());
    library.press("note-ink-lasso", cx);
    cx.simulate_resize(size(px(620.), px(1000.)));
    library.settle(cx);
    let [c, d] = library.beneath("garden", cx);
    assert_ne!(a.y, c.y);
    let center = c + (d - c) * 0.5;
    drag([center, center + point(px(0.), px(10.))], cx);
    let moved = library.strokes(cx);
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0]["id"], before[0]["id"]);
    assert_ne!(moved[0]["points"], before[0]["points"]);
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(library.strokes(cx), before);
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
        "note-ink-shapes",
        "note-ink-lasso",
        "note-ink-more-ink",
        "note-ink-eraser",
        "note-ink-ink",
        "note-ink-size",
    ] {
        let button = cx.debug_bounds(id).unwrap_or_else(|| panic!("{id}"));
        assert!(
            button.left() >= px(0.) && button.right() <= px(390.),
            "{id} {button:?}"
        );
    }
    library.press("note-ink-more-ink", cx);
    for id in ["ink-pens", "ink-laser", "ink-picker", "ink-smart"] {
        let b = cx
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("missing {id}"));
        assert!(
            b.size.height >= px(44.) && b.left() >= px(0.) && b.right() <= px(390.),
            "{id} {b:?}"
        );
    }
    library.press("note-ink-ink", cx);
    library.press("ink-wheel", cx);
    for id in ["ink-wheel-disk", "ink-brightness", "ink-save-color"] {
        let bounds = cx.debug_bounds(id).unwrap();
        assert!(
            bounds.left() >= px(0.) && bounds.right() < px(390.),
            "{id} {bounds:?}"
        );
    }
    library.press("note-ink-size", cx);
    library.press("Thin", cx);
    library.underline("Last", cx);
    assert_eq!(library.strokes(cx).len(), 1);
    assert_eq!(library.strokes(cx)[0]["width"].as_f64(), Some(2.));
}

/// Adds a paragraph after the first one, by typing.
fn add_paragraph(library: &Library, cx: &mut VisualTestContext) {
    library.focus(cx);
    place(&library.editor(cx), "First.|", cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("New one.");
}

fn draw_on_garden(library: &Library, cx: &mut VisualTestContext) -> Vec<Value> {
    library.press("note-draw", cx);
    library.underline("garden", cx);
    library.press("note-draw", cx);
    let drawn = library.strokes(cx);
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0]["pin"]["block"], 2);
    drawn
}

#[gpui::test]
fn a_paragraph_added_above_takes_the_ink_below_with_its_text(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    draw_on_garden(&library, cx);
    add_paragraph(&library, cx);
    library.save(cx);
    assert!(library.read("notes/walk.md", cx).contains("New one."));
    let moved = library.strokes(cx);
    assert_eq!((moved.len(), &moved[0]["pin"]["block"]), (1, &3.into()));
    library.go("notes/harbor", cx);
    library.go("notes/walk", cx);
    library.press("note-draw", cx);
    assert!(library.erases_beneath("garden", cx));
}

#[gpui::test]
fn undoing_that_paragraph_moves_the_ink_back(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    let drawn = draw_on_garden(&library, cx);
    add_paragraph(&library, cx);
    library.save(cx);
    assert_ne!(library.strokes(cx), drawn);
    cx.simulate_keystrokes("cmd-z cmd-z cmd-z");
    library.save(cx);
    assert_eq!(library.read("notes/walk.md", cx), walk());
    assert_eq!(library.strokes(cx), drawn);
    library.press("note-draw", cx);
    assert!(library.erases_beneath("garden", cx));
}

#[gpui::test]
fn deleting_a_paragraph_leaves_its_ink_in_that_place(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    library.press("note-draw", cx);
    library.underline("Alex", cx);
    library.underline("Last", cx);
    library.press("note-draw", cx);
    let drawn = library.strokes(cx);
    library.focus(cx);
    place(&library.editor(cx), &format!("|{LONG}|"), cx);
    cx.simulate_keystrokes("backspace backspace");
    library.save(cx);
    assert_eq!(
        library.read("notes/walk.md", cx),
        "# Walk\n\nFirst.\n\nLast one.\n"
    );
    let blocks = |strokes: &[Value]| -> Vec<Value> {
        let blocks = strokes.iter().map(|stroke| stroke["pin"]["block"].clone());
        blocks.collect()
    };
    let left = library.strokes(cx);
    assert_eq!(blocks(&left), [2, 2], "{left:?}");

    // With nothing after it, the last paragraph takes the ink.
    place(&library.editor(cx), "|Last one.|", cx);
    cx.simulate_keystrokes("backspace backspace");
    library.save(cx);
    let left = library.strokes(cx);
    assert_eq!(blocks(&left), [1, 1], "{left:?}");

    // Undo brings the paragraphs back, and the ink belongs to them again.
    cx.simulate_keystrokes("cmd-z cmd-z cmd-z cmd-z");
    library.save(cx);
    assert_eq!(library.read("notes/walk.md", cx), walk());
    assert_eq!(library.strokes(cx), drawn);
    library.press("note-draw", cx);
    assert!(library.erases_beneath("Alex", cx));
    assert!(library.erases_beneath("Last", cx));
}

#[gpui::test]
fn an_outside_change_keeps_ink_on_unchanged_paragraphs(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    draw_on_garden(&library, cx);
    let changed = walk().replace("First.", "Another.\n\nAnd one more.");
    std::fs::write(library.path("notes/walk.md", cx), changed).unwrap();
    library.app.update(cx, |app, cx| app.check_open_note(cx));
    let moved = library.strokes(cx);
    assert_eq!((moved.len(), &moved[0]["pin"]["block"]), (1, &3.into()));
    library.press("note-draw", cx);
    assert!(library.erases_beneath("garden", cx));
}

/// Changes the ink file as a sync from another device does.
fn sync(library: &Library, change: DrawingChange, cx: &mut VisualTestContext) {
    let page = DrawingPage::Note("notes/walk".into());
    let client = library.session.client();
    client.edit_drawings(page, change).unwrap();
    library.app.update(cx, |app, cx| app.check_open_note(cx));
    library.settle(cx);
}

#[gpui::test]
fn ink_from_another_device_joins_the_ink_on_the_page(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    let drawn = draw_on_garden(&library, cx);
    // The other device drew the same line under the last paragraph.
    let mut other = drawn[0].clone();
    other["id"] = "ink-other".into();
    other["pin"] = serde_json::json!({"on": "text", "block": 3, "offset": 2});
    let put = vec![other.clone()];
    sync(
        &library,
        DrawingChange {
            put,
            remove: vec![],
        },
        cx,
    );
    assert_eq!(library.strokes(cx), [drawn[0].clone(), other]);
    library.press("note-draw", cx);
    assert!(library.erases_beneath("Last", cx));

    // It erased the other one, which must not come back with the next save.
    let id = drawn[0]["id"].as_str().unwrap().to_owned();
    sync(
        &library,
        DrawingChange {
            put: vec![],
            remove: vec![id],
        },
        cx,
    );
    library.press("note-ink-pen", cx);
    library.underline("First", cx);
    let left = library.strokes(cx);
    assert_eq!((left.len(), &left[0]["pin"]["block"]), (1, &1.into()));
    assert!(!library.erases_beneath("garden", cx));
}

#[gpui::test]
fn text_and_ink_moved_on_another_device_move_once(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    let mut moved = draw_on_garden(&library, cx);
    let changed = walk().replace("First.", "First.\n\nNew one.");
    std::fs::write(library.path("notes/walk.md", cx), changed).unwrap();
    moved[0]["pin"]["block"] = 3.into();
    let put = moved.clone();
    sync(
        &library,
        DrawingChange {
            put,
            remove: vec![],
        },
        cx,
    );
    assert_eq!(library.strokes(cx), moved);
    library.press("note-draw", cx);
    assert!(library.erases_beneath("garden", cx));
}

#[gpui::test]
fn ink_drawn_beside_unsaved_text_is_saved_with_it(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    add_paragraph(&library, cx);
    library.press("note-draw", cx);
    let line = library.beneath("garden", cx);
    drag(line, cx);
    library.go("notes/harbor", cx);
    library.settle(cx);
    assert!(library.read("notes/walk.md", cx).contains("New one."));
    let strokes = library.strokes(cx);
    assert_eq!((strokes.len(), &strokes[0]["pin"]["block"]), (1, &3.into()));
}

#[gpui::test]
fn a_damaged_drawing_file_does_not_keep_the_text_from_being_saved(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    draw_on_garden(&library, cx);
    let notes = library.path("castle-drawings/notes", cx);
    let file = std::fs::read_dir(notes)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    std::fs::write(&file, "{").unwrap();
    add_paragraph(&library, cx);
    library.save(cx);
    assert!(library.read("notes/walk.md", cx).contains("New one."));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{");
    assert!(cx.debug_bounds("feedback-toast").is_some());
    library.app.read_with(cx, |app, _| {
        assert!(!app.open_note.as_ref().unwrap().is_unsaved());
    });
}

#[gpui::test]
fn quitting_saves_the_text_and_the_ink_it_moved_together(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    draw_on_garden(&library, cx);
    add_paragraph(&library, cx);
    library
        .app
        .update(cx, |app, cx| app.save_before_quitting(cx));
    assert!(library.read("notes/walk.md", cx).contains("New one."));
    let page = DrawingPage::Note("notes/walk".into());
    let file = library.session.client().drawings(page).unwrap();
    assert_eq!(file.strokes[0]["pin"]["block"], 3);
}

/// Draws without letting anything else run.
fn draw_at_once([from, to]: [Point<Pixels>; 2], library: &Library, cx: &mut VisualTestContext) {
    let editor = library.editor(cx);
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            for (pointer, at) in [(Pointer::Down(None), from), (Pointer::Up, to)] {
                editor.draw(pointer, at, window, cx);
            }
        });
    });
}

fn saved_strokes(library: &Library) -> usize {
    let page = DrawingPage::Note("notes/walk".into());
    let file = library.session.client().drawings(page).unwrap();
    file.strokes.len()
}

#[gpui::test]
fn quitting_keeps_a_stroke_drawn_while_the_text_was_being_saved(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    add_paragraph(&library, cx);
    library.press("note-draw", cx);
    let line = library.beneath("garden", cx);
    library.app.update(cx, |app, cx| app.save_open_note(cx));
    draw_at_once(line, &library, cx);
    library
        .app
        .update(cx, |app, cx| app.save_before_quitting(cx));
    assert_eq!(saved_strokes(&library), 1);
}

#[gpui::test]
fn switching_projects_keeps_the_last_stroke(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    library.press("note-draw", cx);
    let line = library.beneath("garden", cx);
    draw_at_once(line, &library, cx);
    library.app.update(cx, |app, cx| {
        app.begin_library_switch("/nowhere/Other.castle".into(), cx);
        assert!(app.switching_library);
    });
    assert_eq!(saved_strokes(&library), 1);
}

#[gpui::test]
fn pencil_corrections_update_the_right_sample_before_one_undoable_save(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    library.press("note-draw", cx);
    let [from, to] = library.beneath("garden", cx);
    let editor = library.editor(cx);
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            crate::ui::ink::pencil::test_stroke(from, to, Pointer::Up, |event, at| {
                editor.draw(event, at, window, cx)
            });
        });
    });
    let strokes = library.strokes(cx);
    assert_eq!(strokes.len(), 1);
    assert_eq!(strokes[0]["nibs"], "a0002d00");
    cx.simulate_keystrokes("cmd-z");
    assert!(library.strokes(cx).is_empty());
    cx.simulate_keystrokes("cmd-shift-z");
    assert_eq!(library.strokes(cx), strokes);
}

#[gpui::test]
fn text_highlight_pins_each_word_and_undoes_in_one_step(cx: &mut TestAppContext) {
    let (library, cx) = open_in_app(&walk(), cx);
    library.press("note-draw", cx);
    library.press("note-ink-more-ink", cx);
    library.press("ink-smart", cx);
    let first = library.word("Alex", cx);
    let last = library.word("Sofia", cx);
    drag([first.center(), last.center()], cx);
    let marks = library.strokes(cx);
    assert_eq!(marks.len(), 3);
    for (stroke, word) in marks.iter().zip(["Alex", "and", "Sofia"]) {
        assert_eq!(stroke["kind"], "highlighter");
        assert_eq!(stroke["pin"]["offset"], LONG.find(word).unwrap());
    }
    cx.simulate_keystrokes("cmd-z");
    assert!(library.strokes(cx).is_empty());
    cx.simulate_keystrokes("cmd-shift-z");
    assert_eq!(library.strokes(cx), marks);
}
