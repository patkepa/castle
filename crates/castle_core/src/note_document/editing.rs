//! Editing a note: the selection, what keys do to the text, and undo.
//!
//! This knows nothing about how a note is drawn.

use std::{ops::Range, time::Instant};

use unicode_segmentation::UnicodeSegmentation;

use self::history::{History, RunKind};
pub use self::structure::BlockKind;
use super::{
    ATOM, Block, BlockId, Container, Content, MarkKind, NoteDocument, Shape, Text, take_over,
};

mod clipboard;
mod commands;
mod conversions;
mod formatting;
mod header;
mod history;
mod structure;
#[cfg(test)]
mod tests;
mod versions;

/// What a caret can carry along.
const FORMATS: [MarkKind; 4] = [
    MarkKind::Bold,
    MarkKind::Italic,
    MarkKind::Strike,
    MarkKind::Code,
];

/// A row and column of a table.
type Cell = Option<(usize, usize)>;

/// A place in the text of a block, or of one cell of a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub block: BlockId,
    pub cell: Cell,
    /// In bytes.
    pub offset: usize,
}

/// The text between two places. The caret is at `head`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Position,
    pub head: Position,
}

impl Selection {
    pub fn caret(at: Position) -> Self {
        Self {
            anchor: at,
            head: at,
        }
    }

    pub fn is_caret(&self) -> bool {
        self.anchor == self.head
    }
}

/// How far the caret moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Character,
    Word,
    Block,
    Document,
}

#[derive(Clone)]
pub struct EditorState {
    document: NoteDocument,
    selection: Selection,
    /// The formatting of what is typed next, if it is not that of the text
    /// before it.
    pending: Option<Vec<MarkKind>>,
    /// A block that Enter would convert, had that not been undone.
    declined: Option<BlockId>,
    /// The third dash already started the paragraph that Enter would add.
    just_typed_divider: bool,
    history: History,
    changes: Vec<(Range<usize>, usize)>,
}

impl EditorState {
    /// A Markdown field owns only the body. A first heading belongs to the text,
    /// and typing into an empty field shouldn't add a file's final newline.
    pub fn for_field(source: &str) -> Self {
        let mut document = NoteDocument::read_fragment(source);
        document.frame.field = true;
        if source.is_empty() {
            document.frame.ends_open = true;
        }
        Self::new(document)
    }

    pub fn new(mut document: NoteDocument) -> Self {
        let is_text = |block: &Block| !leaves(block).is_empty();
        if !document.blocks.iter().any(is_text) {
            document.insert(document.blocks.len(), Vec::new(), empty());
        }
        let first = document.blocks.iter().find(|block| is_text(block));
        let start = first.map_or_else(|| unreachable!("a block with text"), start_of);
        Self {
            document,
            selection: Selection::caret(start),
            pending: None,
            declined: None,
            just_typed_divider: false,
            history: History::default(),
            changes: Vec::new(),
        }
    }

    pub fn document(&self) -> &NoteDocument {
        &self.document
    }

