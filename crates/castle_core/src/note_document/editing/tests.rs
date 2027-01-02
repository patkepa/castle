use std::time::{Duration, Instant};

use proptest::{prelude::*, sample::Index};

use super::*;
use crate::note_document::Atom;
use crate::note_document::tests::{is_odd, markdown_soup};

/// Stands for `|` while a note is read or written.
const CARET: char = '\u{e000}';

#[test]
fn typed_math_converts_on_the_closing_dollar_and_undo_restores_the_source() {
    for source in [
        r"$a_{i} + b_{j} = \sqrt{2}$",
        r"$$\sum_{n=0}^\infty x^n$$",
        "$$\n\\frac{1}{2}\n$$",
        r"$\text{\$10}$",
    ] {
        let mut editor = state("|");
        type_out(&mut editor, source);
        assert_eq!(
            editor.text_of(editor.selection.head),
            ATOM.to_string(),
            "{source}"
        );
        let written = editor.document.try_write().unwrap();
        assert!(
            written.contains(source.trim_matches('$').trim()),
            "{written}"
        );
        assert!(editor.undo());
        assert_eq!(editor.text_of(editor.selection.head), source);
        assert!(editor.document.try_write().is_ok());
    }
}

#[test]
fn prices_and_code_still_accept_typed_markdown_around_math() {
    let mut editor = state("|");
    type_out(&mut editor, "Cost $5-$10 for **tea**. Use `$x$` or $y$.");
    let text = editor.document.blocks()[0].text().unwrap();
    assert_eq!(
        text.text,
        format!("Cost $5-$10 for tea. Use $x$ or {ATOM}.")
    );
    assert!(matches!(&text.atoms[..], [Atom::Math { latex, .. }] if latex == "y"));
    assert_eq!(
        editor.document.try_write().unwrap(),
        "Cost $5-$10 for **tea**. Use `$x$` or $y$.\n"
    );
}

#[test]
fn display_math_keeps_its_own_lines_when_pasted_or_typed_around() {
    let formula = "$$\n\\begin{aligned}\nx &= 1 \\\\\ny &= 2\n\\end{aligned}\n$$";
    let mut editor = state("Before|After");
    editor.paste(formula);
    assert_eq!(
        editor.document.try_write().unwrap(),
        format!("Before\n\n{formula}\n\nAfter")
    );
    for (after, expected) in [
        (false, format!("Text\n\n{formula}")),
        (true, format!("{formula}\n\nText")),
    ] {
        let mut editor = EditorState::new(NoteDocument::read(formula));
        if after {
            let at = end_of(&editor.document.blocks[0]);
            editor.select(Selection::caret(at));
        }
        type_out(&mut editor, "Text");
        assert_eq!(editor.document.try_write().unwrap(), expected);
        assert!(editor.undo());
        assert_eq!(editor.document.try_write().unwrap(), formula);
    }
}

#[test]
fn copying_and_pasting_an_equation_preserves_its_source() {
    let mut editor = state("See |$x_{1}^2$| now");
    let copied = editor.cut().unwrap();
    assert_eq!(copied, "$x_{1}^2$");
    editor.paste(&copied);
    assert_eq!(editor.document.try_write().unwrap(), "See $x_{1}^2$ now");
}

#[test]
fn markdown_fields_keep_their_first_heading_and_dividers_without_file_metadata() {
    let mut field = EditorState::for_field("");
    let now = Instant::now();
    field.typed("# ", now);
    field.typed("Plan", now);
    assert_eq!(field.document().try_write().unwrap(), "# Plan");
    let source = "---\r\nKeep this\r\n---\r\n\r\n# Plan\r\n";
    let mut field = EditorState::for_field(source);
    assert!(matches!(
        field.document().blocks()[0].content(),
        Content::Divider
    ));
    let end = field.next(field.selection().head, Unit::Document, true);
    field.select(Selection::caret(end));
    field.typed(" A", now);
    assert_eq!(
        field.document().try_write().unwrap(),
        source.replace("Plan", "Plan A")
    );
    assert!(field.undo());
    assert_eq!(field.document().try_write().unwrap(), source);
}

#[test]
fn a_note_body_protects_only_the_heading_that_repeats_its_title() {
    let source = "# Alex\r\n\r\nMet at **lunch**.\r\n";
    let mut body = EditorState::for_note_body(source, "Alex");
    assert_eq!(body.text_of(body.selection().head), "Met at lunch.");
    body.select_all();
    body.paste("## Plans\n\n- Walk");
    assert_eq!(
        body.document().try_write().unwrap(),
        "# Alex\r\n\r\n## Plans\r\n\r\n- Walk\r\n"
    );
    assert!(body.undo());
    assert_eq!(body.document().try_write().unwrap(), source);

    for (source, text) in [
        ("# Alexandra\n", "Alexandra"),
        ("## Alex\n", "Alex"),
        ("# Alex\n", ""),
        ("", ""),
    ] {
        let body = EditorState::for_note_body(source, "Alex");
        assert_eq!(body.text_of(body.selection().head), text);
        assert_eq!(body.document().try_write().unwrap(), source);
    }
}

/// Reads a note with the caret at `|`, or the selection between two of them.
fn state(source: &str) -> EditorState {
    let mut state = EditorState::new(NoteDocument::read(&source.replace('|', "")));
    let marked = NoteDocument::read(&source.replace('|', &CARET.to_string()));
    let mut found = Vec::new();
    for (index, block) in marked.blocks.iter().enumerate() {
        for cell in leaves(block) {
            for (earlier, (offset, _)) in leaf_text(block, cell).match_indices(CARET).enumerate() {
                let already = if found.iter().any(|at: &Position| {
                    at.block == state.document.blocks[index].id && at.cell == cell
                }) {
                    earlier
                } else {
                    0
                };
                found.push(Position {
                    block: state.document.blocks[index].id,
                    cell,
                    offset: offset - already * CARET.len_utf8(),
                });
            }
        }
    }
    let anchor = *found.first().expect("a caret");
    state.select(Selection {
        anchor,
        head: *found.last().unwrap(),
    });
    state
}

/// The note as it would be written, with `|` where the selection ends.
fn show(state: &EditorState) -> String {
    let mut document = state.document.clone();
    let (start, end) = state.range();
    let mut put = |at: Position| {
        let block = document.block_mut(at.block).unwrap();
        replace_in(block, at.cell, at.offset..at.offset, &CARET.to_string());
    };
    if start != end {
        put(end);
    }
    put(start);
    let written = document.write().replace(CARET, "|");
    written.strip_suffix('\n').unwrap_or(&written).to_owned()
}

fn after(source: &str, change: impl FnOnce(&mut EditorState)) -> String {
    let mut state = state(source);
    change(&mut state);
    show(&state)
}

#[test]
fn typing_replaces_the_selection() {
    let now = Instant::now();
    for (source, expected) in [
        ("a |b| c", "a x| c"),
        ("a **b|c** d", "a **bx|c** d"),
        ("a **bc**| d", "a **bcx|** d"),
        ("a **|bc** d", "a x|**bc** d"),
        ("a [b](/c)| d", "a [b](/c)x| d"),
        ("```\na|b\n```", "```\nax|b\n```"),
        ("<div>\na|b\n</div>", "<div>\nax|b\n</div>"),
    ] {
        assert_eq!(after(source, |state| state.insert("x", now)), expected);
    }
    // Neither can hold more than one line.
    assert_eq!(
        after("# a|b", |state| state.insert("1\r\n2", now)),
        "# a1 2|b"
    );
    let mut state = EditorState::new(NoteDocument::read("| a |\n|-|\n| b |\n"));
    let block = state.document.blocks[0].id;
    let caret = Position {
        block,
        cell: Some((1, 0)),
        offset: 1,
    };
    state.select(Selection::caret(caret));
    state.insert("1\n2", now);
    assert_eq!(state.document.write(), "| a |\n|-|\n| b1 2 |\n");
}

#[test]
fn deleting_across_blocks_joins_what_is_left() {
    let now = Instant::now();
    let delete = |source: &str| after(source, |state| state.delete(state.selection().head, now));
    for (source, expected) in [
        ("a|bc|d", "a|d"),
        ("# He|ad\n\ntext\n\nmo|re", "# He|re"),
        ("a|b\n\n# c|d", "a|d"),
        ("# a|b\n\nc|d\ne", "# a|d e"),
        ("- a|b\n- c|d\n- e", "- a|d\n- e"),
        ("- a|b\n- c|d\n  - e\n- f", "- a|d\n  - e\n- f"),
        ("a|b\n\n- c|d\n\n  more\n- e", "a|d\n\nmore\n\n- e"),
        ("a|b\n\n> c|d\n>\n> e", "a|d\n\n> e"),
        ("a|b\n\n- > c|d\n  >\n  > e", "a|d\n\n> e"),
        (
            "a|b\n\n- c\n\n  ```\n  d|e\n  ```",
            "a|\n\n- ```\n  e\n  ```",
        ),
        ("```\na|b\n```\n\nc|d", "```\na|\n```\n\nd"),
        ("```\na|b\n```\n\ncd|\n\ne", "```\na|\n```\n\ne"),
        ("```\n|ab\n```\n\nc|d", "|d"),
        ("a|b\n\n```\nc|\n```\n\nd", "a|\n\nd"),
        ("|# not a heading\n\nb|", "|"),
        ("1. a|b\n2. c|d\n3. e", "1. a|d\n2. e"),
    ] {
        assert_eq!(delete(source), expected, "{source:?}");
    }
}

