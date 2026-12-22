//! Bold, links and other formatting inside a text.

use std::ops::Range;

use super::{Cell, EditorState, FORMATS, Position, Selection, leaf_text, leaves};
use crate::note_document::{MarkKind, Text};

/// Part of the text of one block or cell.
struct Part {
    index: usize,
    cell: Cell,
    range: Range<usize>,
}

impl EditorState {
    /// Turns bold, italic, strikethrough or code on or off. Without a
    /// selection, this applies to what is typed next.
    pub fn toggle(&mut self, kind: MarkKind) {
        if !FORMATS.contains(&kind) {
            return;
        }
        let is_on = self.is_on(&kind);
        if self.selection.is_caret() {
            let mut kinds = self.kinds();
            kinds.retain(|other| *other != kind);
            if !is_on {
                kinds.push(kind);
            }
            self.pending = Some(kinds);
            self.history.end_run();
            return;
        }
        let (start, end) = self.range();
        let is_backward = self.selection.head == start;
        let parts = self.parts();
        let mut until = end;
        self.step(|state| {
            for part in parts {
                state.change_text_in(&part, |text| {
                    let range = part.range.clone();
                    if is_on {
                        text.set_mark(range, &kind, false);
                        return;
                    }
                    let mut range = trimmed(text, range);
                    if kind == MarkKind::Code {
                        let after = part.range.end - range.end;
                        text.set_link(range.clone(), None);
                        range = text.spell_out(range);
                        // The last part is the one the selection ends in.
                        until.offset = range.end + after;
                    }
                    text.set_mark(range, &kind, true);
                });
            }
            let (anchor, head) = if is_backward {
                (until, start)
            } else {
                (start, until)
            };
            state.selection = Selection {
                anchor: state.nearest(anchor),
                head: state.nearest(head),
            };
        });
    }

    /// Whether all of the selection, or what is typed next, looks like this.
    pub fn is_on(&self, kind: &MarkKind) -> bool {
        if self.selection.is_caret() {
            return self.kinds().contains(kind);
        }
        let mut parts = self
            .parts()
            .into_iter()
            .filter_map(|part| {
                let text = self.document.blocks[part.index].text_at(part.cell)?;
                Some((text, trimmed(text, part.range)))
            })
            .filter(|(_, range)| !range.is_empty())
            .peekable();
        parts.peek().is_some()
            && parts.all(|(text, range)| {
                text.marks.iter().any(|mark| {
                    mark.kind == *kind
                        && mark.range.start <= range.start
                        && mark.range.end >= range.end
                })
            })
    }

    /// Links the selection, or changes where the link at the caret leads. No
    /// address removes the link.
    pub fn link(&mut self, address: &str) {
        let parts = if self.selection.is_caret() {
            let caret = self.selection.head;
            let Some((_, range)) = self.link_at_caret() else {
                return;
            };
            vec![Part {
                index: self.caret_index(),
                cell: caret.cell,
                range,
            }]
        } else {
            self.parts()
        };
        let address = Some(address.trim().to_owned()).filter(|address| !address.is_empty());
        self.step(|state| {
            for part in parts {
                state.change_text_in(&part, |text| {
                    let range = trimmed(text, part.range.clone());
                    text.set_link(range, address.clone());
                });
            }
        });
        self.pending = None;
    }

    /// The address of the link the caret is in, and the text it covers.
    pub fn link_at_caret(&self) -> Option<(&str, Range<usize>)> {
        let caret = self.selection.head;
        let index = self.document.index_of(caret.block)?;
        let text = self.document.blocks[index].text_at(caret.cell)?;
        text.marks.iter().find_map(|mark| match &mark.kind {
            MarkKind::Link { address, .. }
                if mark.range.start <= caret.offset && caret.offset <= mark.range.end =>
            {
                Some((address.as_str(), mark.range.clone()))
            }
            _ => None,
        })
    }

    /// The formatting of what is typed next.
    fn kinds(&self) -> Vec<MarkKind> {
        if let Some(pending) = &self.pending {
            return pending.clone();
        }
        let caret = self.selection.head;
        let text = self.document.blocks[self.caret_index()].text_at(caret.cell);
        let marks = text.map_or(&[][..], |text| &text.marks);
        let is_around = |kind: &MarkKind| {
            marks.iter().any(|mark| {
                mark.kind == *kind
                    && mark.range.start < caret.offset
                    && caret.offset <= mark.range.end
            })
        };
        FORMATS.into_iter().filter(is_around).collect()
    }

    /// The selected parts of every text. Code is left out.
    fn parts(&self) -> Vec<Part> {
        let (start, end) = self.range();
        self.selected()
            .flat_map(|index| {
                let block = &self.document.blocks[index];
                leaves(block).into_iter().map(move |cell| (index, cell))
            })
            .filter_map(|(index, cell)| {
                let block = &self.document.blocks[index];
                block.text_at(cell)?;
                let is_before = block.id == start.block && cell < start.cell;
                let is_after = block.id == end.block && cell > end.cell;
                if is_before || is_after {
                    return None;
                }
                let is_at = |at: Position| block.id == at.block && cell == at.cell;
                let from = if is_at(start) { start.offset } else { 0 };
                let to = if is_at(end) {
                    end.offset
                } else {
                    leaf_text(block, cell).len()
                };
                Some(Part {
                    index,
                    cell,
                    range: from..to,
                })
            })
            .collect()
    }

    fn change_text_in(&mut self, part: &Part, edit: impl FnOnce(&mut Text)) {
        self.change(part.index, |block| {
            if let Some(text) = block.text_at_mut(part.cell) {
                edit(text);
            }
        });
    }
}

/// Formatting does not begin or end beside a space in Markdown.
fn trimmed(text: &Text, range: Range<usize>) -> Range<usize> {
    let part = &text.text[range.clone()];
    let start = range.start + part.len() - part.trim_start().len();
    start..start.max(range.start + part.trim_end().len())
}
