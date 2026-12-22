use std::time::{Duration, Instant};

use proptest::{prelude::*, sample::Index};

use super::*;
use crate::note_document::tests::markdown_soup;

/// Stands for `|` while a note is read or written.
const CARET: char = '\u{e000}';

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
        ("1. a|b\n2. c|d\n3. e", "1. a|d\n3. e"),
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

proptest! {
    #[test]
    fn undo_restores_the_selection_and_the_file(
        source in markdown_soup(),
        edits in prop::collection::vec(
            (0..3u8, any::<[Index; 4]>(), r"[ a*\n#é]{0,3}", 0..2000u64),
            1..=20,
        ),
    ) {
        let mut now = Instant::now();
        let mut state = EditorState::new(NoteDocument::read(&source));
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