#[test]
fn deleting_everything_leaves_an_empty_paragraph() {
    let now = Instant::now();
    let mut state = EditorState::new(NoteDocument::read(
        "# A\n\n| b |\n|-|\n\n---\n\n```\nc\n```\n",
    ));
    state.select_all();
    state.delete(state.selection().head, now);
    assert_eq!(state.document.write(), "");
    assert_eq!(state.document.blocks.len(), 1);
    assert!(state.undo());
    assert_eq!(state.range().0.offset, 0);
    assert_ne!(state.range().0, state.range().1);
}

#[test]
fn deleting_part_of_a_table_empties_its_cells() {
    let now = Instant::now();
    let source = "a\n\n| b | c |\n|-|-|\n| d | e |\n\nf\n";
    let mut state = EditorState::new(NoteDocument::read(source));
    let table = state.document.blocks[1].id;
    let cell = |row, column, offset| Position {
        block: table,
        cell: Some((row, column)),
        offset,
    };
    state.select(Selection {
        anchor: cell(1, 0, 0),
        head: cell(0, 1, 0),
    });
    state.delete(state.selection().head, now);
    assert_eq!(
        state.document.write(),
        "a\n\n| b |  |\n|-|-|\n| d | e |\n\nf\n"
    );
    let last = state.document.blocks[2].id;
    state.select(Selection {
        anchor: cell(1, 1, 0),
        head: Position {
            block: last,
            cell: None,
            offset: 0,
        },
    });
    state.delete(state.selection().head, now);
    assert_eq!(
        state.document.write(),
        "a\n\n| b |  |\n|-|-|\n| d |  |\n\nf\n"
    );
}

#[test]
fn deleting_keeps_hidden_blocks() {
    let written = after("a|a\n\n[foo]: /y\n\nb|b", |state| {
        state.delete(state.selection().head, Instant::now());
    });
    assert_eq!(written, "a|b\n\n[foo]: /y");
}

#[test]
fn typing_becomes_one_undo_step_until_it_pauses() {
    let now = Instant::now();
    let later = now + Duration::from_millis(1500);
    let mut state = EditorState::new(NoteDocument::read(""));
    state.insert("a", now);
    state.insert("b", now + Duration::from_millis(500));
    state.insert("c", later);
    assert_eq!(show(&state), "abc|");
    assert!(state.undo());
    assert_eq!(show(&state), "ab|");
    assert!(state.undo());
    assert_eq!(show(&state), "|");
    assert!(!state.undo());
    assert!(state.redo());
    assert!(state.redo());
    assert!(!state.redo());
    assert_eq!(show(&state), "abc|");

    // Moving the caret, or deleting, starts another step.
    state.insert("d", later);
    state.select(state.selection());
    state.insert("e", later);
    let end = state.selection().head;
    let before = state.next(end, Unit::Character, false);
    state.delete(before, later);
    let before = state.next(before, Unit::Character, false);
    state.delete(before, later);
    for expected in ["abcde|", "abcd|", "abc|"] {
        assert!(state.undo());
        assert_eq!(show(&state), expected);
    }
    state.insert("x", later);
    assert!(!state.redo());
}

#[test]
fn moves_by_characters_words_and_blocks() {
    fn walk(source: &str, unit: Unit, forward: bool) -> Vec<String> {
        let mut state = state(source);
        let mut seen = Vec::new();
        loop {
            let from = state.selection().head;
            let to = state.next(from, unit, forward);
            if to == from {
                return seen;
            }
            state.select(Selection::caret(to));
            seen.push(show(&state));
        }
    }
    let family = "👩\u{200d}👩\u{200d}👧";
    assert_eq!(
        walk(&format!("|a{family}e\u{301}"), Unit::Character, true),
        [
            format!("a|{family}e\u{301}"),
            format!("a{family}|e\u{301}"),
            format!("a{family}e\u{301}|"),
        ]
    );
    assert_eq!(
        walk("a [[n]]\u{301}|", Unit::Character, false),
        [
            "a [[n]]|\u{301}",
            "a |[[n]]\u{301}",
            "a| [[n]]\u{301}",
            "|a [[n]]\u{301}"
        ]
    );
    assert_eq!(
        walk("|one two, three", Unit::Word, true),
        ["one| two, three", "one two|, three", "one two, three|"]
    );
    assert_eq!(
        walk("one two, three|", Unit::Word, false),
        ["one two, |three", "one |two, three", "|one two, three"]
    );
    let source = "|a\n\n---\n\n[foo]: /y\n\nb";
    assert_eq!(
        walk(source, Unit::Character, true),
        [
            "a|\n\n---\n\n[foo]: /y\n\nb",
            "a\n\n---\n\n[foo]: /y\n\n|b",
            "a\n\n---\n\n[foo]: /y\n\nb|"
        ]
    );
    assert_eq!(walk(source, Unit::Word, true).len(), 2);
    assert_eq!(
        walk("ab\n\ncd|", Unit::Block, false),
        ["ab\n\n|cd", "|ab\n\ncd"]
    );
    assert_eq!(walk("ab\n\ncd|", Unit::Document, false), ["|ab\n\ncd"]);
}

#[test]
fn skips_table_cells_beyond_the_last_column() {
    let mut state = EditorState::new(NoteDocument::read("| a |\n| - |\n| b | hidden |\n\nc\n"));
    let mut seen = Vec::new();
    for _ in 0..3 {
        let head = state.selection().head;
        seen.push(state.text_of(head).to_owned());
        let next = state.next(head, Unit::Block, true);
        state.select(Selection::caret(state.next(next, Unit::Character, true)));
    }
    assert_eq!(seen, ["a", "b", "c"]);
    assert!(state.document().write().contains("| b | hidden |"));
}

#[test]
fn moves_through_table_cells() {
    let mut state = EditorState::new(NoteDocument::read("| a | b |\n|-|-|\n| c |\n"));
    let mut at = state.selection().head;
    let mut cells = Vec::new();
    loop {
        cells.push((at.cell.unwrap(), at.offset));
        let next = state.next(at, Unit::Character, true);
        if next == at {
            break;
        }
        at = next;
    }
    assert_eq!(
        cells,
        [
            ((0, 0), 0),
            ((0, 0), 1),
            ((0, 1), 0),
            ((0, 1), 1),
            ((1, 0), 0),
            ((1, 0), 1),
            ((1, 1), 0),
        ]
    );
    state.select_all();
    assert_eq!(state.range().1, at);
}

#[test]
fn types_into_an_empty_note() {
    for source in ["", "---\ntitle: x\n---\n", "---\n\n[foo]: /y\n"] {
        let mut state = EditorState::new(NoteDocument::read(source));
        assert_eq!(state.document.write(), source);
        state.insert("x", Instant::now());
        let written = state.document.write();
        assert_eq!(written.strip_prefix(source).unwrap().trim(), "x");
    }
}

#[test]
fn reports_which_blocks_changed() {
    let now = Instant::now();
    let mut state = state("a\n\nb|c\n\nd|e\n\nf");
    assert_eq!(state.take_changes(), []);
    state.delete(state.selection().head, now);
    assert_eq!(state.take_changes(), [(1..3, 1)]);
    state.insert("x", now);
    assert_eq!(state.take_changes(), [(1..2, 1)]);
    state.undo();
    state.undo();
    assert_eq!(state.take_changes(), [(1..2, 1), (1..2, 2)]);
    assert_eq!(state.take_changes(), []);
}

/// Any place the caret can be.
fn some_position(state: &EditorState, block: Index, at: Index) -> Position {
    let places = state
        .document
        .blocks
        .iter()
        .flat_map(|block| leaves(block).into_iter().map(move |cell| (block, cell)))
        .collect::<Vec<_>>();
    let (block, cell) = places[block.index(places.len())];
    let text = leaf_text(block, cell);
    let ends = text
        .char_indices()
        .map(|(offset, _)| offset)
        .chain([text.len()])
        .collect::<Vec<_>>();
    Position {
        block: block.id,
        cell,
        offset: ends[at.index(ends.len())],
    }
}

fn read_for_editing(source: &str, titled: bool) -> EditorState {
    if titled {
        EditorState::for_note(source, "notes/a.md")
    } else {
        EditorState::new(NoteDocument::read(source))
    }
}

proptest! {
    #[test]
    fn undo_restores_the_selection_and_the_file(
        titled in any::<bool>(),
        source in markdown_soup(),
        edits in prop::collection::vec(
            (0..3u8, any::<[Index; 4]>(), r"[ a*\n#é]{0,3}", 0..2000u64),
            1..=20,
        ),
    ) {
        let mut now = Instant::now();
        let source = if titled { format!("# Mine\n\n{source}") } else { source };
        let mut state = read_for_editing(&source, titled);
        prop_assert_eq!(state.document.write(), &source[..]);
        for (kind, [a, b, c, d], text, pause) in edits {
            now += Duration::from_millis(pause);
            match kind {
                0 => state.insert(&text, now),
                1 => {
                    let anchor = some_position(&state, a, b);
                    let head = some_position(&state, c, d);
                    state.select(Selection { anchor, head });
                }
                _ => {
                    let to = some_position(&state, a, b);
                    state.delete(to, now);
                }
            }
            let (start, end) = state.range();
            for at in [start, end] {
                prop_assert!(state.text_of(at).is_char_boundary(at.offset));
            }
        }
        let last = state.document.write();
        let selection = state.selection();
        let mut steps = 0;
        while state.undo() {
            steps += 1;
        }
        prop_assert_eq!(state.document.write(), &source[..]);
        for _ in 0..steps {
            prop_assert!(state.redo());
        }
        prop_assert!(!state.redo());
        prop_assert_eq!(state.document.write(), last);
        if steps > 0 {
            prop_assert!(state.text_of(selection.head).len() >= selection.head.offset);
        }
    }
}

