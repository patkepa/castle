//! Copying and pasting Markdown.

use std::{collections::HashSet, sync::LazyLock};

use regex::Regex;

use super::conversions::is_code;
use super::{EditorState, Position, Selection, append, begins_anew, cut, end_of, leaves, start_of};
use crate::note_document::{
    ATOM, Atom, Block, Container, Content, LinkForm, MarkKind, Marker, NoteDocument, Shape, Text,
    read::MAX_DEPTH, write::footnote_key,
};

static ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:https?://|mailto:)\S+$").unwrap());
static FOOTNOTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\^([^\[\]\n]+)\]").unwrap());
static BLANK_LINES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n[ \t]*\n\s*").unwrap());

impl EditorState {
    /// The selection as Markdown. Inside code, it is just the code.
    pub fn copy(&self) -> Option<String> {
        if self.selection.is_caret() {
            return None;
        }
        let (start, end) = self.range();
        let mut selected = self.document.blocks[self.selected()].to_vec();
        if selected.len() == 1 && start.cell == end.cell {
            return Some(self.copy_text(&selected[0], start, end));
        }
        let is_blank = |block: &Block| leaves(block) == [None] && block.shape() == Shape::Empty;
        let was_blank = selected.iter().map(is_blank).collect::<Vec<_>>();
        if let Some(last) = selected.last_mut() {
            cut(last, Some(end), None);
        }
        if let Some(first) = selected.first_mut() {
            cut(first, None, Some(start));
        }
        let mut was_blank = was_blank.into_iter();
        selected.retain(|block| {
            let was_blank = was_blank.next().unwrap_or_default();
            block.shape() != Shape::Hidden && (was_blank || !is_blank(block))
        });
        // What all of them are inside of is not part of the selection.
        let is_around = |level: &usize| {
            let goes_on = |block: &Block| {
                block
                    .containers
                    .get(*level)
                    .is_some_and(|it| !it.is_first())
            };
            !selected.is_empty() && selected.iter().all(goes_on)
        };
        let around = (0..MAX_DEPTH).take_while(is_around).count();
        let mut copied = NoteDocument::read_fragment("");
        let mut before: Vec<Container> = Vec::new();
        for block in selected {
            let containers = block.containers[around..].to_vec();
            let containers = begins_anew(&containers, &before).unwrap_or(containers);
            before.clone_from(&containers);
            let mut copy = copied.new_block(containers, block.content);
            copy.style = block.style;
            stand_alone(&mut copy);
            copied.blocks.push(copy);
        }
        Some(copied.write()).filter(|written| !written.is_empty())
    }

    pub fn cut(&mut self) -> Option<String> {
        let copied = self.copy()?;
        self.step(Self::remove_selection);
        self.pending = None;
        Some(copied)
    }

    /// Puts Markdown in place of the selection. A web address links it.
    pub fn paste(&mut self, text: &str) {
        let text = unix(text);
        let trimmed = text.trim();
        let (start, end) = self.range();
        let is_text = |at: Position| {
            let index = self.document.index_of(at.block);
            index.is_some_and(|index| self.document.blocks[index].text_at(at.cell).is_some())
        };
        if !self.selection.is_caret()
            && (start.block, start.cell) == (end.block, end.cell)
            && is_text(start)
            && ADDRESS.is_match(trimmed)
        {
            return self.link(trimmed);
        }
        let is_line = !trimmed.contains('\n');
        let mut blocks = NoteDocument::read_fragment(if is_line { trimmed } else { &text }).blocks;
        if let [block] = &mut blocks[..]
            && let Content::Paragraph(inside) = &mut block.content
            && is_line
        {
            // Spaces around a few words matter. A line break after them does not.
            let start = &text[..text.len() - text.trim_start().len()];
            let end = &text[text.trim_end().len()..];
            inside.replace(0..0, start.trim_matches('\n'));
            inside.append(Text::plain(end.trim_end_matches('\n')));
        }
        self.paste_blocks(&text, blocks);
    }

    /// Puts text in place of the selection without reading it as Markdown.
    pub fn paste_literal(&mut self, text: &str) {
        let text = unix(text);
        let mut blocks = NoteDocument::read_fragment("");
        for part in BLANK_LINES.split(text.trim_matches('\n')) {
            blocks.insert(
                blocks.blocks.len(),
                Vec::new(),
                Content::Paragraph(Text::plain(part)),
            );
        }
        self.paste_blocks(&text, blocks.blocks);
    }

