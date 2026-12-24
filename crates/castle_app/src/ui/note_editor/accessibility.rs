//! Keep headings, tables and paragraphs available for reading. While editing,
//! expose the active text as a field with its own selection and text runs.

use castle_runtime::{ATOM, Atom, Block};
use gpui::{
    A11ySubtreeBuilder, AnyElement, Role, SharedString, Window,
    accesskit::{Node, NodeId, TextPosition, TextSelection},
    div,
    prelude::*,
};
use unicode_segmentation::UnicodeSegmentation;

use super::NoteEditor;

#[derive(Default)]
pub(super) struct AccessibleRow {
    pub(super) label: SharedString,
    pub(super) active: Option<ActiveText>,
}

pub(super) struct ActiveText {
    leaf: usize,
    pub(super) text: SharedString,
    /// The anchor and caret in the displayed text, as UTF-8 byte offsets.
    pub(super) offsets: [usize; 2],
}

impl NoteEditor {
    pub(super) fn accessible_row(&self, block: &Block, window: &Window) -> AccessibleRow {
        let mut row = AccessibleRow::default();
        if !window.is_a11y_active() {
            return row;
        }
        let head = self.state.selection().head;
        let editing = self.focus.is_focused(window) && head.block == block.id();
        let mut label = String::new();
        for (index, (cell, text)) in block.leaves().enumerate() {
            if index > 0 {
                label.push('\n');
            }
            let active = editing && head.cell == cell;
            let mut offsets = if active {
                self.local_selection()
            } else {
                [0; 2]
            };
            let start = label.len();
            let mut from = 0;
            if let Some(styled) = block.text_at(cell) {
                for ((at, token), atom) in text.match_indices(ATOM).zip(&styled.atoms) {
                    label.push_str(&text[from..at]);
                    let before = label.len() - start;
                    match atom {
                        Atom::Math { latex, .. } => label.push_str(latex),
                        Atom::Image { alt, .. } => {
                            label.push_str(if alt.is_empty() { "Image" } else { alt })
                        }
                        Atom::NoteLink {
                            target,
                            label: name,
                            embed,
                        } => {
                            label.push_str(&self.host.label(target, name.as_deref(), *embed));
                        }
                        Atom::Footnote { label: name } => {
                            label.push_str("Footnote ");
                            label.push_str(&self.numbering.footnote(name));
                        }
                    }
                    // A link or image occupies one placeholder in the buffer.
                    // Apply each expansion to the already translated offsets.
                    for offset in &mut offsets {
                        if *offset >= before + token.len() {
                            *offset = label.len() - start + (*offset - before - token.len());
                        }
                    }
                    from = at + token.len();
                }
            }
            label.push_str(&text[from..]);
            if active {
                row.active = Some(ActiveText {
                    leaf: index,
                    text: label[start..].to_owned().into(),
                    offsets,
                });
            }
        }
        row.label = label.into();
        row
    }
}

impl AccessibleRow {
    pub(super) fn describe(&self, index: usize, element: AnyElement) -> AnyElement {
        let Some(active) = self.active.as_ref().filter(|active| active.leaf == index) else {
            return element;
        };
        let text = active.text.clone();
        let offsets = active.offsets;
        div()
            .id("note-active-text")
            .role(Role::MultilineTextInput)
            .aria_active_descendant()
            .aria_label("Note body")
            .aria_value(text.clone())
            .a11y_synthetic_children(move |builder| push_text(builder, &text, offsets))
            .w_full()
            .min_w_0()
            .child(element)
            .into_any_element()
    }
}

fn push_text(builder: &mut A11ySubtreeBuilder, text: &str, offsets: [usize; 2]) {
    let Some((runs, selection)) =
        text_runs(text, offsets, |i| builder.synthetic_node_id(("text", i)))
    else {
        return;
    };
    for (id, run) in runs {
        if !builder.push_child(id, run) {
            return;
        }
    }
    builder.parent_node().set_text_selection(selection);
}

/// AccessKit counts graphemes within each run. Its byte lengths and word
/// indices are u8s. Split long lines and keep hard breaks on the prior line.
pub(super) fn text_runs(
    text: &str,
    offsets: [usize; 2],
    id: impl Fn(usize) -> NodeId,
) -> Option<(Vec<(NodeId, Node)>, TextSelection)> {
    let mut runs = Vec::new();
    let mut chars = text.grapheme_indices(true).peekable();
    let mut after_space = true;
    let mut continuation = false;
    let mut ends = [None; 2];
    loop {
        let key = id(runs.len());
        let mut run = Node::new(Role::TextRun);
        if continuation {
            run.set_previous_on_line(id(runs.len() - 1));
        }
        let start = chars.peek().map_or(text.len(), |(at, _)| *at);
        let mut lengths = Vec::new();
        let mut words = Vec::new();
        let mut hard_break = false;
        while lengths.len() < 256 {
            let Some((_, grapheme)) = chars.next() else {
                break;
            };
            let space = grapheme.chars().all(char::is_whitespace);
            if after_space && !space {
                words.push(lengths.len() as u8);
            }
            after_space = space;
            // A single oversized cluster cannot be represented. The field
            // still has its complete value even without the optional runs.
            lengths.push(u8::try_from(grapheme.len()).ok()?);
            if matches!(grapheme, "\n" | "\r" | "\r\n") {
                hard_break = true;
                break;
            }
        }
        let end = chars.peek().map_or(text.len(), |(at, _)| *at);
        let value = &text[start..end];
        run.set_value(value);
        run.set_character_lengths(lengths);
        run.set_word_starts(words);
        continuation = !hard_break && end < text.len();
        if continuation {
            run.set_next_on_line(id(runs.len() + 1));
        }
        for (offset, position) in offsets.into_iter().zip(&mut ends) {
            if offset >= start
                && (offset < end || (offset == end && !hard_break))
                && position.is_none()
            {
                let character_index = value
                    .grapheme_indices(true)
                    .take_while(|(at, _)| start + at < offset)
                    .count();
                *position = Some(TextPosition {
                    node: key,
                    character_index,
                });
            }
        }
        runs.push((key, run));
        if end == text.len() && !hard_break {
            break;
        }
    }
    Some((
        runs,
        TextSelection {
            anchor: ends[0]?,
            focus: ends[1]?,
        },
    ))
}