fn table(cases: &[(&str, &str)], change: impl Fn(&mut EditorState)) {
    for (source, expected) in cases {
        let mut state = state(source);
        let before = state.document.write();
        change(&mut state);
        assert_eq!(show(&state), *expected, "{source:?}");
        while state.undo() {}
        assert_eq!(state.document.write(), before, "undo {source:?}");
    }
}

#[test]
fn enter_continues_the_block_it_is_in() {
    table(
        &[
            ("a|b", "a\n\n|b"),
            ("a |b", "a\n\n|b"),
            ("a **b|c**", "a **b**\n\n|**c**"),
            ("a|b|c", "a\n\n|c"),
            ("# a|", "# a\n\n|"),
            ("# a|b", "# a\n\n# |b"),
            ("# |a", "# |a"),
            ("- a|", "- a\n- |"),
            ("* a|b", "* a\n* |b"),
            ("*\t- a|b", "* - a\n  - |b"),
            ("- [x] a|", "- [x] a\n- [ ] |"),
            ("1. a|\n2. b", "1. a\n2. |\n3. b"),
            ("1. a|\n1. b", "1. a\n1. |\n1. b"),
            ("1. a|", "1. a\n2. |"),
            (
                "3) a|\n4) b\n   - c\n5) d",
                "3) a\n4) |\n5) b\n   - c\n6) d",
            ),
            ("- a|b\n  - c", "- a\n- |b\n  - c"),
            ("- a\n\n  b|", "- a\n\n  b\n- |"),
            ("> a|", "> a\n>\n> |"),
            ("- > a|b", "- > a\n  >\n  > |b"),
        ],
        EditorState::enter,
    );
    // At the start of a block, it makes room above without touching the text.
    let mut state = state("- *\\$a*\n\n|b  c\n");
    state.enter();
    assert_eq!(state.document.blocks.len(), 3);
    assert_eq!(leaf_text(&state.document.blocks[1], None), "");
    assert_eq!(state.selection.head.block, state.document.blocks[2].id);
    assert_eq!(state.document.write(), "- *\\$a*\n\nb  c\n");
    assert_eq!(after("- |a", EditorState::enter), "-\n- |a");
}

#[test]
fn enter_on_an_empty_line_leaves_the_list_or_quote() {
    table(
        &[
            ("- a\n- |", "- a\n\n|"),
            ("- a\n- |\n- b", "- a\n\n|\n\n- b"),
        ],
        EditorState::enter,
    );
    for (source, expected) in [
        ("- a|\n", "- a\n\nb|"),
        ("- a\n  - c|\n", "- a\n  - c\n- b|"),
        ("- [x] a\n  - c|\n", "- [x] a\n  - c\n- [ ] b|"),
        (
            "1. a\n   - c|\n   - d\n2. e\n",
            "1. a\n   - c\n2. b|\n   - d\n3. e",
        ),
        ("> a|\n>\n> c\n", "> a\n\nb|\n\n> c"),
        ("- > a|\n", "- > a\n\n  b|"),
        ("- a\n\n  c|\n- d\n", "- a\n\n  c\n\nb|\n\n- d"),
    ] {
        let mut state = state(source);
        state.enter();
        state.enter();
        state.insert("b", Instant::now());
        assert_eq!(show(&state), expected);
    }
}

#[test]
fn enter_in_code_keeps_the_indentation_and_leaves_from_an_empty_last_line() {
    table(
        &[
            ("```\n  a|b\n```", "```\n  a\n  |b\n```"),
            ("```\n|a\n```", "```\n\n|a\n```"),
            ("<div>|\n</div>", "<div>\n|\n</div>"),
        ],
        EditorState::enter,
    );
    let mut state = state("- ```\n  a|\n  ```\n- b\n");
    state.enter();
    assert_eq!(state.text_of(state.selection.head), "a\n");
    state.enter();
    assert_eq!(show(&state), "- ```\n  a\n  ```\n\n  |\n- b");
}

#[test]
fn enter_in_a_table_moves_down() {
    let mut state = EditorState::new(NoteDocument::read("| a | b |\n|-|-|\n| c | d |\n"));
    let cell = |row, column, offset| Position {
        cell: Some((row, column)),
        offset,
        ..state.selection.head
    };
    let (from, below) = (cell(0, 1, 0), cell(1, 1, 1));
    state.select(Selection::caret(from));
    state.enter();
    assert_eq!(state.selection.head, below);
    state.enter();
    assert_eq!(state.document.blocks.len(), 2);
    assert_eq!(state.selection.head.block, state.document.blocks[1].id);
    assert_eq!(state.document.write(), "| a | b |\n|-|-|\n| c | d |\n");
}

#[test]
fn shift_enter_adds_a_line_break() {
    table(
        &[
            ("a|b", "a\n|b"),
            ("- a|b", "- a\n  |b"),
            ("# a|b", "# a\n\n# |b"),
            ("```\n  a|\n```", "```\n  a\n|\n```"),
        ],
        EditorState::line_break,
    );
}

#[test]
fn backspace_first_removes_the_formatting_then_joins() {
    let back = |state: &mut EditorState| state.backspace(Unit::Character, Instant::now());
    table(
        &[
            ("a|b", "|b"),
            ("a|b|c", "a|c"),
            ("# |a", "|a"),
            ("- |a", "|a"),
            ("- |a\n  - b\n\n  c", "|a\n\n- b\n\nc"),
            ("- a\n  - |b", "- a\n\n  |b"),
            ("- a\n\n  |b", "- a|b"),
            ("> |a", "|a"),
            ("> |a\n>\n> b", "|a\n\n> b"),
            ("> a\n>\n> |b", "> a|b"),
            ("b\n\n|a", "b|a"),
            ("# b\n\n|a", "# b|a"),
            ("- b\n- |a", "- b\n\n|a"),
            ("- b\n\n|a", "- b|a"),
            ("a\n\n---\n\n|b", "a\n\n|b"),
            ("a\n\n---\n\n[foo]: /y\n\n|b", "a\n\n[foo]: /y\n\n|b"),
            ("a\n\n[foo]: /y\n\n|b", "a|b\n\n[foo]: /y"),
            ("```\nx\n```\n\n|b", "```\nx|\n```\n\nb"),
            ("|a", "|a"),
        ],
        back,
    );
    // An empty paragraph goes instead of what is around it.
    let mut state = state("```\nx\n```\n\na|\n");
    back(&mut state);
    back(&mut state);
    assert_eq!(state.document.blocks.len(), 1);
    assert_eq!(show(&state), "```\nx|\n```");
    let mut state = self::state("a\n\n|b  c\n");
    state.enter();
    assert_eq!(state.document.blocks.len(), 3);
    back(&mut state);
    assert_eq!(state.document.blocks.len(), 2);
    assert_eq!(show(&state), "a\n\n|b  c");
}

#[test]
fn deletes_words_and_joins_what_follows() {
    let now = Instant::now();
    table(&[("a bc de|f", "a bc |f"), ("a b|c", "a |c")], |state| {
        state.backspace(Unit::Word, now);
    });
    table(
        &[
            ("a|b", "a|"),
            ("a|\n\n# b", "a|b"),
            ("a|\n\n- b\n  - c", "a|b\n\n- c"),
            ("a|\n\n---\n\nb", "a|\n\nb"),
            ("a|\n\n```\nx\n```", "a|\n\n```\nx\n```"),
            ("a|", "a|"),
        ],
        |state| state.delete_forward(Unit::Character, now),
    );
}

#[test]
fn tab_moves_an_item_with_everything_in_it() {
    let source = "- a\n- |b\n  - c\n";
    let mut state = state(source);
    assert!(state.indent(false));
    assert_eq!(show(&state), "- a\n  - |b\n    - c");
    assert!(!state.indent(false));
    assert!(state.indent(true));
    assert_eq!(state.document.write(), source.replace('|', ""));
    assert!(!state.indent(true));

    let unchanged = |source: &str, outdent| {
        let mut state = self::state(source);
        assert!(!state.indent(outdent), "{source:?}");
        assert_eq!(show(&state), source);
    };
    unchanged("- |a", false);
    unchanged("|a", false);
    unchanged("- a\n\n|b", false);

    table(
        &[
            ("- a\n- |b\n- c\n- d|", "- a\n  - |b\n  - c\n  - d|"),
            ("1. a\n2. |b\n3. c", "1. a\n   1. |b\n2. c"),
            (
                "1. a\n   1. x\n2. |b\n3. c",
                "1. a\n   1. x\n   2. |b\n2. c",
            ),
            ("- a\n  * x\n- |b", "- a\n  * x\n  * |b"),
            ("- a\n- b|\n\n  more", "- a\n  - b|\n\n    more"),
        ],
        |state| assert!(state.indent(false)),
    );
    table(
        &[
            ("1. a\n   - |b\n   - c\n2. d", "1. a\n2. |b\n   - c\n3. d"),
            ("- [x] a\n  - |b", "- [x] a\n- [ ] |b"),
        ],
        |state| assert!(state.indent(true)),
    );
}