    fn copy_text(&self, block: &Block, start: Position, end: Position) -> String {
        let whole = self.text_of(start);
        let shown = &whole[start.offset..end.offset];
        let Some(text) = block.text_at(start.cell) else {
            return shown.to_owned();
        };
        let mut text = text.clone();
        text.split_off(end.offset);
        let mut text = text.split_off(start.offset);
        // Markdown drops spaces at the ends, but not in code.
        let before = shown.len() - shown.trim_start().len();
        let after = shown.trim_end().len().max(before);
        let before = if is_code(&text, &(0..before)) {
            0
        } else {
            before
        };
        let after = if is_code(&text, &(after..shown.len())) {
            shown.len()
        } else {
            after
        };
        if before == after {
            return shown.to_owned();
        }
        text.replace(after..shown.len(), "");
        text.replace(0..before, "");
        let mut copied = NoteDocument::read_fragment("");
        let mut copy = copied.new_block(Vec::new(), Content::Paragraph(text));
        copy.style = block.style.clone();
        stand_alone(&mut copy);
        copied.blocks.push(copy);
        let written = copied.write();
        let written = written.trim_end_matches('\n');
        // Before several lines, spaces would make code of the first.
        let is_line = !written.contains('\n');
        let before = if is_line { &shown[..before] } else { "" };
        format!("{before}{written}{}", &shown[after..])
    }

    /// `text` is what `blocks` were read from.
    fn paste_blocks(&mut self, text: &str, blocks: Vec<Block>) {
        self.step(|state| {
            state.remove_selection();
            state.make_room_beside_math();
            let index = state.caret_index();
            if state.document.blocks[index].text().is_none() || blocks.is_empty() {
                return state.put(text);
            }
            let mut pasted = Vec::with_capacity(blocks.len());
            for block in blocks {
                let mut copy = state.document.new_block(block.containers, block.content);
                copy.style = block.style;
                pasted.push(copy);
            }
            state.find_footnotes(&mut pasted);
            let target = &state.document.blocks[index];
            let is_plain = matches!(pasted[0].content, Content::Paragraph(_))
                && pasted[0].containers.is_empty();
            if pasted.len() == 1
                && pasted[0].accepts_prose()
                && (is_plain || target.shape() != Shape::Empty)
            {
                state.paste_inline(index, pasted.remove(0));
            } else {
                state.paste_between(index, pasted);
            }
        });
        self.pending = None;
    }

    fn paste_inline(&mut self, index: usize, mut pasted: Block) {
        let caret = self.selection.head;
        let Some(text) = pasted.text_mut().map(std::mem::take) else {
            return;
        };
        if text.marks.is_empty() && text.atoms.is_empty() {
            // It looks like the text around it.
            return self.put(&text.text);
        }
        let offset = caret.offset + text.text.len();
        self.change(index, |block| {
            block.style.links.append(&mut pasted.style.links);
            let rest = block.text_mut().map(|text| text.split_off(caret.offset));
            append(block, text);
            append(block, rest.unwrap_or_default());
        });
        self.selection = Selection::caret(Position { offset, ..caret });
    }

    /// Splits the block at the caret around blocks.
    fn paste_between(&mut self, index: usize, mut pasted: Vec<Block>) {
        let caret = self.selection.head;
        let mut head = self.document.blocks[index].clone();
        let Some(mut rest) = head.text_mut().map(|text| text.split_off(caret.offset)) else {
            return;
        };
        let is_heading = matches!(head.content, Content::Heading { .. });
        let mut outer = head.containers.clone();
        let is_blank = head.shape() == Shape::Empty;
        let shared = shared(&outer, &pasted[0].containers, is_blank);
        let inner = outer.split_off(outer.len() - shared);
        self.join_list(&inner, &mut pasted, index, outer.len());

        let joins = pasted[0].accepts_prose()
            && !pasted[0].containers.iter().skip(shared).any(|_| true)
            && !inner.iter().any(|it| matches!(it, Container::Item { .. }));
        let keeps_head = !is_blank && (!is_heading || joins || !head.text().is_some_and(is_empty));
        let mut goes_on = outer.clone();
        goes_on
            .iter_mut()
            .for_each(|container| container.set_first(false));
        for (at, block) in pasted.iter_mut().enumerate() {
            let is_first = at == 0;
            let mut containers = if is_first && !keeps_head {
                outer.clone()
            } else {
                goes_on.clone()
            };
            let mut own = std::mem::take(&mut block.containers);
            if is_first {
                for (container, target) in own.iter_mut().zip(&inner) {
                    // It goes on in the quote it is pasted into.
                    if !matches!(container, Container::Item { .. }) {
                        container.set_first(target.is_first() && !keeps_head);
                    }
                }
            }
            containers.append(&mut own);
            containers.truncate(MAX_DEPTH);
            block.containers = containers;
        }

        let mut blocks = Vec::with_capacity(pasted.len() + 2);
        if keeps_head {
            if joins {
                let mut first = pasted.remove(0);
                head.style.links.append(&mut first.style.links);
                let text = first.text_mut().map(std::mem::take);
                append(&mut head, text.unwrap_or_default());
            }
            blocks.push(head);
        }
        blocks.append(&mut pasted);
        let last = blocks.len() - 1;
        let is_text = blocks[last].accepts_prose();
        let has_caret = !leaves(&blocks[last]).is_empty();
        let mut caret = has_caret.then(|| end_of(&blocks[last]));
        if is_text {
            append(&mut blocks[last], rest);
        } else if !has_caret || !is_empty(&rest) {
            goes_on.extend(inner);
            goes_on
                .iter_mut()
                .for_each(|container| container.set_first(false));
            rest.trim_start();
            let below = self.document.new_block(goes_on, Content::Paragraph(rest));
            caret.get_or_insert_with(|| start_of(&below));
            blocks.push(below);
        }
        let count = blocks.len();
        self.swap_joined(index..index + 1, blocks);
        if let Some(caret) = caret {
            self.selection = Selection::caret(caret);
        }
        self.renumber(index..index + count);
    }