    /// Plain empty paragraphs have no representation in the saved Markdown.
    /// Keep their places when resuming an edit in the same revision.
    pub fn empty_paragraphs(&self) -> Vec<usize> {
        self.document
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(index, block)| is_empty_paragraph(block).then_some(index))
            .collect()
    }

    /// Restore the gaps before laying out a freshly loaded document, without
    /// creating an edit or an undo step.
    pub fn with_empty_paragraphs(self, indices: &[usize]) -> Self {
        if indices.is_empty() {
            return self;
        }
        let mut document = self.document;
        // An otherwise uneditable note already got a paragraph in new().
        let blocks = std::mem::take(&mut document.blocks);
        let mut blocks = blocks
            .into_iter()
            .filter(|block| !is_empty_paragraph(block));
        for &index in indices {
            let count = index.saturating_sub(document.blocks.len());
            document.blocks.extend(blocks.by_ref().take(count));
            document.insert(document.blocks.len(), Vec::new(), empty());
        }
        document.blocks.extend(blocks);
        Self::new(document)
    }

    pub fn selection(&self) -> Selection {
        self.selection
    }

    /// Ends the undo step.
    pub fn select(&mut self, selection: Selection) {
        self.just_typed_divider = false;
        self.selection = Selection {
            anchor: self.nearest(selection.anchor),
            head: self.nearest(selection.head),
        };
        self.pending = None;
        self.history.end_run();
    }

    pub fn select_all(&mut self) {
        let head = self.selection.head;
        self.select(Selection {
            anchor: self.next(head, Unit::Document, false),
            head: self.next(head, Unit::Document, true),
        });
    }

    /// The text that a position is in, also that of code and literal blocks.
    pub fn text_of(&self, position: Position) -> &str {
        self.document
            .index_of(position.block)
            .map_or("", |index| self.text_at(index, position.cell))
    }

    /// The start and end of the selection, in the order of the document.
    pub fn range(&self) -> (Position, Position) {
        let Selection { anchor, head } = self.selection;
        let key = |at: Position| (self.document.index_of(at.block), at.cell, at.offset);
        if key(anchor) <= key(head) {
            (anchor, head)
        } else {
            (head, anchor)
        }
    }

    /// Blocks that changed since the last call. Each change gives a range as
    /// it was before that change, and how many blocks took its place.
    pub fn take_changes(&mut self) -> Vec<(Range<usize>, usize)> {
        std::mem::take(&mut self.changes)
    }

    /// Replaces the selection. Text is taken as it is.
    pub fn insert(&mut self, text: &str, now: Instant) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.run(RunKind::Typing, now, |state| {
            state.remove_selection();
            state.put(&text);
        });
    }

    /// Puts text that is still being composed in place of `replaced`, in the
    /// text the caret is in. With nothing to replace, it takes the place of
    /// the selection. A composition is part of the typing around it.
    pub fn compose(&mut self, replaced: Range<usize>, text: &str, now: Instant) {
        let text = text.replace(['\r', '\n'], " ");
        if !replaced.is_empty() {
            self.history.extend_run(now);
        }
        self.run(RunKind::Typing, now, |state| {
            if replaced.is_empty() {
                state.remove_selection();
                return state.put(&text);
            }
            let at = Position {
                offset: replaced.start + text.len(),
                ..state.selection.head
            };
            let index = state.caret_index();
            state.change(index, |block| replace_in(block, at.cell, replaced, &text));
            state.selection = Selection::caret(at);
        });
    }

    /// Deletes the selection, or everything between the caret and `to`.
    pub fn delete(&mut self, to: Position, now: Instant) {
        self.run(RunKind::Deleting, now, |state| {
            if state.selection.is_caret() {
                state.selection.anchor = state.nearest(to);
            }
            state.remove_selection();
        });
        self.pending = None;
    }

    /// Where the caret goes from `from`. Blocks without text are skipped.
    pub fn next(&self, from: Position, unit: Unit, forward: bool) -> Position {
        let from = self.nearest(from);
        let text = self.text_of(from);
        let edge = if forward { text.len() } else { 0 };
        let at = |offset| Position { offset, ..from };
        match unit {
            Unit::Character | Unit::Word if from.offset != edge => at(match (unit, forward) {
                (Unit::Character, true) => next_character(text, from.offset),
                (Unit::Character, false) => previous_character(text, from.offset),
                (_, true) => next_word(text, from.offset),
                (_, false) => previous_word(text, from.offset),
            }),
            Unit::Character => self.leaf_beside(from, forward).unwrap_or(from),
            Unit::Word => match self.leaf_beside(from, forward) {
                Some(beside) if self.text_of(beside).is_empty() => beside,
                Some(beside) => self.next(beside, unit, forward),
                None => from,
            },
            Unit::Block if from.offset != edge => at(edge),
            Unit::Block => self.leaf_beside(from, forward).map_or(from, |beside| {
                let edge = if forward {
                    self.text_of(beside).len()
                } else {
                    0
                };
                Position {
                    offset: edge,
                    ..beside
                }
            }),
            Unit::Document => {
                let mut blocks = self.document.blocks.iter();
                let found = if forward {
                    blocks.rfind(|block| !leaves(block).is_empty()).map(end_of)
                } else {
                    blocks.find(|block| !leaves(block).is_empty()).map(start_of)
                };
                found.unwrap_or(from)
            }
        }
    }

    /// The near end of the text before or after the one `from` is in.
    fn leaf_beside(&self, from: Position, forward: bool) -> Option<Position> {
        let index = self.document.index_of(from.block)?;
        let block = &self.document.blocks[index];
        let cells = leaves(block);
        let here = cells.iter().position(|cell| *cell == from.cell)?;
        let beside = if forward {
            here + 1
        } else {
            here.wrapping_sub(1)
        };
        if let Some(cell) = cells.get(beside) {
            return Some(Position {
                block: block.id,
                cell: *cell,
                offset: if forward {
                    0
                } else {
                    leaf_text(block, *cell).len()
                },
            });
        }
        let has_text = |block: &&Block| !leaves(block).is_empty();
        if forward {
            let mut later = self.document.blocks[index + 1..].iter();
            later.find(has_text).map(start_of)
        } else {
            let mut earlier = self.document.blocks[..index].iter();
            earlier.rfind(has_text).map(end_of)
        }
    }

    /// The position itself if the caret can be there.
    fn nearest(&self, position: Position) -> Position {
        let Some(index) = self.document.index_of(position.block) else {
            return self.selection.head;
        };
        let block = &self.document.blocks[index];
        if !leaves(block).contains(&position.cell) {
            return self.selection.head;
        }
        let text = leaf_text(block, position.cell);
        let mut offset = position.offset.min(text.len());
        while !text.is_char_boundary(offset) {
            offset -= 1;
        }
        Position { offset, ..position }
    }

    fn text_at(&self, index: usize, cell: Cell) -> &str {
        leaf_text(&self.document.blocks[index], cell)
    }

    fn caret_index(&self) -> usize {
        self.document
            .index_of(self.selection.head.block)
            .unwrap_or_default()
    }

    /// Changes one block.
    fn change(&mut self, index: usize, edit: impl FnOnce(&mut Block)) {
        let mut block = self.document.blocks[index].clone();
        edit(&mut block);
        self.swap(index..index + 1, vec![block]);
    }

    fn change_text(&mut self, at: Position, edit: impl FnOnce(&mut Text)) {
        if let Some(index) = self.document.index_of(at.block) {
            self.change(index, |block| {
                if let Some(text) = block.text_at_mut(at.cell) {
                    edit(text);
                }
            });
        }
    }

    /// Adds text at the caret, with the formatting that is due there.
    fn put(&mut self, text: &str) {
        let mut text = text.replace(ATOM, "");
        let pending = self.pending.take();
        if text.is_empty() {
            return;
        }
        self.make_room_beside_math();
        let at = self.selection.head;
        let index = self.caret_index();
        let content = &self.document.blocks[index].content;
        if matches!(content, Content::Heading { .. } | Content::Table(_)) {
            text = text.replace('\n', " ");
        }
        let range = at.offset..at.offset + text.len();
        self.change(index, |block| {
            replace_in(block, at.cell, at.offset..at.offset, &text);
            if let Some(kinds) = pending
                && let Some(text) = block.text_at_mut(at.cell)
            {
                for kind in FORMATS {
                    text.set_mark(range.clone(), &kind, kinds.contains(&kind));
                }
            }
        });
        self.selection = Selection::caret(Position {
            offset: range.end,
            ..at
        });
    }

    /// Joins what is left of the first and last block.
    fn remove_selection(&mut self) {
        if self.selection.is_caret() {
            return;
        }
        let (start, end) = self.range();
        let (Some(first), Some(last)) = (
            self.document.index_of(start.block),
            self.document.index_of(end.block),
        ) else {
            return;
        };
        self.selection = Selection::caret(start);
        if first == last {
            self.change(first, |block| cut(block, Some(start), Some(end)));
            return;
        }

        let blocks = &self.document.blocks;
        let (opening, closing) = (&blocks[first], &blocks[last]);
        let is_whole = start == start_of(opening);
        let ends_whole = end == end_of(closing);
        let mut head = opening.clone();
        if is_whole && (opening.text().is_none() || ends_whole) {
            head.set_content(empty());
            self.selection = Selection::caret(Position {
                block: start.block,
                cell: None,
                offset: 0,
            });
        } else {
            cut(&mut head, Some(start), None);
        }
        let mut tail = closing.clone();
        cut(&mut tail, None, Some(end));
        let joins = head.accepts_prose() && tail.accepts_prose();
        let is_empty = tail.text().is_some_and(|text| text.text.is_empty());

        let mut kept = Vec::new();
        // What later blocks take over from the blocks that go.
        let mut gone: Vec<Vec<Container>> = Vec::new();
        for block in &blocks[first + 1..last] {
            if block.shape() == Shape::Hidden {
                let mut block = block.clone();
                follow(&mut block, &mut gone);
                kept.push(block);
            } else {
                gone.push(block.containers.clone());
            }
        }
        let mut until = last + 1;
        if joins || is_empty || (ends_whole && tail.text().is_none()) {
            if joins && let Some(text) = tail.text_mut() {
                let text = std::mem::take(text);
                append(&mut head, text);
                head.style.links.append(&mut tail.style.links);
            }
            // The rest of an item goes along with its text.
            let item = closing.containers.iter().rposition(|container| {
                container.is_first() && matches!(container, Container::Item { .. })
            });
            if let Some(level) = item.filter(|_| joins) {
                let mut item = closing.containers[..=level].to_vec();
                item.iter_mut()
                    .for_each(|container| container.set_first(false));
                let mut target = head.containers.clone();
                target
                    .iter_mut()
                    .for_each(|container| container.set_first(false));
                while let Some(block) = blocks.get(until).filter(|block| is_in(block, &item)) {
                    let mut block = block.clone();
                    let mut containers = target.clone();
                    containers.extend_from_slice(&block.containers[item.len()..]);
                    block.set_containers(containers);
                    kept.push(block);
                    until += 1;
                }
            }
            gone.push(closing.containers.clone());
        } else {
            follow(&mut tail, &mut gone);
            kept.push(tail);
        }
        if let Some(next) = blocks.get(until) {
            let mut next = next.clone();
            if follow(&mut next, &mut gone) {
                kept.push(next);
                until += 1;
            }
        }
        kept.insert(0, head);
        self.swap_joined(first..until, kept);
        self.renumber(first..first + 1);
    }

    /// Swaps blocks, and begins containers anew where they no longer continue
    /// the block before.
    fn swap_joined(&mut self, range: Range<usize>, mut blocks: Vec<Block>) {
        let mut before = match range.start.checked_sub(1) {
            Some(index) => self.document.blocks[index].containers.clone(),
            None => Vec::new(),
        };
        let mut end = range.end;
        let mut index = 0;
        loop {
            if index == blocks.len() {
                // The block after them may have to change too.
                let Some(next) = self.document.blocks.get(end) else {
                    break;
                };
                if end > range.end || begins_anew(&next.containers, &before).is_none() {
                    break;
                }
                blocks.push(next.clone());
                end += 1;
            }
            if let Some(containers) = begins_anew(&blocks[index].containers, &before) {
                blocks[index].set_containers(containers);
            }
            before.clone_from(&blocks[index].containers);
            index += 1;
        }
        self.swap(range.start..end, blocks);
    }
}

