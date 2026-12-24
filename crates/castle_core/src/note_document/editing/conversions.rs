//! Typed Markdown that becomes formatting.

use std::{ops::Range, sync::LazyLock, time::Instant};

use regex::Regex;

use super::{EditorState, FORMATS, Position, Selection, start_of};
use crate::note_document::{
    ATOM, Atom, Container, Content, MarkKind, Marker, Text, write::footnote_key,
};
use crate::note_links::is_escaped;

static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\[([^\[\]\n]+)\]\(([^\s()<>]*(?:\([^\s()<>]*\)[^\s()<>]*)*)\)$").unwrap()
});
static FOOTNOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\^([^\[\]\n]+)\]$").unwrap());
static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^```([\w+#.\-]*)$").unwrap());

enum Start {
    Heading(u8),
    Item(Marker),
    Checkbox(bool),
    Quote,
}

impl EditorState {
    /// Inserts what a key typed, and turns Markdown that it completes into
    /// formatting. Undo gives the typed symbols back.
    pub fn typed(&mut self, text: &str, now: Instant) {
        if text == " " && std::mem::take(&mut self.just_typed_divider) {
            return;
        }
        self.insert(text, now);
        let last = text.chars().next_back();
        if last == Some('$') {
            return self.convert_math();
        }
        if matches!(last, Some('*' | '_' | '~' | ')' | ']'))
            && let Some(text) = self.text_with_marks(self.selection.head)
            && let Some(start) = math_open(text, self.selection.head.offset)
            && !looks_like_price(&text.text[start..self.selection.head.offset])
        {
            return;
        }
        match last {
            Some('-')
                if self.selection.head.offset == 3
                    && self.text_of(self.selection.head) == "---" =>
            {
                self.just_typed_divider = self.convert_line();
            }
            Some(' ') => self.convert_start(),
            Some(delimiter @ ('*' | '_' | '~' | '`')) => self.convert_format(delimiter),
            Some(')') => self.convert_link(),
            Some(']') => self.convert_footnote(),
            _ => {}
        }
    }

    fn convert_math(&mut self) {
        let caret = self.selection.head;
        let Some(text) = self.text_with_marks(caret) else {
            return;
        };
        let before = &text.text[..caret.offset];
        let close = before.trim_end_matches('$').len();
        let close = close + usize::from(is_escaped(before, close));
        if close >= caret.offset {
            return;
        }
        let Some(start) = math_open(text, close) else {
            return;
        };
        let range = start..caret.offset;
        // A partly formatted span may be prose after a price. Never erase
        // formatting already applied to only part of the prospective math.
        if is_code(text, &range)
            || text.marks.iter().any(|mark| {
                (range.start < mark.range.start && mark.range.start < range.end)
                    || (range.start < mark.range.end && mark.range.end < range.end)
            })
        {
            return;
        }
        // Use the same delimiter rules for typing, paste and opening a file.
        let Some(math) = Atom::read_math(&before[start..]) else {
            return;
        };
        self.convert(|state| {
            state.change_text(caret, |text| text.replace_with_atom(range, math));
            state.selection = Selection::caret(Position {
                offset: start + ATOM.len_utf8(),
                ..caret
            });
        });
    }

    /// Symbols at the start of a paragraph.
    fn convert_start(&mut self) {
        let caret = self.selection.head;
        let index = self.caret_index();
        let block = &self.document.blocks[index];
        let Content::Paragraph(text) = &block.content else {
            return;
        };
        let typed = 0..caret.offset;
        let Some(start) = Start::from(&text.text[typed.clone()]) else {
            return;
        };
        let item = match block.containers.last() {
            Some(Container::Item {
                checked,
                first: true,
                ..
            }) => Some(*checked),
            _ => None,
        };
        // An item can only become one with a box.
        let fits = item.is_none() || matches!((&start, item), (Start::Checkbox(_), Some(None)));
        if !fits || is_code(text, &typed) {
            return;
        }
        self.convert(|state| {
            state.change_text(caret, |text| text.replace(typed, ""));
            state.selection = Selection::caret(Position { offset: 0, ..caret });
            match start {
                Start::Heading(level) => state.change(index, |block| {
                    if let Some(text) = block.text_mut() {
                        let mut text = std::mem::take(text);
                        text.join_lines();
                        block.set_content(Content::Heading { level, text });
                    }
                }),
                Start::Item(marker) => state.begin_item(index, marker, None),
                Start::Checkbox(value) if item.is_some() => state.add_box(index, value),
                Start::Checkbox(value) => {
                    state.begin_item(index, Marker::Bullet('-'), Some(value));
                }
                Start::Quote => state.wrap(index, Container::Quote { first: true }),
            }
        });
    }

    /// A complete divider or an opening fence.
    pub(super) fn convert_line(&mut self) -> bool {
        let caret = self.selection.head;
        let index = self.caret_index();
        let block = &self.document.blocks[index];
        let Content::Paragraph(text) = &block.content else {
            return false;
        };
        let has_box = matches!(
            block.containers.last(),
            Some(Container::Item {
                checked: Some(_),
                first: true,
                ..
            })
        );
        if !self.selection.is_caret()
            || caret.offset != text.text.len()
            || has_box
            || is_code(text, &(0..caret.offset))
        {
            return false;
        }
        if text.text.trim_end_matches([' ', '\t']) == "---" {
            self.convert(|state| {
                state.change(index, |block| block.set_content(Content::Divider));
                state.paragraph_after(index);
            });
            return true;
        }
        if (text.text == "$$" || text.text.starts_with("$$\n"))
            && !text
                .spellings
                .0
                .iter()
                .any(|spelling| spelling.range.start < 2)
        {
            self.line_break();
            return true;
        }
        let Some(fence) = FENCE.captures(&text.text) else {
            return false;
        };
        let content = Content::Code {
            language: fence[1].to_owned(),
            info: String::new(),
            code: String::new(),
        };
        self.convert(|state| {
            state.change(index, |block| block.set_content(content));
            state.selection = Selection::caret(start_of(&state.document.blocks[index]));
        });
        true
    }

    /// Symbols around a text, of which `delimiter` was the last.
    fn convert_format(&mut self, delimiter: char) {
        let caret = self.selection.head;
        let Some(text) = self.text_with_marks(caret) else {
            return;
        };
        let before = &text.text[..caret.offset];
        let close = before.trim_end_matches(delimiter).len();
        let count = before.len() - close;
        let kinds: &[MarkKind] = match (delimiter, count) {
            ('*' | '_', 1) => &[MarkKind::Italic],
            ('*' | '_', 2) => &[MarkKind::Bold],
            ('*' | '_', 3) => &[MarkKind::Bold, MarkKind::Italic],
            ('~', 2) => &[MarkKind::Strike],
            ('`', 1) => &[MarkKind::Code],
            _ => return,
        };
        let is_word = |c: Option<char>| delimiter == '_' && c.is_some_and(char::is_alphanumeric);
        if before[..close].ends_with(|c: char| c.is_whitespace() || c == '\\')
            || is_word(text.text[caret.offset..].chars().next())
            || is_code(text, &(close..caret.offset))
        {
            return;
        }
        let line = before[..close].rfind('\n').map_or(0, |at| at + 1);
        let mut end = close;
        let open = loop {
            let Some(at) = before[line..end].rfind(delimiter) else {
                return;
            };
            let after = line + at + 1;
            let start = before[..after].trim_end_matches(delimiter).len().max(line);
            let outside = before[line..start].chars().next_back();
            let opens = !before[after..].starts_with(char::is_whitespace)
                && outside != Some('\\')
                && !is_word(outside)
                && !is_code(text, &(start..after));
            if opens && after - start == count {
                break start;
            }
            if opens && after - start > count {
                // The first of the symbols that close it was typed.
                return;
            }
            end = start;
        };
        let around = formats(text, &(close..caret.offset));
        self.convert(|state| {
            let mut end = 0;
            state.change_text(caret, |text| {
                text.replace(close..caret.offset, "");
                text.replace(open..open + count, "");
                let mut range = open..close - count;
                if kinds.contains(&MarkKind::Code) {
                    range = text.spell_out(range);
                }
                for kind in kinds {
                    text.set_mark(range.clone(), kind, true);
                }
                end = range.end;
            });
            state.selection = Selection::caret(Position {
                offset: end,
                ..caret
            });
        });
        self.pending = Some(around);
    }

    fn convert_link(&mut self) {
        let caret = self.selection.head;
        let Some(text) = self.text_with_marks(caret) else {
            return;
        };
        let before = &text.text[..caret.offset];
        let Some(found) = LINK.captures(before) else {
            return;
        };
        let (Some(whole), Some(label)) = (found.get(0), found.get(1)) else {
            return;
        };
        let address = found[2].to_owned();
        if before[..whole.start()].ends_with(['!', '\\'])
            || label.as_str().trim().is_empty()
            || address.contains(ATOM)
            || text.has_footnote(label.range())
            || is_code(text, &whole.range())
        {
            return;
        }
        let (open, close) = (whole.start(), label.end());
        self.convert(|state| {
            state.change_text(caret, |text| {
                text.replace(close..caret.offset, "");
                text.replace(open..open + 1, "");
                text.set_link(open..close - 1, Some(address));
            });
            state.selection = Selection::caret(Position {
                offset: close - 1,
                ..caret
            });
        });
    }

    fn convert_footnote(&mut self) {
        let caret = self.selection.head;
        let Some(text) = self.text_with_marks(caret) else {
            return;
        };
        let Some(found) = FOOTNOTE.captures(&text.text[..caret.offset]) else {
            return;
        };
        let label = found[1].to_owned();
        let open = caret.offset - found[0].len();
        let key = footnote_key(&label);
        let mut containers = self
            .document
            .blocks
            .iter()
            .flat_map(|block| &block.containers);
        let exists = containers.any(|container| match container {
            Container::Footnote { label, .. } => footnote_key(label) == key,
            _ => false,
        });
        // A footnote is a link, and links do not go into each other.
        let range = open..caret.offset;
        if !exists
            || text.text[..open].ends_with('\\')
            || is_code(text, &range)
            || text.links(range).next().is_some()
        {
            return;
        }
        self.convert(|state| {
            state.change_text(caret, |text| {
                text.replace_with_atom(open..caret.offset, Atom::Footnote { label });
            });
            state.selection = Selection::caret(Position {
                offset: open + ATOM.len_utf8(),
                ..caret
            });
        });
    }

    fn text_with_marks(&self, at: Position) -> Option<&Text> {
        let index = self.document.index_of(at.block)?;
        self.document.blocks[index].text_at(at.cell)
    }
}