    /// Gives pasted items the marker of the list they go into.
    fn join_list(&self, inner: &[Container], pasted: &mut [Block], index: usize, level: usize) {
        let Some(at) = inner
            .iter()
            .rposition(|container| matches!(container, Container::Item { .. }))
        else {
            return;
        };
        let Container::Item { marker, .. } = inner[at] else {
            return;
        };
        let is_blank = self.document.blocks[index].shape() == Shape::Empty;
        // An empty item takes the marker of the list around it, if any.
        if is_blank && self.list_items(index, level + at).0.len() < 2 {
            return;
        }
        let mut next = marker;
        let mut before: Option<Container> = None;
        for block in pasted {
            let Some(container) = block.containers.get_mut(at) else {
                return;
            };
            if before
                .as_ref()
                .is_some_and(|before| !container.continues_list(before))
            {
                return;
            }
            // The first one takes the place of an empty item.
            let is_same = is_blank && before.is_none();
            before = Some(container.clone());
            let Container::Item { marker, first, .. } = container else {
                return;
            };
            if *first
                && !is_same
                && let Marker::Number { value, .. } = &mut next
            {
                *value = value.saturating_add(1);
            }
            *marker = next;
        }
    }

    /// `[^1]` for a footnote that is somewhere else in the note.
    fn find_footnotes(&self, pasted: &mut [Block]) {
        let labels = self
            .document
            .blocks
            .iter()
            .chain(&*pasted)
            .flat_map(|block| &block.containers)
            .filter_map(|container| match container {
                Container::Footnote { label, .. } => Some(footnote_key(label)),
                _ => None,
            })
            .collect::<HashSet<_>>();
        if labels.is_empty() {
            return;
        }
        for block in pasted {
            for cell in leaves(block) {
                let Some(text) = block.text_at_mut(cell) else {
                    continue;
                };
                let mut from = 0;
                while let Some(found) = FOOTNOTE.captures_at(&text.text, from) {
                    let range = found.get(0).map(|found| found.range()).unwrap_or_default();
                    from = range.end;
                    let label = found[1].to_owned();
                    let is_apart = text.marks.iter().any(|mark| {
                        matches!(mark.kind, MarkKind::Code | MarkKind::Link { .. })
                            && mark.range.start < range.end
                            && mark.range.end > range.start
                    });
                    let mut spellings = text.spellings.0.iter();
                    let is_escaped = spellings.any(|it| range.contains(&it.range.start));
                    if labels.contains(&footnote_key(&label)) && !is_apart && !is_escaped {
                        from = range.start + ATOM.len_utf8();
                        text.replace_with_atom(range, Atom::Footnote { label });
                    }
                }
            }
        }
    }
}

/// How many containers of a pasted block stand for those it is pasted into.
fn shared(target: &[Container], pasted: &[Container], is_blank: bool) -> usize {
    let is_same = |(target, pasted): (&Container, &Container)| match (target, pasted) {
        (Container::Item { .. }, Container::Item { .. })
        | (Container::Quote { .. }, Container::Quote { .. }) => true,
        (Container::Footnote { label, .. }, Container::Footnote { label: other, .. }) => {
            label == other
        }
        _ => false,
    };
    let most = if is_blank { MAX_DEPTH } else { 1 };
    (1..=most.min(target.len()).min(pasted.len()))
        .rev()
        .find(|count| {
            target[target.len() - count..]
                .iter()
                .zip(pasted)
                .all(is_same)
        })
        .unwrap_or(0)
}

/// Writes links in full, without definitions from elsewhere in the note.
fn stand_alone(block: &mut Block) {
    let links = &mut block.style.links;
    links.retain(|link| !matches!(link.form, LinkForm::Reference { .. }));
}

fn is_empty(text: &Text) -> bool {
    text.text.is_empty()
}

fn unix(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace(ATOM, "")
}