fn empty() -> Content {
    Content::Paragraph(Text::default())
}

fn is_empty_paragraph(block: &Block) -> bool {
    block.containers.is_empty()
        && matches!(&block.content, Content::Paragraph(text) if text.text.is_empty())
}

/// The texts of a block that the caret can be in.
pub(super) fn leaves(block: &Block) -> Vec<Cell> {
    match &block.content {
        Content::Divider | Content::Raw { hidden: true, .. } => Vec::new(),
        // Cells beyond the last column are not shown.
        Content::Table(table) => table
            .rows
            .iter()
            .enumerate()
            .flat_map(|(row, cells)| {
                let columns = cells.cells().len().min(table.alignments.len());
                (0..columns).map(move |column| Some((row, column)))
            })
            .collect(),
        _ => vec![None],
    }
}

pub(super) fn leaf_text(block: &Block, cell: Cell) -> &str {
    match &block.content {
        Content::Code { code, .. } => code,
        Content::Raw { text, .. } => text,
        _ => block.text_at(cell).map_or("", |text| &text.text),
    }
}

/// Of a block that has text.
fn start_of(block: &Block) -> Position {
    Position {
        block: block.id,
        cell: leaves(block).first().copied().flatten(),
        offset: 0,
    }
}

fn end_of(block: &Block) -> Position {
    let cell = leaves(block).last().copied().flatten();
    Position {
        block: block.id,
        cell,
        offset: leaf_text(block, cell).len(),
    }
}

