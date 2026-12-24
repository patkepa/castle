//! Operations offered by the note's insert menu and by individual blocks.

use super::{BlockKind, EditorState, Position, Selection, start_of};
use crate::note_document::{ATOM, Alignment, Atom, Container, Content, Table, TableRow, Text};

impl EditorState {
    /// Replaces the typed menu query and changes this block in one undo step.
    pub fn replace_with_block(&mut self, kind: BlockKind) {
        self.step(|state| {
            state.remove_selection();
            state.set_block(kind);
        });
    }

    /// Replaces the selected text with an inline object. In particular, a
    /// chosen note is a single character even when its label is long.
    pub fn replace_with_atom(&mut self, atom: Atom) {
        self.replace_with_atoms(vec![atom]);
    }

    /// A drop of several images is undone as one change.
    pub fn replace_with_atoms(&mut self, atoms: Vec<Atom>) {
        if atoms.is_empty() {
            return;
        }
        let (start, end) = self.range();
        let block = &self.document.blocks[self.caret_index()];
        if start.block != end.block || start.cell != end.cell || block.text_at(start.cell).is_none()
        {
            return;
        }
        self.step(|state| {
            let mut range = start.offset..end.offset;
            state.change_text(start, |text| {
                for atom in atoms {
                    let next = range.start + ATOM.len_utf8();
                    text.replace_with_atom(range.clone(), atom);
                    range = next..next;
                }
            });
            state.selection = Selection::caret(Position {
                offset: range.end,
                ..start
            });
        });
        self.pending = None;
    }

    /// The existing Markdown title and formatting survive an address change.
    /// A selection spanning several texts can only change its destination.
    pub fn edit_link(&mut self, label: Option<&str>, address: &str) {
        let (start, end) = self.range();
        if start.block != end.block || start.cell != end.cell {
            return self.link(address);
        }
        let block = &self.document.blocks[self.caret_index()];
        let Some(text) = block.text_at(start.cell) else {
            return;
        };
        let range = start.offset..end.offset;
        let old = &text.text[range.clone()];
        let label = label.filter(|label| *label != old && !old.contains(ATOM));
        let title = text.marks.iter().find_map(|mark| match &mark.kind {
            super::MarkKind::Link { title, .. } if mark.range == range => title.clone(),
            _ => None,
        });
        self.step(|state| {
            let mut range = range;
            state.change_text(start, |text| {
                if let Some(label) = label {
                    let label = label.replace(['\n', '\r'], " ").replace(ATOM, "");
                    text.replace(range.clone(), &label);
                    range.end = range.start + label.len();
                }
                let address = address.trim();
                text.set_link_with_title(
                    range.clone(),
                    (!address.is_empty()).then(|| address.to_owned()),
                    title,
                );
            });
            state.selection = Selection::caret(Position {
                offset: range.end,
                ..start
            });
        });
        self.pending = None;
    }

    pub fn set_code_language(&mut self, language: &str) -> bool {
        let index = self.caret_index();
        let Content::Code {
            language: old,
            info,
            ..
        } = &self.document.blocks[index].content
        else {
            return false;
        };
        let language = language.trim();
        // Without a language Markdown interprets the first word of the
        // existing metadata as one. Do not silently discard that metadata.
        if language.contains(char::is_whitespace) || (language.is_empty() && !info.is_empty()) {
            return false;
        }
        if language != old {
            self.step(|state| {
                state.change(index, |block| {
                    if let Content::Code { language: old, .. } = &mut block.content {
                        language.clone_into(old);
                        block.forget_lines();
                    }
                })
            });
        }
        true
    }

    pub fn insert_table(&mut self) {
        let row = TableRow::new(vec![Text::default(); 3]);
        self.insert_standalone(Content::Table(Table {
            alignments: vec![Alignment::Default; 3],
            rows: vec![row; 3],
        }));
    }

    pub fn insert_divider(&mut self) {
        self.insert_standalone(Content::Divider);
    }