#[test]
fn tab_indents_code_and_moves_between_cells() {
    table(
        &[
            ("```\na|b\n```", "```\na    |b\n```"),
            ("```\n\ta|b\n```", "```\n\ta\t|b\n```"),
            ("```\na|b\n\nc|\n```", "```\n    a|b\n\n    c|\n```"),
            (
                "- x\n\n    ```\n    |a\n    ```",
                "- x\n\n  ```\n      |a\n  ```",
            ),
        ],
        |state| assert!(state.indent(false)),
    );
    table(
        &[
            ("```\n      a|b\n```", "```\n  a|b\n```"),
            ("```\n\ta|\n b|\n```", "```\na|\nb|\n```"),
        ],
        |state| assert!(state.indent(true)),
    );
    let mut state = EditorState::new(NoteDocument::read("| a | b |\n|-|-|\n| c | d |\n"));
    let mut seen = vec![state.selection.head.cell];
    for _ in 0..4 {
        assert!(state.indent(false));
        seen.push(state.selection.head.cell);
    }
    assert!(state.indent(true));
    seen.push(state.selection.head.cell);
    assert_eq!(
        seen.into_iter().flatten().collect::<Vec<_>>(),
        [(0, 0), (0, 1), (1, 0), (1, 1), (1, 1), (1, 0)]
    );
}

#[test]
fn changes_the_type_of_every_selected_block() {
    let set = |kind: BlockKind, cases: &[(&str, &str)]| {
        table(cases, |state| state.set_block(kind));
    };
    set(
        BlockKind::Heading(2),
        &[
            ("a|b", "## a|b"),
            ("|a\n\n# b|", "## |a\n\n## b|"),
            ("## a|", "a|"),
            ("- [ ] a|\n  - b", "## a|\n\n- b"),
            ("> a|", "> ## a|"),
        ],
    );
    set(
        BlockKind::Paragraph,
        &[
            ("# a|", "a|"),
            ("- |a\n- b|", "|a\n\nb|"),
            ("```\na|\n\nb\n```", "a|\n\nb"),
        ],
    );
    set(
        BlockKind::Bullets,
        &[
            ("a|", "- a|"),
            ("# |a\n\nb|", "- |a\n- b|"),
            ("- |a\n- b|", "|a\n\nb|"),
            ("1. |a\n2. b|", "- |a\n- b|"),
            ("- [x] a|", "- a|"),
            ("* x\n\na|", "* x\n* a|"),
        ],
    );
    set(
        BlockKind::Numbers,
        &[
            ("|a\n\nb|", "1. |a\n2. b|"),
            ("1. x\n\na|", "1. x\n2. a|"),
            ("- |a\n  - c\n- b|", "1. |a\n   1. c\n2. b|"),
        ],
    );
    set(
        BlockKind::Checklist,
        &[("a|", "- [ ] a|"), ("- |a\n- [x] b|", "- [ ] |a\n- [x] b|")],
    );
    set(
        BlockKind::Quote,
        &[
            ("|a\n\nb|", "> |a\n>\n> b|"),
            ("> |a\n>\n> b|", "|a\n\nb|"),
            ("- a|\n  - b\n- c", "> - a|\n>   - b\n\n- c"),
        ],
    );
    set(
        BlockKind::Code,
        &[
            ("a **b|**\nc [[n]]", "```\na b|\nc [[n]]\n```"),
            ("|a\n\nb|", "```\n|a\nb|\n```"),
            ("```\n|a\n```", "|a"),
            ("- \ta|", "- ```\n  a|\n  ```"),
        ],
    );
}

#[test]
fn ticks_a_box_without_moving_the_caret() {
    let mut state = state("- [ ] a \\$\n- [x] b\n\nc|\n");
    let caret = state.selection();
    let (first, second) = (state.document.blocks[0].id, state.document.blocks[1].id);
    state.toggle_checked(first);
    state.toggle_checked(second);
    assert_eq!(state.document.write(), "- [x] a \\$\n- [ ] b\n\nc\n");
    assert_eq!(state.selection(), caret);
    assert!(state.undo());
    assert_eq!(state.document.write(), "- [x] a \\$\n- [x] b\n\nc\n");
}

#[test]
fn renumbers_only_what_the_edit_touched() {
    let source = "1. \\$a|\n2. \\$b\n3. c\n   text\n\nx\n\n4. d\n7. e\n";
    let mut state = state(source);
    state.enter();
    assert_eq!(
        state.document.write(),
        "1. \\$a\n2.\n3. \\$b\n4. c\n   text\n\nx\n\n4. d\n7. e\n"
    );
    assert_eq!(
        after("9. a|\n10. b\n\n    more", EditorState::enter),
        "9. a\n10. |\n11. b\n\n    more"
    );
}