fn replace_in(block: &mut Block, cell: Cell, range: Range<usize>, with: &str) {
    let source = match &mut block.content {
        Content::Code { code, .. } => code,
        Content::Raw { text, .. } => text,
        _ => {
            if let Some(text) = block.text_at_mut(cell) {
                text.replace(range, with);
            }
            return;
        }
    };
    source.replace_range(range, with);
    if source.is_empty() && matches!(block.content, Content::Raw { .. }) {
        block.content = empty();
    }
    block.forget_lines();
}

/// Removes the text between two places in a block, or up to one of its ends.
fn cut(block: &mut Block, from: Option<Position>, to: Option<Position>) {
    let start = from.unwrap_or_else(|| start_of(block));
    let end = to.unwrap_or_else(|| end_of(block));
    for cell in leaves(block) {
        if cell < start.cell || cell > end.cell {
            continue;
        }
        let from = if cell == start.cell { start.offset } else { 0 };
        let to = if cell == end.cell {
            end.offset
        } else {
            leaf_text(block, cell).len()
        };
        if from < to {
            replace_in(block, cell, from..to, "");
        }
    }
}

/// Joins text to the end of a paragraph or heading.
fn append(block: &mut Block, mut text: Text) {
    if matches!(block.content, Content::Heading { .. }) {
        text.join_lines();
    }
    if let Some(before) = block.text_mut() {
        before.append(text);
    }
}