/// Unfinished formulas are still plain text. Leave their underscores,
/// asterisks and brackets alone while the user is typing.
fn math_open(text: &Text, end: usize) -> Option<usize> {
    let before = &text.text[..end];
    let (at, _) = before
        .rmatch_indices('$')
        .find(|(i, _)| !is_escaped(before, *i))?;
    let start = before[..at].trim_end_matches('$').len();
    let body = &before[at + 1..];
    if body.contains([ATOM, '`'])
        || (start == at && (body.starts_with(char::is_whitespace) || body.contains('\n')))
    {
        return None;
    }
    if is_escaped(before, start)
        || text
            .spellings
            .0
            .iter()
            .any(|spelling| spelling.range.start == start)
        || is_code(text, &(start..at + 1))
    {
        return None;
    }
    Some(start)
}

fn looks_like_price(value: &str) -> bool {
    value
        .strip_prefix('$')
        .and_then(|s| s.split_once(char::is_whitespace))
        .is_some_and(|(amount, _)| {
            amount.starts_with(|c: char| c.is_ascii_digit())
                && amount
                    .chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, ',' | '.'))
        })
}

impl Start {
    fn from(typed: &str) -> Option<Self> {
        let symbols = typed.strip_suffix(' ')?;
        Some(match symbols {
            "[ ]" | "[]" => Self::Checkbox(false),
            "[x]" | "[X]" => Self::Checkbox(true),
            "-" => Self::Item(Marker::Bullet('-')),
            "*" => Self::Item(Marker::Bullet('*')),
            ">" => Self::Quote,
            "#" | "##" | "###" | "####" | "#####" | "######" => Self::Heading(symbols.len() as u8),
            _ => {
                let number = symbols.strip_suffix('.')?;
                let is_number = number.len() < 10 && number.bytes().all(|b| b.is_ascii_digit());
                let value = number.parse().ok().filter(|_| is_number)?;
                Self::Item(Marker::Number {
                    value,
                    delimiter: '.',
                })
            }
        })
    }
}

pub(super) fn is_code(text: &Text, range: &Range<usize>) -> bool {
    text.marks.iter().any(|mark| {
        mark.kind == MarkKind::Code && mark.range.start < range.end && mark.range.end > range.start
    })
}

/// The formatting that all of `range` has.
fn formats(text: &Text, range: &Range<usize>) -> Vec<MarkKind> {
    let covers = |kind: &MarkKind| {
        text.marks.iter().any(|mark| {
            mark.kind == *kind && mark.range.start <= range.start && mark.range.end >= range.end
        })
    };
    FORMATS.into_iter().filter(covers).collect()
}