#[derive(Clone, Debug)]
enum Edit {
    Select([Index; 4]),
    Insert(String),
    Enter,
    LineBreak,
    Backspace(Unit),
    DeleteForward(Unit),
    Type(&'static str),
    Indent(bool),
    Set(BlockKind),
    Toggle(MarkKind),
    Link(&'static str),
    Cut,
    Paste(&'static str),
    Check(Index),
    Room(bool),
    AddTable,
    AddDivider,
    AddRow(bool),
    AddColumn(bool),
    RemoveRow,
    RemoveColumn,
    Align,
    AddImage,
}

fn some_edit() -> impl Strategy<Value = Edit> {
    let unit = prop::sample::select(vec![Unit::Character, Unit::Word]);
    let kind = prop::sample::select(vec![
        BlockKind::Paragraph,
        BlockKind::Heading(2),
        BlockKind::Bullets,
        BlockKind::Numbers,
        BlockKind::Checklist,
        BlockKind::Quote,
        BlockKind::Code,
    ]);
    prop_oneof![
        4 => any::<[Index; 4]>().prop_map(Edit::Select),
        2 => r"[ a*\n#é]{0,3}".prop_map(Edit::Insert),
        3 => Just(Edit::Enter),
        1 => Just(Edit::LineBreak),
        2 => unit.clone().prop_map(Edit::Backspace),
        1 => unit.prop_map(Edit::DeleteForward),
        3 => prop::sample::select(vec![
            "# ", "- ", "3. ", "[ ] ", "[x] ", "> ", "**b**", "*i*", "_a_", "~~s~~", "`c`", "*", "`",
            "***", "[a](/x)", ")", "[^1]", "---\n", "```\n", "```rust\n", " ",
        ]).prop_map(Edit::Type),
        2 => any::<bool>().prop_map(Edit::Indent),
        2 => kind.prop_map(Edit::Set),
        2 => prop::sample::select(FORMATS.to_vec()).prop_map(Edit::Toggle),
        1 => prop::sample::select(vec!["/x", "https://e.com", ""]).prop_map(Edit::Link),
        1 => any::<Index>().prop_map(Edit::Check),
        1 => Just(Edit::Cut),
        1 => any::<bool>().prop_map(Edit::Room),
        2 => prop::sample::select(vec![Edit::AddTable, Edit::AddDivider, Edit::AddImage]),
        2 => prop::sample::select(vec![
            Edit::AddRow(true),Edit::AddRow(false),Edit::AddColumn(true),Edit::AddColumn(false),
            Edit::RemoveRow,Edit::RemoveColumn,Edit::Align,
        ]),
        2 => prop::sample::select(vec![
            "x", " **x** ", "x\n\ny", "- x\n- y", "1. x\n   - y\n2. z", "> x\n>\n> - y",
            "# x\n\ny\n", "```\nx\n```", "---", "| a | b |\n|-|-|\n| c | d |", "- [x] y\n- [ ] z",
            "[^1]: x\n\ny[^1]", "<!-- x -->", "https://e.com", "[a][b]\n\n[b]: /x", "a\\\nb",
        ]).prop_map(Edit::Paste),
    ]
}

fn apply(state: &mut EditorState, edit: &Edit, now: Instant) {
    match edit {
        Edit::Select([a, b, c, d]) => {
            let anchor = some_position(state, *a, *b);
            // Carets are more common than selections.
            let is_caret = d.index(3) > 0;
            let head = some_position(state, *c, *d);
            state.select(Selection {
                anchor,
                head: if is_caret { anchor } else { head },
            });
        }
        Edit::Insert(text) => state.insert(text, now),
        Edit::Enter => state.enter(),
        Edit::LineBreak => state.line_break(),
        Edit::Type(text) => type_out(state, text),
        Edit::Backspace(unit) => state.backspace(*unit, now),
        Edit::DeleteForward(unit) => state.delete_forward(*unit, now),
        Edit::Indent(outdent) => {
            state.indent(*outdent);
        }
        Edit::Set(kind) => state.set_block(*kind),
        Edit::AddTable => state.insert_table(),
        Edit::AddDivider => state.insert_divider(),
        Edit::AddRow(after) => state.insert_table_row(*after),
        Edit::AddColumn(after) => state.insert_table_column(*after),
        Edit::RemoveRow => state.remove_table_row(),
        Edit::RemoveColumn => state.remove_table_column(),
        Edit::Align => state.align_table_column(crate::note_document::Alignment::Center),
        Edit::AddImage => state.replace_with_atom(crate::note_document::Atom::Image {
            alt: "Lake".into(),
            address: "/assets/a.png".into(),
            title: None,
        }),
        Edit::Toggle(kind) => state.toggle(kind.clone()),
        Edit::Link(address) => state.link(address),
        Edit::Cut => {
            state.cut();
        }
        Edit::Paste(text) => state.paste(text),
        Edit::Room(below) => {
            state.make_room(*below);
        }
        Edit::Check(block) => {
            let blocks = &state.document.blocks;
            let id = blocks[block.index(blocks.len())].id;
            state.toggle_checked(id);
        }
    }
}

proptest! {
    #[test]
    fn every_structure_change_can_be_undone(
        titled in any::<bool>(),
        source in markdown_soup(),
        edits in prop::collection::vec(some_edit(), 1..=20),
    ) {
        let now = Instant::now();
        let source = if titled { format!("# Mine\n\n{source}") } else { source };
        let mut state = read_for_editing(&source, titled);
        for edit in &edits {
            apply(&mut state, edit, now);
            let (start, end) = state.range();
            for at in [start, end] {
                prop_assert!(state.document.index_of(at.block).is_some());
                prop_assert!(state.text_of(at).is_char_boundary(at.offset));
            }
            let mut before: &[Container] = &[];
            for block in &state.document.blocks {
                prop_assert_eq!(begins_anew(&block.containers, before), None);
                before = &block.containers;
            }
        }
        let is_odd = is_odd(&state.document);
        match state.document.try_write() {
            _ if is_odd => {}
            Ok(written) => prop_assert!(
                state.document.same_content(&read_for_editing(&written, titled).document),
                "{written:?}"
            ),
            Err(written) => prop_assert!(false, "inexact {written:?}"),
        }
        while state.undo() {}
        prop_assert_eq!(state.document.write(), &source[..]);
    }
}

/// Types one character at a time, as a keyboard does.
fn type_out(state: &mut EditorState, text: &str) {
    let now = Instant::now();
    for character in text.chars() {
        match character {
            '\n' => state.enter(),
            _ => state.typed(&character.to_string(), now),
        }
    }
}

/// `(note, typed, note with the conversion, note after one undo)`
fn converts(cases: &[(&str, &str, &str, &str)]) {
    for (source, typed, expected, literal) in cases {
        let mut state = state(source);
        let before = state.document.write();
        type_out(&mut state, typed);
        assert_eq!(show(&state), *expected, "{source:?} {typed:?}");
        assert!(state.undo());
        assert_eq!(show(&state), *literal, "undo {typed:?}");
        type_out(&mut state, "x");
        assert_eq!(
            show(&state),
            literal.replace('|', "x|"),
            "x after {typed:?}"
        );
        while state.undo() {}
        assert_eq!(state.document.write(), before);
        while state.redo() {}
        assert_eq!(show(&state), literal.replace('|', "x|"));
    }
}

fn stays(cases: &[(&str, &str, &str)]) {
    for (source, typed, expected) in cases {
        let mut state = state(source);
        type_out(&mut state, typed);
        assert_eq!(show(&state), *expected, "{source:?} {typed:?}");
    }
}

#[test]
fn converts_block_markdown_after_its_space() {
    converts(&[
        ("|b", "# ", "# |b", "\\# |b"),
        ("|b", "###### ", "###### |b", "\\###### |b"),
        ("|b", "- ", "- |b", "\\- |b"),
        ("|b", "* ", "* |b", "\\* |b"),
        ("|b", "1. ", "1. |b", "1\\. |b"),
        ("|b", "3. ", "3. |b", "3\\. |b"),
        ("|b", "[ ] ", "- [ ] |b", "[ ] |b"),
        ("|b", "[x] ", "- [x] |b", "[x] |b"),
        ("|b", "> ", "> |b", "\\> |b"),
        ("- |b", "[ ] ", "- [ ] |b", "- \\[ ] |b"),
        ("2. |b", "[X] ", "2. [x] |b", "2. \\[X] |b"),
        ("* a\n\n|b", "- ", "* a\n* |b", "* a\n\n\\- |b"),
        ("4. a\n\n|b", "1. ", "4. a\n5. |b", "4. a\n\n1\\. |b"),
        ("> |b", "- ", "> - |b", "> \\- |b"),
        ("- a\n\n  |b", "- ", "- a\n  - |b", "- a\n\n  \\- |b"),
    ]);
    stays(&[
        ("a|", " # ", "a # |"),
        ("a\nb|", "- ", "a\nb- |"),
        ("# |b", "- ", "# - |b"),
        ("# |b", "# ", "# \\# |b"),
        ("- |b", "- ", "- \\- |b"),
        ("- |b", "# ", "- \\# |b"),
        ("|b", "####### ", "####### |b"),
        ("|b", "1.", "1.|b"),
    ]);
}

#[test]
fn the_third_dash_makes_a_divider_and_leaves_one_paragraph_below() {
    for finish in ["", " ", "\n"] {
        let mut editor = state("Before|");
        type_out(&mut editor, "\n---");
        assert_eq!(editor.document.blocks[1].shape(), Shape::Divider);
        assert_eq!(editor.selection.head, start_of(&editor.document.blocks[2]));
        type_out(&mut editor, finish);
        type_out(&mut editor, "After");
        let written = editor.document.try_write().unwrap();
        assert_eq!(written.trim_end(), "Before\n\n---\n\nAfter");
        assert!(editor.document.same_content(&NoteDocument::read(&written)));
    }
}

#[test]
fn three_dashes_stay_literal_in_text_and_code() {
    for source in ["Before |", "|after", "```\n|\n```", "- [ ] |task"] {
        let mut editor = state(source);
        type_out(&mut editor, "---");
        assert_eq!(editor.document.blocks.len(), 1);
        assert!(editor.text_of(editor.selection.head).contains("---"));
    }
}

#[test]
fn converts_a_fence_and_a_divider_on_enter() {
    for (source, typed, expected, literal) in [
        ("a\n\nb|", "```rust\n", None, None),
        (
            "|",
            "```rust\n",
            Some("```rust\n|\n```"),
            Some("\\```rust|"),
        ),
        ("|", "```\n", Some("```\n|\n```"), Some("\\```|")),
        ("- |b", "```c++\n", None, None),
        ("> a\n>\n> |b", "", None, None),
        ("|", "---\n", Some("***\n\n|"), Some("---|")),
        ("a\n\n|", "---\n", Some("a\n\n---\n\n|"), Some("a\n\n---|")),
    ] {
        let mut state = if source == "|" || source.ends_with("\n|") {
            // An empty paragraph is not in the file.
            let mut state = EditorState::new(NoteDocument::read(source.trim_end_matches('|')));
            if source != "|" {
                state.select(Selection::caret(end_of(&state.document.blocks[0])));
                state.enter();
            }
            state
        } else {
            self::state(source)
        };
        let count = state.document.blocks.len();
        type_out(&mut state, typed);
        let (Some(expected), Some(literal)) = (expected, literal) else {
            let is_text = |block: &Block| block.text().is_some();
            assert!(state.document.blocks.iter().all(is_text), "{source:?}");
            continue;
        };
        let shown = |state: &EditorState| {
            let mut state = state.clone();
            state.insert(&CARET.to_string(), Instant::now());
            state.document.write().trim_end().replace(CARET, "|")
        };
        assert_eq!(shown(&state), expected);
        assert!(state.undo());
        assert_eq!(state.document.blocks.len(), count);
        assert_eq!(shown(&state), literal);
        // It stays as it is, even if Enter is pressed again.
        type_out(&mut state, "\n");
        assert_eq!(state.document.blocks.len(), count + 1);
        assert!(
            state
                .document
                .blocks
                .iter()
                .all(|block| block.text().is_some())
        );
    }
}

#[test]
fn converts_inline_markdown_when_it_closes() {
    converts(&[
        ("|", "a **b**", "a **b|**", "a \\*\\*b\\*\\*|"),
        ("|", "a *b*", "a *b|*", "a \\*b\\*|"),
        ("|", "a _b_", "a *b|*", "a _b_|"),
        (
            "|",
            "a ***b c***",
            "a ***b c|***",
            "a \\*\\*\\*b c\\*\\*\\*|",
        ),
        ("|", "a ~~b~~", "a ~~b|~~", "a \\~\\~b\\~\\~|"),
        ("|", "a `b`", "a `b|`", "a \\`b\\`|"),
        ("|", "a [b](/x)", "a [b](/x)|", "a \\[b](/x)|"),
        ("|", "[b](/x_(y))", "[b](</x_(y)>)|", "\\[b](/x_(y))|"),
        ("# |", "**b**", "# **b|**", "# \\*\\*b\\*\\*|"),
        ("**a|b**", "*c*", "**a*c|*b**", "**a\\*c\\*|b**"),
        ("a|", " `**b**`", "a **`b|`**", "a \\`**b**\\`|"),
    ]);
    stays(&[
        ("|", "a 2 * 3 *", "a 2 * 3 *|"),
        ("|", "snake_case_", "snake_case_|"),
        ("|", "a ** b**", "a ** b**|"),
        ("|", "a **", "a **|"),
        ("|", "a ****", "a ****|"),
        ("|", "a \\*b*", "a \\\\\\*b\\*|"),
        ("|", "a ![b](/x)", "a !\\[b](/x)|"),
        ("|", "a ~b~", "a \\~b\\~|"),
    ]);
}

#[test]
fn text_after_a_conversion_is_plain() {
    stays(&[
        ("|", "**b**c", "**b**c|"),
        ("|", "`b` c", "`b` c|"),
        ("|", "[b](/x)c", "[b](/x)c|"),
        ("|", "**b** *c*d", "**b** *c*d|"),
        ("**a|b**", "*c*d", "**a*c*d|b**"),
    ]);
}

#[test]
fn nothing_converts_in_code() {
    stays(&[
        ("```\n|\n```", "# **b** ", "```\n# **b** |\n```"),
        ("a `b|c`", "**d**", "a `b**d**|c`"),
        ("`#|b`", " ", "`# |b`"),
    ]);
}

#[test]
fn typing_a_footnote_that_exists_links_to_it() {
    converts(&[
        (
            "a|\n\n[^1]: x",
            "[^1]",
            "a[^1]|\n\n[^1]: x",
            "a\\[^1]|\n\n[^1]: x",
        ),
        (
            "a|\n\n[^Bc]: x",
            "[^bC]",
            "a[^bC]|\n\n[^Bc]: x",
            "a\\[^bC]|\n\n[^Bc]: x",
        ),
    ]);
    stays(&[
        ("a|", "[^1]", "a[^1]|"),
        // A footnote is a link itself.
        (
            "[a|b](/x)\n\n[^1]: x",
            "[^1]",
            "[a\\[^1\\]|b](/x)\n\n[^1]: x",
        ),
        ("a|\n\n[^1]: x", "[b[^1]](/x)", "a[b[^1]](/x)|\n\n[^1]: x"),
        ("a|\n\n[^1]: x", "[^2]", "a[^2]|\n\n[^1]: x"),
    ]);
}

#[test]
fn toggling_covers_the_whole_selection_first() {
    let toggled = |source: &str, kind: MarkKind, times: usize| {
        let mut state = state(source);
        for _ in 0..times {
            state.toggle(kind.clone());
        }
        show(&state)
    };
    let bold = || MarkKind::Bold;
    assert_eq!(toggled("a **b|c** d|", bold(), 1), "a **b|c d|**");
    assert_eq!(toggled("a **b|c** d|", bold(), 2), "a **b|**c d|");
    assert_eq!(toggled("a |b |c", bold(), 1), "a |**b** |c");
    assert_eq!(toggled("|a|", MarkKind::Italic, 1), "|*a|*");
    assert_eq!(toggled("|a| b", MarkKind::Strike, 1), "|~~a|~~ b");
    let mut state = state("a **b|c** d|");
    assert!(!state.is_on(&bold()));
    state.toggle(bold());
    assert!(state.is_on(&bold()));
    assert!(state.undo());
    assert_eq!(show(&state), "a **b|c** d|");
}

#[test]
fn toggling_works_across_blocks_and_skips_code() {
    let source = "a b\n\n```\nc\n```\n\n| d | e |\n|-|-|\n| f | g |\n\n# hi\n";
    let mut state = EditorState::new(NoteDocument::read(source));
    let at = |block: usize, offset| Position {
        offset,
        ..start_of(&state.document.blocks[block])
    };
    let (anchor, head) = (at(0, 2), at(3, 1));
    state.select(Selection { anchor, head });
    state.toggle(MarkKind::Bold);
    assert!(state.is_on(&MarkKind::Bold));
    assert_eq!(
        state.document.write(),
        "a **b**\n\n```\nc\n```\n\n| **d** | **e** |\n|-|-|\n| **f** | **g** |\n\n# **h**i\n"
    );
    state.toggle(MarkKind::Bold);
    assert_eq!(
        state.document.write(),
        "a b\n\n```\nc\n```\n\n| d | e |\n|-|-|\n| f | g |\n\n# hi\n"
    );
    let mut state = self::state("```\n|a|\n```\n");
    state.toggle(MarkKind::Bold);
    assert_eq!(show(&state), "```\n|a|\n```");
}

#[test]
fn toggling_without_a_selection_applies_to_the_next_text() {
    let now = Instant::now();
    let mut state = state("a|b");
    state.toggle(MarkKind::Bold);
    assert!(state.is_on(&MarkKind::Bold));
    state.insert("x", now);
    state.insert("y", now);
    assert_eq!(show(&state), "a**xy|**b");
    state.toggle(MarkKind::Bold);
    state.toggle(MarkKind::Italic);
    state.insert("z", now);
    assert_eq!(show(&state), "a**xy***z|*b");

    let mut state = self::state("a|b");
    state.toggle(MarkKind::Bold);
    let caret = state.selection();
    state.select(caret);
    assert!(!state.is_on(&MarkKind::Bold));
    state.insert("x", now);
    assert_eq!(show(&state), "ax|b");
    let state = self::state("a **|b** c");
    assert!(!state.is_on(&MarkKind::Bold));
    let state = self::state("a **b|** c");
    assert!(state.is_on(&MarkKind::Bold));
}

#[test]
fn inline_code_keeps_links_out() {
    let mut state = state("[a|b](/x)c|");
    state.toggle(MarkKind::Code);
    assert_eq!(state.document.write(), "[a](/x)`bc`");
    let mut state = self::state("|a [[n]]\nb|");
    state.toggle(MarkKind::Code);
    assert_eq!(show(&state), "|`a [[n]] b|`");
    state.toggle(MarkKind::Code);
    assert_eq!(state.document.write(), "a \\[[n]] b");
}

#[test]
fn links_the_selection_or_changes_the_link_at_the_caret() {
    let linked = |source: &str, address: &str| {
        let mut state = state(source);
        state.link(address);
        let written = show(&state);
        while state.undo() {}
        assert_eq!(show(&state), source);
        written
    };
    assert_eq!(linked("a |b| c", "/x"), "a |[b](/x)| c");
    assert_eq!(linked("a [b|c](/x) d", "/y"), "a [b|c](/y) d");
    assert_eq!(linked("a [b|c](/x) d", ""), "a b|c d");
    assert_eq!(linked("a |[b](/x) c|", "/y"), "a |[b c](/y)|");
    assert_eq!(linked("a|b", "/y"), "a|b");
    assert_eq!(
        linked("|a[^1]b|\n\n[^1]: c", "/y"),
        "|[a](/y)[^1][b](/y)|\n\n[^1]: c"
    );
    let state = state("a [b|c](/x) d");
    assert_eq!(
        state.link_at_caret().map(|(address, _)| address),
        Some("/x")
    );
}

#[test]
fn copies_markdown_for_the_selection() {
    let copied = |source: &str| state(source).copy();
    assert_eq!(copied("**b|ol|d**").as_deref(), Some("**ol**"));
    assert_eq!(copied("a| b |c").as_deref(), Some(" b "));
    assert_eq!(copied("# |a [[b]]|").as_deref(), Some("a [[b]]"));
    assert_eq!(copied("- |a\n- b|\n- c").as_deref(), Some("- a\n- b\n"));
    assert_eq!(copied("- x\n  - |a\n  - b|").as_deref(), Some("- a\n- b\n"));
    assert_eq!(copied("# a|b\n\nc|d").as_deref(), Some("# b\n\nc\n"));
    assert_eq!(
        copied("> |a\n>\n> b|\n\nc").as_deref(),
        Some("> a\n>\n> b\n")
    );
    assert_eq!(copied("```\na\n|  b\nc|\n```").as_deref(), Some("  b\nc"));
    assert_eq!(copied("a\n|b").as_deref(), None);
    assert_eq!(copied("|a\n\n[x]: /y\n\nb|").as_deref(), Some("a\n\nb\n"));
    // Links that lean on the rest of the note stand on their own.
    assert_eq!(
        copied("|a [b][x]\n\nc|\n\n[x]: /y").as_deref(),
        Some("a [b](/y)\n\nc\n")
    );
}

fn pasted(source: &str, text: &str) -> String {
    let mut state = state(source);
    let before = state.document.write();
    state.paste(text);
    let shown = show(&state);
    while state.undo() {}
    assert_eq!(state.document.write(), before);
    shown
}

#[test]
fn pastes_markdown_as_formatting() {
    for (source, text, expected) in [
        ("a|b", "**x**", "a**x|**b"),
        ("a|b", " x ", "a x |b"),
        ("**a|b**", "x", "**ax|b**"),
        ("a|b", "`x` ", "a`x` |b"),
        ("a|b", "one\n\n- two\n\nthree", "aone\n\n- two\n\nthree|b"),
        ("a|b", "one\r\n\r\ntwo", "aone\n\ntwo|b"),
        ("a|b", "x\ny", "ax\ny|b"),
        ("a|b", "# x", "ax|b"),
        ("# a|b", "x\ny", "# ax y|b"),
        ("a|", "# x\n\ny", "ax\n\ny|"),
        ("a|", "- x\n- y", "a\n\n- x\n- y|"),
        ("a|b", "```\nx\n```", "a\n\n```\nx|\n```\n\nb"),
        ("a|", "x\n\n---", "ax\n\n---\n\n|"),
        ("a|b|c", "x", "ax|c"),
        ("|a|", "# x\n\ny", "# x\n\ny|"),
        ("a|", "   \n", "a\n|"),
        ("a|[^1]\n\n[^1]: b", "x[^1]", "ax[^1]|[^1]\n\n[^1]: b"),
    ] {
        assert_eq!(pasted(source, text), expected, "{source:?} {text:?}");
    }
}

#[test]
fn pastes_inside_the_item_or_quote_it_is_in() {
    for (source, text, expected) in [
        ("- a|", "x\n\ny", "- ax\n\n  y|"),
        ("- a|", "- x\n- y", "- a\n- x\n- y|"),
        ("* a|\n* b", "- x\n- y", "* a\n* x\n* y|\n* b"),
        ("1. a|\n2. b", "- x\n- y", "1. a\n2. x\n3. y|\n4. b"),
        ("- a|", "- x\n  - y", "- a\n- x\n  - y|"),
        ("> a|", "x\n\ny", "> ax\n>\n> y|"),
        ("> a|", "> x\n>\n> y", "> ax\n>\n> y|"),
        ("> a|", "- x\n- y", "> a\n>\n> - x\n> - y|"),
    ] {
        assert_eq!(pasted(source, text), expected, "{source:?} {text:?}");
    }
    let mut state = state("- a|\n- b\n");
    state.enter();
    state.paste("- x\n- y\n");
    assert_eq!(show(&state), "- a\n- x\n- y|\n- b");
}

#[test]
fn pasting_an_address_over_text_links_it() {
    assert_eq!(
        pasted("a |b| c", "https://e.com/x\n"),
        "a |[b](https://e.com/x)| c"
    );
    assert_eq!(
        pasted("a|", " https://e.com"),
        "a [https://e.com](https://e.com)|"
    );
    assert_eq!(pasted("a |b| c", "https://e.com x"), "a https://e.com x| c");
}

#[test]
fn pastes_a_whole_file() {
    let mut state = EditorState::new(NoteDocument::read(""));
    state.paste("---\r\ntitle: A\r\n---\r\n\r\n# A\r\n");
    let texts = state
        .document
        .blocks
        .iter()
        .map(|block| leaf_text(block, None));
    assert_eq!(texts.collect::<Vec<_>>(), ["", "title: A", "A"]);
}

#[test]
fn pastes_literally() {
    let mut state = state("a|b\n");
    state.paste_literal("# x\n**y**\n\n\n- z");
    let texts = state
        .document
        .blocks
        .iter()
        .map(|block| leaf_text(block, None));
    assert_eq!(texts.collect::<Vec<_>>(), ["a# x\n**y**", "- zb"]);
    assert_eq!(state.selection.head.offset, 3);
    assert!(
        state
            .document
            .blocks
            .iter()
            .all(|it| it.text().unwrap().marks.is_empty())
    );
}

#[test]
fn pastes_into_code_and_cells_as_plain_text() {
    assert_eq!(
        pasted("```\na|b\n```", "# x\n\n**y**"),
        "```\na# x\n\n**y**|b\n```"
    );
    let mut state = EditorState::new(NoteDocument::read("| a |\n|-|\n| b |\n"));
    state.paste("**x**\ny");
    assert_eq!(state.text_of(state.selection.head), "**x** ya");
}

proptest! {
    #[test]
    fn cut_then_paste_restores_the_note(
        source in markdown_soup(),
        from in any::<Index>(),
        to in any::<Index>(),
    ) {
        let document = NoteDocument::read(&source);
        let texts = (0..document.blocks.len())
            .filter(|index| document.blocks[*index].text().is_some())
            .collect::<Vec<_>>();
        if !(!texts.is_empty()) { return Ok(()); }
        let (from, to) = (*from.get(&texts), *to.get(&texts));
        let (from, to) = (from.min(to), from.max(to));
        let blocks = &document.blocks[from..=to];
        // Where the first item goes on from before, a list does not fit back.
        let level = blocks[0].containers.iter().filter(|it| !it.is_first()).count();
        if !(blocks.iter().all(|block| {
            !matches!(block.shape(), Shape::Hidden | Shape::Empty)
                && block.shape() != Shape::Raw
                && block.containers.len() >= level
                && (block.id == blocks[0].id || block.containers[..level].iter().all(|it| !it.is_first()))
        })) { return Ok(()); }
        if !(!is_odd(&document)) { return Ok(()); }
        // Another block goes on where the last one was, or a line break in a
        // heading is lost.
        let next = document.blocks.get(to + 1);
        if !(next.is_none_or(|next| next.containers.iter().all(Container::is_first))) { return Ok(()); }
        if !(blocks.iter().all(|block| match &block.content {
            Content::Heading { text, .. } => !text.text.contains('\n'),
            _ => true,
        })) { return Ok(()); }
        let (anchor, head) = (start_of(&blocks[0]), end_of(&blocks[blocks.len() - 1]));
        let mut state = EditorState::new(document);
        let before = NoteDocument::read(&state.document.write());
        state.select(Selection { anchor, head });
        let Some(cut) = state.cut() else {
            return Ok(());
        };
        if !(!cut.trim().is_empty() && !cut.contains("\\[^") && !cut.contains("\\[\\^")) { return Ok(()); }
        state.paste(&cut);
        prop_assert!(state.document.same_content(&before), "{cut:?} {:?}", state.document.write());
        while state.undo() {}
        prop_assert_eq!(state.document.write(), source);
    }
}

#[test]
fn composed_text_is_one_undo_step_and_keeps_its_formatting() {
    let start = Instant::now();
    let later = |seconds| start + Duration::from_secs(seconds);
    let mut state = state("a **b|** c");
    state.compose(2..2, "", start);
    assert!(!state.undo());
    state.compose(3..3, "n", later(0));
    state.compose(3..4, "に", later(5));
    state.compose(3..6, "にほ", later(9));
    state.compose(3..9, "日本", later(20));
    assert_eq!(show(&state), "a **b日本|** c");
    assert!(state.undo());
    assert_eq!(show(&state), "a **b|** c");
    assert!(!state.undo());
}

#[test]
fn composing_replaces_the_selection() {
    let now = Instant::now();
    let mut state = state("one\n\ntwo|\n");
    state.select_all();
    state.compose(3..3, "に", now);
    state.compose(0..3, "", now);
    assert_eq!(state.document().write(), "");
    state.undo();
    assert_eq!(state.document().write(), "one\n\ntwo\n");
}

#[test]
fn composing_goes_on_with_a_pending_format() {
    let now = Instant::now();
    let mut state = state("a|");
    state.toggle(MarkKind::Bold);
    state.compose(1..1, "´", now);
    state.compose(1..3, "é", now);
    state.typed("t", now);
    assert_eq!(show(&state), "a**ét|**");
}

fn take_in(state: &mut EditorState, source: &str) -> Vec<(Range<usize>, usize)> {
    state.take_changes();
    state.take_in(NoteDocument::read(source));
    state.take_changes()
}

#[test]
fn another_version_replaces_only_what_differs() {
    let mut state = state("one|\n\ntwo\n\nthree\n");
    let ids = |state: &EditorState| {
        let blocks = state.document.blocks.iter();
        blocks.map(|block| block.id).collect::<Vec<_>>()
    };
    let before = ids(&state);
    // The block after a change counts too, as it now follows another one.
    assert_eq!(take_in(&mut state, "one\n\n2\n\nthree\n"), [(1..3, 2)]);
    let after = ids(&state);
    assert_eq!((after[0], after[2]), (before[0], before[2]));
    assert!(!before.contains(&after[1]));
    assert_eq!(
        take_in(&mut state, "one\n\n2\n\n2b\n\nthree\n"),
        [(2..3, 2)]
    );
    assert_eq!(take_in(&mut state, "one\n\nthree\n"), [(1..4, 1)]);
    assert_eq!(state.document.write(), "one\n\nthree\n");
}

#[test]
fn the_caret_stays_where_it_was_in_another_version() {
    let theirs = "new\n\none\n\n2 b\n\nthree\n";
    let shown = |source: &str| after(source, |state| state.take_in(NoteDocument::read(theirs)));
    assert_eq!(
        shown("one\n\ntwo\n\nth|ree\n"),
        "new\n\none\n\n2 b\n\nth|ree"
    );
    assert_eq!(
        shown("one\n\nt|wo\n\nthree\n"),
        "|new\n\none\n\n2 b\n\nthree"
    );
    let gone = after("a\n\nb|", |state| state.take_in(NoteDocument::read("")));
    assert_eq!(gone, "|");
}

#[test]
fn blocks_that_moved_in_another_version_are_still_the_same() {
    let mut state = state("a\n\nsame\n\nb|\n\nsame\n\nc\n");
    let id = |state: &EditorState, text: &str| {
        let mut blocks = state.document.blocks.iter();
        let block = blocks.find(|block| block.text().is_some_and(|it| it.text == text));
        block.unwrap().id
    };
    let before = ["b", "c"].map(|text| id(&state, text));
    state.take_in(NoteDocument::read("x\n\nc\n\ny\n\nb\n\nz\n"));
    assert_eq!(["b", "c"].map(|text| id(&state, text)), before);
    assert_eq!(show(&state), "x\n\nc\n\ny\n\nb|\n\nz");
}

#[test]
fn undo_brings_back_the_version_before() {
    let mine = "---\ntitle: A\n---\none\n\ntwo\n";
    let theirs = "---\r\ntitle: B\r\n---\r\none\r\n\r\n2\r\n\r\n\r\nthree";
    let mut state = state(&mine.replace("two", "two|"));
    state.typed("x", Instant::now());
    let edited = state.document.write();
    state.take_in(NoteDocument::read(theirs));
    assert_eq!(state.document.write(), theirs);
    assert!(state.undo());
    assert_eq!(state.document.write(), edited);
    assert_eq!(state.text_of(state.selection.head), "twox");
    assert!(state.undo());
    assert_eq!(state.document.write(), mine);
    assert!(state.redo());
    assert!(state.redo());
    assert_eq!(state.document.write(), theirs);
    assert!(!state.redo());
}

#[test]
fn another_frontmatter_alone_can_be_undone() {
    let mut state = state("---\na: 1\n---\none|\n");
    state.typed("x", Instant::now());
    state.undo();
    state.take_in(NoteDocument::read("---\na: 2\n---\none\n"));
    assert_eq!(state.document.write(), "---\na: 2\n---\none\n");
    assert!(!state.redo());
    assert!(state.undo());
    assert_eq!(state.document.write(), "---\na: 1\n---\none\n");
}

#[test]
fn taking_in_the_same_text_changes_nothing() {
    let mut state = state("- a|\n- b\n\n> c\n");
    assert_eq!(take_in(&mut state, "- a\n- b\n\n> c\n"), []);
    assert!(!state.undo());
}

proptest! {
    #[test]
    fn any_version_can_be_taken_in(
        titled in any::<bool>(),
        mine in markdown_soup(),
        theirs in markdown_soup(),
        shared in markdown_soup(),
        edits in proptest::collection::vec(some_edit(), 0..4),
    ) {
        let title = if titled { "# Mine\n\n" } else { "" };
        let mine = format!("{title}{shared}\n\n{mine}\n\n{shared}");
        let title = if titled { "# Theirs\n\n" } else { "" };
        let theirs = format!("{title}{shared}\n\n{theirs}\n\n{shared}");
        let mut state = read_for_editing(&mine, titled);
        for edit in &edits {
            apply(&mut state, edit, Instant::now());
        }
        let edited = state.document.write();
        let selection = state.selection;
        state.take_in(NoteDocument::read(&theirs));
        prop_assert_eq!(state.document.write(), theirs.clone());
        let head = state.selection.head;
        prop_assert!(state.text_of(head).is_char_boundary(head.offset));
        prop_assert_eq!(state.nearest(head), head);
        let ids = state.document.blocks.iter().map(|block| block.id.0);
        let ids = ids.collect::<std::collections::HashSet<_>>();
        prop_assert_eq!(ids.len(), state.document.blocks.len());
        if edited != theirs {
            prop_assert!(state.undo());
            prop_assert_eq!(state.document.write(), edited);
            prop_assert_eq!(state.selection, selection);
            prop_assert!(state.redo());
            prop_assert_eq!(state.document.write(), theirs);
        }
        while state.undo() {}
        prop_assert_eq!(state.document.write(), mine);
    }
}

#[test]
fn a_lone_symbol_earlier_does_not_take_part_in_other_formatting() {
    let typed = |text: &str| {
        let mut state = state("|");
        type_out(&mut state, text);
        show(&state)
    };
    assert_eq!(
        typed("*required and **bold** x"),
        "*required and **bold** x|"
    );
    assert_eq!(typed("*a **b** c*"), "*a **b** c|*");
    assert_eq!(typed("_a __b__ c_"), "*a **b** c|*");
    assert_eq!(typed("**a *b* c**"), "**a *b* c|**");
    assert_eq!(typed("2 ** 3 and *x*"), "2 ** 3 and *x|*");
    assert_eq!(typed("***x***"), "***x|***");
}

#[test]
fn moves_and_deletes_links_and_emoji_as_words() {
    let now = Instant::now();
    let back = |source: &str| after(source, |state| state.backspace(Unit::Word, now));
    assert_eq!(back("Lunch with [[Sofia]]|"), "Lunch with |");
    assert_eq!(back("a ![[pic.png]]|"), "a |");
    assert_eq!(back("hi 👍🏽|"), "hi |");
    assert_eq!(back("one two, |"), "one |");
    let forward = |source: &str| {
        after(source, |state| {
            let to = state.next(state.selection.head, Unit::Word, true);
            state.select(Selection::caret(to));
        })
    };
    assert_eq!(forward("a| [[b]] c"), "a [[b]]| c");
    assert_eq!(forward("a| “👍” c"), "a “👍|” c");
}

#[test]
fn makes_room_beside_blocks_that_cannot_be_typed_around() {
    let below = |source: &str| {
        after(source, |state| {
            assert!(state.make_room(true), "{source:?}");
            state.insert("x", Instant::now());
        })
    };
    assert_eq!(below("one|\n\n---\n"), "one\n\n---\n\nx|");
    assert_eq!(below("```\na|\n```\n"), "```\na\n```\n\nx|");
    let mut table = EditorState::new(NoteDocument::read("| a |\n| - |\n"));
    assert!(table.make_room(true));
    table.insert("x", Instant::now());
    assert_eq!(table.document.write(), "| a |\n| - |\n\nx\n");
    assert_eq!(below("- one|\n\n  ---\n"), "- one\n\n  ---\n\nx|");
    let above = after("```\na|\n```\n", |state| {
        assert!(state.make_room(false));
        state.insert("x", Instant::now());
    });
    assert_eq!(above, "x|\n\n```\na\n```");
    for source in ["one|\n", "- one|\n", "---\n\none|\n", "one|\n\n[a]: /b\n"] {
        let mut state = state(source);
        assert!(!state.make_room(true), "{source:?}");
        assert!(!state.undo());
    }
    // Room that is not used does not change the file.
    let mut state = state("one|\n\n---\n");
    state.make_room(true);
    assert_eq!(state.document.write(), "one\n\n---\n");
    assert!(state.undo());
    assert_eq!(show(&state), "one|\n\n---");
}

#[test]
fn replacing_a_command_is_undoable_with_its_query() {
    let mut editor = state("before |/ta| after");
    editor.insert_table();
    assert_eq!(editor.selection.head.cell, Some((0, 0)));
    let written = editor.document.try_write().unwrap();
    assert!(written.starts_with("before"));
    assert!(written.contains("| --- | --- | --- |"));
    assert!(written.ends_with("after") || written.ends_with("after\n"));
    assert!(editor.undo());
    assert_eq!(show(&editor), "before |/ta| after");
    editor.insert_divider();
    editor.document.try_write().unwrap();
    assert_eq!(editor.text_of(editor.selection.head), "after");
    assert!(editor.undo());
    editor.replace_with_block(BlockKind::Heading(2));
    assert_eq!(show(&editor), "## before | after");
    assert!(editor.undo());
    assert_eq!(show(&editor), "before |/ta| after");
}

#[test]
fn table_commands_keep_unedited_rows_and_valid_carets() {
    use crate::note_document::Alignment;
    let original = "| a  |   b |\n|:-----|----:|\n|   old | row |\n|data|   more|\n";
    let mut editor = EditorState::new(NoteDocument::read(original));
    editor.indent(false);
    editor.align_table_column(Alignment::Center);
    let aligned = editor.document.try_write().unwrap();
    assert_eq!(aligned, original.replace("|:-----|----:|", "| :-- | :-: |"));
    editor.insert_table_row(false);
    editor.insert("new", Instant::now());
    assert!(
        editor
            .document
            .try_write()
            .unwrap()
            .ends_with("|data|   more|\n")
    );
    editor.remove_table_row();
    editor.insert_table_column(true);
    assert_eq!(editor.selection.head.cell, Some((0, 2)));
    editor.remove_table_column();
    editor.remove_table_column();
    assert_eq!(editor.selection.head.cell, Some((0, 0)));
    editor.remove_table_column();
    editor.document.try_write().unwrap();
    while editor.undo() {
        editor.document.try_write().unwrap();
    }
    assert_eq!(editor.document.write(), original);
}

#[test]
fn language_changes_keep_fence_metadata_and_undo() {
    let mut editor = state("~~~js linenos\n|a\n~~~");
    assert!(!editor.set_code_language("bad language"));
    assert!(!editor.set_code_language(""));
    assert!(editor.set_code_language("rust"));
    assert_eq!(
        editor.document.try_write().unwrap(),
        "~~~rust linenos\na\n~~~"
    );
    assert!(editor.undo());
    assert_eq!(show(&editor), "~~~js linenos\n|a\n~~~");
}

#[test]
fn editing_links_preserves_titles_and_inline_styles_and_undo() {
    use crate::note_document::Atom;
    let mut editor = state("[|**Hi** friend|](/a \"tip\")");
    editor.edit_link(Some("Hi friend"), "/new");
    assert_eq!(
        editor.document.try_write().unwrap(),
        "[**Hi** friend](/new \"tip\")"
    );
    assert!(editor.undo());
    editor.edit_link(Some("Sofia"), "/b");
    assert!(editor.document.try_write().unwrap().contains("Sofia"));
    assert!(editor.undo());
    editor.replace_with_atom(Atom::NoteLink {
        target: "notes/harbor".into(),
        label: Some("🛶".into()),
        embed: false,
    });
    assert_eq!(editor.text_of(editor.selection.head), ATOM.to_string());
    assert_eq!(
        editor.document.try_write().unwrap(),
        "[[[notes/harbor|🛶]]](/a \"tip\")"
    );
    assert!(editor.undo());
}

#[test]
fn resuming_empty_paragraphs_leaves_the_file_and_undo_history_alone() {
    for source in ["", "# Walk\n\nOne\n\nTwo\n", "---\n"] {
        let open = || EditorState::for_note(source, "walk.md");
        let mut editor = open();
        editor.enter();
        editor.enter();
        let gaps = editor.empty_paragraphs();
        let mut resumed = open().with_empty_paragraphs(&gaps);
        assert_eq!(resumed.empty_paragraphs(), gaps);
        assert_eq!(resumed.document().try_write().unwrap(), source);
        assert!(!resumed.undo());
    }
}

#[test]
fn blocks_have_the_numbers_they_get_when_the_file_is_read_again() {
    let number = |state: &EditorState, text: &str| {
        let blocks = state.document().blocks().iter();
        let id = blocks
            .clone()
            .find(|block| block.text().is_some_and(|it| it.text == text))
            .unwrap_or_else(|| panic!("{text:?}"))
            .id();
        let numbers = state.document().numbers_in_file();
        numbers
            .into_iter()
            .find(|(block, _)| *block == id)
            .unwrap()
            .1
    };
    // The heading repeats the title, so the page shows it as the title.
    let mut state = EditorState::for_note("# Walk\n\nOne\n\n- two\n\nThree\n", "walk.md");
    assert_eq!(
        ["One", "two", "Three"].map(|text| number(&state, text)),
        [1, 2, 3]
    );

    // An empty paragraph is not in the file until something is typed there.
    let end = |state: &EditorState, text: &str| {
        let blocks = state.document().blocks().iter();
        let id = blocks
            .clone()
            .find(|block| block.text().is_some_and(|it| it.text == text));
        Position {
            block: id.unwrap().id(),
            cell: None,
            offset: text.len(),
        }
    };
    let caret = end(&state, "One");
    state.select(Selection {
        anchor: caret,
        head: caret,
    });
    state.enter();
    assert_eq!(
        ["One", "", "two", "Three"].map(|text| number(&state, text)),
        [1, 2, 2, 3]
    );
    state.insert("New", Instant::now());
    assert_eq!(
        ["One", "New", "two", "Three"].map(|text| number(&state, text)),
        [1, 2, 3, 4]
    );
    let again = EditorState::for_note(&state.document().write(), "walk.md");
    assert_eq!(
        ["One", "New", "two", "Three"].map(|text| number(&again, text)),
        [1, 2, 3, 4]
    );
}