/// Begins what the blocks in `gone` began, as far as `block` was in it. Says
/// whether that changed the block.
fn follow(block: &mut Block, gone: &mut Vec<Vec<Container>>) -> bool {
    let mut containers = block.containers.clone();
    // Each took over from the one before it.
    let mut before: Vec<Container> = Vec::new();
    for mut next in gone.drain(..) {
        take_over(&mut next, &before);
        before = next;
    }
    take_over(&mut containers, &before);
    let changes = containers != block.containers;
    if changes {
        block.set_containers(containers);
    }
    changes
}

/// Whether a block goes on in these containers.
fn is_in(block: &Block, containers: &[Container]) -> bool {
    block.containers.len() >= containers.len()
        && block
            .containers
            .iter()
            .zip(containers)
            .all(|(this, other)| !this.is_first() && this.continues(other))
}

/// The containers with those begun that do not continue `before`, if any.
fn begins_anew(containers: &[Container], before: &[Container]) -> Option<Vec<Container>> {
    let continued = containers
        .iter()
        .zip(before)
        .take_while(|(container, before)| !container.is_first() && container.continues(before))
        .count();
    let rest = &containers[continued..];
    if rest.iter().all(Container::is_first) {
        return None;
    }
    let mut containers = containers.to_vec();
    for container in &mut containers[continued..] {
        container.set_first(true);
    }
    Some(containers)
}

/// The end of the character at `at`, as people count them.
fn next_character(text: &str, at: usize) -> usize {
    let rest = &text[at..];
    if rest.starts_with(ATOM) {
        return at + ATOM.len_utf8();
    }
    let piece = rest.split(ATOM).next().unwrap_or_default();
    at + piece.graphemes(true).next().map_or(0, str::len)
}

fn previous_character(text: &str, at: usize) -> usize {
    let before = &text[..at];
    if before.ends_with(ATOM) {
        return at - ATOM.len_utf8();
    }
    let piece = before.rsplit(ATOM).next().unwrap_or_default();
    at - piece.graphemes(true).next_back().map_or(0, str::len)
}

/// Links and emoji count as words too.
fn words(text: &str) -> impl DoubleEndedIterator<Item = Range<usize>> {
    let is_word = |c: char| {
        c.is_alphanumeric()
            || matches!(c, ATOM | '\u{2300}'..='\u{23ff}' | '\u{2600}'..='\u{27bf}')
            || matches!(c, '\u{2b00}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}')
    };
    text.split_word_bound_indices()
        .filter(move |(_, part)| part.contains(is_word))
        .map(|(start, part)| start..start + part.len())
}

fn next_word(text: &str, at: usize) -> usize {
    let mut words = words(text).map(|word| word.end);
    words.find(|end| *end > at).unwrap_or(text.len())
}

fn previous_word(text: &str, at: usize) -> usize {
    let mut words = words(text).map(|word| word.start);
    words.rfind(|start| *start < at).unwrap_or(0)
}