    pub fn insert_display_math(&mut self, latex: String) {
        let mut text = Text::default();
        text.push_atom(Atom::Math {
            latex,
            display: true,
        });
        self.insert_standalone(Content::Paragraph(text));
    }

    /// Keep both sides of a command in the middle of a paragraph. A
    /// divider has no text of its own, so it needs somewhere to type after it.
    fn insert_standalone(&mut self, content: Content) {
        let (start, end) = self.range();
        if start.block != end.block || self.document.blocks[self.caret_index()].text().is_none() {
            return;
        }
        self.step(|state| {
            state.remove_selection();
            let index = state.caret_index();
            let mut before = state.document.blocks[index].clone();
            let mut containers = before.containers.clone();
            let mut rest = before.text_mut().unwrap().split_off(start.offset);
            let mut blocks = Vec::new();
            // A checklist marker needs a paragraph before a table or rule.
            if start.offset > 0
                || matches!(
                    containers.last(),
                    Some(Container::Item {
                        first: true,
                        checked: Some(_),
                        ..
                    })
                )
            {
                blocks.push(before.clone());
                containers.iter_mut().for_each(|c| c.set_first(false));
            }
            let continue_below = matches!(content, Content::Divider | Content::Paragraph(_));
            let block = state.document.new_block(containers.clone(), content);
            let mut caret = start_of(&block);
            blocks.push(block);
            if continue_below || !rest.text.is_empty() {
                containers.iter_mut().for_each(|c| c.set_first(false));
                rest.trim_start();
                let mut after = state
                    .document
                    .new_block(containers, Content::Paragraph(rest));
                after.style = before.style;
                if continue_below {
                    caret = start_of(&after);
                }
                blocks.push(after);
            }
            state.swap_joined(index..index + 1, blocks);
            state.selection = Selection::caret(caret);
        });
        self.pending = None;
    }

    pub fn insert_table_row(&mut self, below: bool) {
        self.edit_table(|table, (row, column)| {
            let at = row + usize::from(below);
            let cells = vec![Text::default(); table.alignments.len()];
            table.rows.insert(at, TableRow::new(cells));
            Some((at, column))
        });
    }

    pub fn remove_table_row(&mut self) {
        self.edit_table(|table, (row, column)| {
            if table.rows.len() <= 1
                || (row == 0 && table.rows[1].cells.len() > table.alignments.len())
            {
                return None;
            }
            table.rows.remove(row);
            Some((row.min(table.rows.len() - 1), column))
        });
    }

    pub fn insert_table_column(&mut self, right: bool) {
        self.edit_table(|table, (row, column)| {
            let at = column + usize::from(right);
            table.alignments.insert(at, Alignment::Default);
            for line in &mut table.rows {
                line.cells.insert(at, Text::default());
                line.line = None;
            }
            Some((row, at))
        });
    }

    pub fn remove_table_column(&mut self) {
        self.edit_table(|table, (row, column)| {
            if table.alignments.len() <= 1 {
                return None;
            }
            table.alignments.remove(column);
            for line in &mut table.rows {
                line.cells.remove(column);
                line.line = None;
            }
            Some((row, column.min(table.alignments.len() - 1)))
        });
    }

    pub fn align_table_column(&mut self, alignment: Alignment) {
        self.edit_table(|table, cell| {
            if table.alignments[cell.1] == alignment {
                return None;
            }
            table.alignments[cell.1] = alignment;
            Some(cell)
        });
    }

    fn edit_table(
        &mut self,
        edit: impl FnOnce(&mut Table, (usize, usize)) -> Option<(usize, usize)>,
    ) {
        let at = self.selection.head;
        let Some(cell) = at.cell else { return };
        let index = self.caret_index();
        let mut block = self.document.blocks[index].clone();
        let Content::Table(table) = &mut block.content else {
            return;
        };
        let Some(next) = edit(table, cell) else {
            return;
        };
        block.forget_lines();
        self.step(|state| {
            state.swap(index..index + 1, vec![block]);
            let position = Position {
                cell: Some(next),
                ..at
            };
            state.selection = Selection::caret(state.nearest(position));
        });
        self.pending = None;
    }
}
