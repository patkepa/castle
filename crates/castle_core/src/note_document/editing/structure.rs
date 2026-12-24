//! Enter, Backspace, Tab and block types.

use std::{collections::HashMap, ops::Range, time::Instant};

use super::{
    EditorState, Position, Selection, Unit, empty, end_of, is_in, leaf_text, leaves, replace_in,
    start_of,
};
use crate::note_document::{
    Block, BlockId, Container, Content, Marker, Shape, Text, read::MAX_DEPTH, write::source_of,
};

/// What a block can be turned into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    Heading(u8),
    Bullets,
    Numbers,
    Checklist,
    Quote,
    Code,
}

impl EditorState {
    /// Starts a new line, paragraph or item.
    pub fn enter(&mut self) {
        if std::mem::take(&mut self.just_typed_divider) {
            return;
        }
        // One that was undone stays as it was typed.
        let is_declined = self.declined.take() == Some(self.selection.head.block);
        if !is_declined && self.convert_line() {
            return;
        }
        self.step(|state| {
            state.remove_selection();
            state.split();
        });
        self.pending = None;
    }

    /// Adds an empty paragraph after the last block, or before the first one,
    /// if nothing could be typed there otherwise. Returns whether it did.
    pub fn make_room(&mut self, below: bool) -> bool {
        let blocks = &self.document.blocks;
        let mut shown = blocks.iter().map(Block::shape);
        let is_shown = |shape: &Shape| *shape != Shape::Hidden;
        let shape = if below {
            shown.rfind(is_shown)
        } else {
            shown.find(is_shown)
        };
        if !matches!(
            shape,
            Some(Shape::Code | Shape::Table | Shape::Divider | Shape::Raw)
        ) {
            return false;
        }
        let index = if below { blocks.len() } else { 0 };
        self.step(|state| {
            let block = state.document.new_block(Vec::new(), empty());
            state.selection = Selection::caret(start_of(&block));
            state.swap(index..index, vec![block]);
        });
        self.pending = None;
        true
    }

    /// Breaks the line without starting a paragraph.
    pub fn line_break(&mut self) {
        let index = self.caret_index();
        match self.document.blocks[index].content {
            Content::Heading { .. } | Content::Table(_) => self.enter(),
            _ => self.step(|state| {
                state.remove_selection();
                state.put("\n");
            }),
        }
    }

    /// Deletes before the caret, or the selection. At the start of a block, it
    /// first takes away what the block is, and then the gap before it.
    pub fn backspace(&mut self, unit: Unit, now: Instant) {
        let caret = self.selection.head;
        if !self.selection.is_caret() || caret.offset > 0 {
            let to = self.next(caret, unit, false);
            return self.delete(to, now);
        }
        self.step(Self::unformat);
        self.pending = None;
    }

    /// Deletes after the caret, or the selection.
    pub fn delete_forward(&mut self, unit: Unit, now: Instant) {
        let caret = self.selection.head;
        if !self.selection.is_caret() || caret.offset < self.text_of(caret).len() {
            let to = self.next(caret, unit, true);
            return self.delete(to, now);
        }
        self.step(|state| {
            let index = state.caret_index();
            if caret.cell.is_none()
                && let Some(next) = state.visible(index, true)
            {
                state.join(index, next, false);
            }
        });
        self.pending = None;
    }

    /// Tab, or Shift+Tab. `false` when there is nothing to do here.
    pub fn indent(&mut self, outdent: bool) -> bool {
        let index = self.caret_index();
        let blocks = &self.document.blocks;
        let is_caret = self.selection.is_caret();
        match blocks[index].content {
            Content::Table(_) if is_caret => {
                let mut at = self.selection.head;
                let cells = leaves(&blocks[index]);
                let here = cells.iter().position(|cell| *cell == at.cell);
                let next = here.and_then(|here| {
                    cells.get(if outdent {
                        here.wrapping_sub(1)
                    } else {
                        here + 1
                    })
                });
                if let Some(cell) = next {
                    at.cell = *cell;
                    at.offset = leaf_text(&blocks[index], *cell).len();
                    self.select(Selection::caret(at));
                }
                true
            }
            Content::Code { .. } if self.selection.anchor.block == self.selection.head.block => {
                self.step(|state| state.indent_code(index, outdent));
                true
            }
            _ => self.step(|state| state.indent_items(outdent)),
        }
    }

    /// Turns every selected block into `kind`, or back into paragraphs if they
    /// all are that already.
    pub fn set_block(&mut self, kind: BlockKind) {
        self.step(|state| state.set_blocks(kind));
        self.pending = None;
    }

    /// Ticks or clears the box beside a block.
    pub fn toggle_checked(&mut self, block: BlockId) {
        let Some(index) = self.document.index_of(block) else {
            return;
        };
        let containers = self.document.blocks[index].containers.iter().enumerate();
        let found = containers
            .rev()
            .find_map(|(level, container)| match container {
                Container::Item {
                    checked: Some(checked),
                    first: true,
                    ..
                } => Some((level, *checked)),
                _ => None,
            });
        if let Some((level, checked)) = found {
            self.step(|state| {
                state.change(index, |block| {
                    block.set_checked(level, !checked);
                });
            });
        }
    }

    pub(super) fn make_room_beside_math(&mut self) {
        let index = self.caret_index();
        if self.document.blocks[index].is_display_math() {
            let before = self.selection.head.offset == 0;
            self.split();
            if before {
                self.selection = Selection::caret(start_of(&self.document.blocks[index]));
            }
        }
    }

    fn split(&mut self) {
        let caret = self.selection.head;
        let index = self.caret_index();
        let block = &self.document.blocks[index];
        match &block.content {
            Content::Table(_) => return self.move_down(index),
            Content::Code { code: source, .. } | Content::Raw { text: source, .. } => {
                if caret.offset == source.len() && source.ends_with('\n') {
                    return self.leave_code(index);
                }
                let line = source[..caret.offset]
                    .rsplit('\n')
                    .next()
                    .unwrap_or_default();
                let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
                let text = format!("\n{}", &line[..indent]);
                return self.put(&text);
            }
            _ => {}
        }
        let Some(text) = block.text() else {
            return;
        };
        let is_paragraph = matches!(block.content, Content::Paragraph(_));
        if text.text.is_empty() && is_paragraph && !block.containers.is_empty() {
            return self.leave(index);
        }
        let item =
            item_level(&block.containers).filter(|level| level + 1 == block.containers.len());
        let mut containers = block.containers.clone();
        if caret.offset == 0 && !text.text.is_empty() {
            // Room above. The text itself stays as it is.
            let mut below = containers.clone();
            below
                .iter_mut()
                .for_each(|container| container.set_first(false));
            if let Some(level) = item.filter(|level| containers[*level].is_first()) {
                below[level] = self.next_item(index, level);
                if let Container::Item { checked, .. } = &containers[level] {
                    let was = *checked;
                    set_box(&mut below[level], was);
                    set_box(&mut containers[level], was.map(|_| false));
                }
            }
            let above = self.document.new_block(containers, empty());
            let mut block = self.document.blocks[index].clone();
            if block.containers != below {
                block.set_containers(below);
            }
            self.swap_joined(index..index + 1, vec![above, block]);
            return self.renumber(index..index + 2);
        }
        containers
            .iter_mut()
            .for_each(|container| container.set_first(false));
        if let Some(level) = item {
            containers[level] = self.next_item(index, level);
        }
        let at_end = caret.offset == text.text.len();
        let mut block = self.document.blocks[index].clone();
        let mut rest = Text::default();
        if !at_end && let Some(text) = block.text_mut() {
            rest = text.split_off(caret.offset);
            rest.trim_start();
            text.trim_end();
        }
        let content = match block.content {
            Content::Heading { level, .. } if !at_end => Content::Heading { level, text: rest },
            _ => Content::Paragraph(rest),
        };
        let mut below = self.document.new_block(containers, content);
        below.style.clone_from(&block.style);
        below.style.underlined = false;
        let caret = start_of(&below);
        self.swap_joined(index..index + 1, vec![block, below]);
        self.selection = Selection::caret(caret);
        self.renumber(index..index + 2);
    }

    /// An item for what comes after the one at `level`.
    fn next_item(&self, index: usize, level: usize) -> Container {
        let opener = self.item_start(index, level);
        let mut item = self.document.blocks[opener].containers[level].clone();
        let repeats = self.repeats(opener, level);
        if let Container::Item {
            marker,
            checked,
            first,
        } = &mut item
        {
            if let Marker::Number { value, .. } = marker
                && !repeats
            {
                *value = value.saturating_add(1);
            }
            *checked = checked.map(|_| false);
            *first = true;
        }
        item
    }

    fn move_down(&mut self, index: usize) {
        let caret = self.selection.head;
        let block = &self.document.blocks[index];
        let below = caret.cell.map(|(row, column)| Some((row + 1, column)));
        if let Some(cell) = below.filter(|cell| leaves(block).contains(cell)) {
            self.selection = Selection::caret(Position {
                cell,
                offset: leaf_text(block, cell).len(),
                ..caret
            });
            return;
        }
        match self.document.blocks.get(index + 1) {
            Some(next) if next.text().is_some() => {
                self.selection = Selection::caret(start_of(next));
            }
            _ => self.paragraph_after(index),
        }
    }

    fn leave_code(&mut self, index: usize) {
        self.change(index, |block| {
            let end = leaf_text(block, None).len();
            replace_in(block, None, end - 1..end, "");
        });
        self.paragraph_after(index);
    }

    /// Adds an empty paragraph beside a block and moves the caret there.
    pub(super) fn paragraph_after(&mut self, index: usize) {
        let mut containers = self.document.blocks[index].containers.clone();
        containers
            .iter_mut()
            .for_each(|container| container.set_first(false));
        let below = self.document.new_block(containers, empty());
        self.selection = Selection::caret(start_of(&below));
        self.swap_joined(index + 1..index + 1, vec![below]);
    }

    /// Takes an empty paragraph out of the list or quote it is in.
    fn leave(&mut self, index: usize) {
        let block = &self.document.blocks[index];
        let level = block.containers.len() - 1;
        let innermost = &block.containers[level];
        if !matches!(innermost, Container::Item { .. }) {
            return self.lift(index, level);
        }
        if !innermost.is_first() {
            // What is left of an item becomes the next one.
            let mut containers = block.containers.clone();
            containers[level] = self.next_item(index, level);
            let mut block = block.clone();
            block.set_containers(containers);
            self.swap_joined(index..index + 1, vec![block]);
            return self.renumber(index..index + 1);
        }
        if !self.outdent(index..index + 1, level) {
            self.lift(index, level);
        }
    }

    /// Backspace at the start of a block.
    fn unformat(&mut self) {
        let caret = self.selection.head;
        let index = self.caret_index();
        let block = &self.document.blocks[index];
        if caret.cell.is_some() {
            return;
        }
        if block.text().is_some() {
            if matches!(block.content, Content::Heading { .. }) {
                return self.change(index, |block| {
                    if let Some(text) = block.text_mut() {
                        let text = std::mem::take(text);
                        block.set_content(Content::Paragraph(text));
                    }
                });
            }
            let level = block.containers.len().wrapping_sub(1);
            if block.containers.last().is_some_and(Container::is_first) {
                return self.lift(index, level);
            }
        } else if leaf_text(block, None).is_empty() {
            return self.change(index, |block| block.set_content(empty()));
        }
        if let Some(before) = self.visible(index, false) {
            self.join(before, index, true);
        }
    }

    /// Joins two blocks with nothing visible between them. The caret is in the
    /// second one if `back`, and in the first one otherwise.
    fn join(&mut self, first: usize, second: usize, back: bool) {
        let is_empty = |block: &Block| block.text().is_some_and(|text| text.text.is_empty());
        let blocks = &self.document.blocks;
        let (one, other) = (&blocks[first], &blocks[second]);
        let (here, beside) = if back {
            (second, first)
        } else {
            (first, second)
        };
        if blocks[beside].shape() == Shape::Divider {
            return self.remove_block(beside);
        }
        if is_empty(one) && (one.containers.is_empty() || !back) {
            // Its neighbor stays what it is.
            if !back {
                self.selection = Selection::caret(start_of(other));
            }
            return self.remove_block(first);
        }
        if one.accepts_prose() && other.accepts_prose() {
            self.selection = Selection {
                anchor: end_of(one),
                head: start_of(other),
            };
            self.remove_selection();
            return self.renumber(first..first + 1);
        }
        if back {
            self.selection = Selection::caret(end_of(one));
        }
        if is_empty(&self.document.blocks[here]) {
            if !back {
                self.selection = Selection::caret(start_of(&self.document.blocks[beside]));
            }
            self.remove_block(here);
        }
    }

    fn remove_block(&mut self, index: usize) {
        let blocks = &self.document.blocks;
        let mut next = blocks.get(index + 1).cloned();
        if let Some(next) = &mut next {
            super::follow(next, &mut vec![blocks[index].containers.clone()]);
        }
        let end = index + 1 + usize::from(next.is_some());
        self.swap_joined(index..end, next.into_iter().collect());
        self.renumber(index..index + 1);
    }

    /// The next block that shows something.
    fn visible(&self, from: usize, forward: bool) -> Option<usize> {
        let is_visible = |index: &usize| self.document.blocks[*index].shape() != Shape::Hidden;
        if forward {
            (from + 1..self.document.blocks.len()).find(is_visible)
        } else {
            (0..from).rfind(is_visible)
        }
    }

    /// Takes a block out of one of its containers. An item goes away with it,
    /// so that everything in the item comes along.
    fn lift(&mut self, index: usize, level: usize) {
        let blocks = &self.document.blocks;
        let is_item = matches!(blocks[index].containers[level], Container::Item { .. });
        let end = if is_item {
            self.item_end(index, level)
        } else {
            index + 1
        };
        let lifted = blocks[index..end]
            .iter()
            .map(|block| {
                let mut block = block.clone();
                let mut containers = block.containers.clone();
                containers.remove(level);
                block.set_containers(containers);
                block
            })
            .collect();
        self.swap_joined(index..end, lifted);
        self.renumber(index..end);
    }

    fn indent_code(&mut self, index: usize, outdent: bool) {
        let (start, end) = self.range();
        let code = self.text_at(index, None).to_owned();
        let step = if code.lines().any(|line| line.starts_with('\t')) {
            "\t"
        } else {
            "    "
        };
        if !outdent && start == end {
            return self.put(step);
        }
        let first = code[..start.offset].rfind('\n').map_or(0, |at| at + 1);
        let starts = std::iter::once(first).chain(
            code[first..end.offset]
                .match_indices('\n')
                .map(|(at, _)| first + at + 1),
        );
        let mut selection = self.selection;
        let mut changed = code.clone();
        for at in starts.collect::<Vec<_>>().into_iter().rev() {
            let line = code[at..].split('\n').next().unwrap_or_default();
            let (gone, added) = if outdent {
                let spaces = line.len() - line.trim_start_matches(' ').len();
                (usize::from(line.starts_with('\t')).max(spaces.min(4)), "")
            } else if line.trim().is_empty() {
                (0, "")
            } else {
                (0, step)
            };
            changed.replace_range(at..at + gone, added);
            for end in [&mut selection.anchor, &mut selection.head] {
                if end.offset >= at + gone {
                    end.offset = end.offset - gone + added.len();
                } else if end.offset > at {
                    end.offset = at;
                }
            }
        }
        if changed != code {
            self.change(index, |block| {
                replace_in(block, None, 0..code.len(), &changed);
            });
            self.selection = selection;
        }
    }

    /// The selected blocks.
    pub(super) fn selected(&self) -> Range<usize> {
        let (start, end) = self.range();
        let index = |at: Position| self.document.index_of(at.block).unwrap_or_default();
        index(start)..index(end) + 1
    }

    fn indent_items(&mut self, outdent: bool) -> bool {
        let selected = self.selected();
        let levels = self.document.blocks[selected.clone()]
            .iter()
            .filter_map(|block| item_level(&block.containers));
        let Some(level) = levels.min() else {
            return false;
        };
        let blocks = &self.document.blocks;
        let is_inside = |index: &usize| blocks[*index].containers.len() > level;
        let (Some(first), Some(last)) = (
            selected.clone().find(is_inside),
            selected.clone().rfind(is_inside),
        ) else {
            return false;
        };
        if !matches!(blocks[first].containers[level], Container::Item { .. })
            || !matches!(blocks[last].containers[level], Container::Item { .. })
        {
            return false;
        }
        let items = self.item_start(first, level)..last + 1;
        if outdent {
            self.outdent(items, level)
        } else {
            self.nest(items, level)
        }
    }

    /// Makes items children of the one before them.
    fn nest(&mut self, items: Range<usize>, level: usize) -> bool {
        let blocks = &self.document.blocks;
        let first = &blocks[items.start].containers;
        let Some(before) = items
            .start
            .checked_sub(1)
            .map(|index| &blocks[index].containers)
        else {
            return false;
        };
        let is_sibling = before.len() > level
            && first[..level].iter().all(|container| !container.is_first())
            && first[level].continues_list(&before[level]);
        let end = self.item_end(items.end - 1, level);
        let is_deep = blocks[items.start..end]
            .iter()
            .any(|block| block.containers.len() >= MAX_DEPTH);
        if !is_sibling || is_deep {
            return false;
        }
        let mut parent = before[level].clone();
        parent.set_first(false);
        // Joins the list that the new parent ends with.
        let list = before.get(level + 1).and_then(item_marker);
        let starts = matches!(item_marker(&first[level]), Some(Marker::Number { .. }));
        let mut nested = blocks[items.start..end].to_vec();
        for (index, block) in nested.iter_mut().enumerate() {
            let mut containers = block.containers.clone();
            if containers.len() <= level {
                return false;
            }
            if let Container::Item { marker, .. } = &mut containers[level] {
                match (list, &mut *marker) {
                    (Some(list), marker) => *marker = list,
                    (None, Marker::Number { value, .. }) if index == 0 && starts => *value = 1,
                    _ => {}
                }
            }
            containers.insert(level, parent.clone());
            block.set_containers(containers);
        }
        self.swap_joined(items.start..end, nested);
        self.renumber_from(items.start, level + 1);
        self.renumber(items.start - 1..end);
        true
    }

    /// Makes items siblings of the one they are in.
    fn outdent(&mut self, items: Range<usize>, level: usize) -> bool {
        let blocks = &self.document.blocks;
        let Some(parent) = level.checked_sub(1) else {
            return false;
        };
        if !matches!(
            blocks[items.start].containers[parent],
            Container::Item { .. }
        ) {
            return false;
        }
        let end = self.item_end(items.end - 1, level);
        let next = self.next_item(items.start, parent);
        let mut lifted = blocks[items.start..end].to_vec();
        for block in &mut lifted {
            let mut containers = block.containers.clone();
            if containers.len() <= level {
                return false;
            }
            containers.remove(parent);
            let item = &mut containers[parent];
            if let (
                Container::Item {
                    marker, checked, ..
                },
                Container::Item {
                    marker: next_marker,
                    checked: next_checked,
                    ..
                },
            ) = (&mut *item, &next)
            {
                *marker = *next_marker;
                *checked = checked.or(*next_checked);
            }
            block.set_containers(containers);
        }
        self.swap_joined(items.start..end, lifted);
        self.renumber(items.start..end);
        true
    }

    fn set_blocks(&mut self, kind: BlockKind) {
        let selected = self.selected();
        let is_text = |block: &Block| block.text().is_some();
        let affected = self.document.blocks[selected.clone()]
            .iter()
            .filter(|block| is_text(block) || matches!(block.content, Content::Code { .. }));
        let is_all =
            affected.clone().count() > 0 && affected.clone().all(|block| kind.is_on(block));
        match kind {
            BlockKind::Code if is_all => self.code_to_paragraphs(selected),
            BlockKind::Code => self.paragraphs_to_code(selected),
            BlockKind::Quote => self.quote(selected, is_all),
            BlockKind::Paragraph => {
                self.unlist(selected.clone());
                self.set_contents(&selected, None);
                self.code_to_paragraphs(selected);
            }
            BlockKind::Heading(level) => {
                self.unlist(selected.clone());
                self.set_contents(&selected, (!is_all).then_some(level));
            }
            BlockKind::Bullets | BlockKind::Numbers | BlockKind::Checklist if is_all => {
                self.unlist(selected);
            }
            BlockKind::Bullets | BlockKind::Numbers | BlockKind::Checklist => {
                self.set_contents(&selected, None);
                self.list(selected, kind);
            }
        }
    }

    /// Makes headings of a level, or paragraphs, out of the selected texts.
    fn set_contents(&mut self, selected: &Range<usize>, level: Option<u8>) {
        for index in selected.clone() {
            let changes = match self.document.blocks[index].content {
                Content::Paragraph(_) => level.is_some(),
                Content::Heading { level: was, .. } => level != Some(was),
                _ => false,
            };
            if changes {
                self.change(index, |block| {
                    let Some(text) = block.text_mut() else {
                        return;
                    };
                    let mut text = std::mem::take(text);
                    block.set_content(match level {
                        Some(level) => {
                            text.join_lines();
                            Content::Heading { level, text }
                        }
                        None => Content::Paragraph(text),
                    });
                });
            }
        }
    }

    /// Takes the selected items out of their lists.
    fn unlist(&mut self, selected: Range<usize>) {
        for index in selected {
            let containers = &self.document.blocks[index].containers;
            let is_item = matches!(containers.last(), Some(Container::Item { first: true, .. }));
            if is_item {
                self.lift(index, containers.len() - 1);
            }
        }
    }

    fn list(&mut self, selected: Range<usize>, kind: BlockKind) {
        for index in selected.clone() {
            let block = &self.document.blocks[index];
            if block.text().is_none() {
                continue;
            }
            let mut containers = block.containers.clone();
            let is_item = matches!(containers.last(), Some(Container::Item { first: true, .. }));
            let level = containers.len() - usize::from(is_item);
            let was = is_item.then(|| containers.remove(level));
            // Joins the list before it, if that is of this kind.
            let before = self.marker_before(index, level);
            let marker = match (kind, before) {
                (BlockKind::Numbers, Some(Marker::Number { value, delimiter })) => Marker::Number {
                    value: value.saturating_add(1),
                    delimiter,
                },
                (BlockKind::Numbers, _) => Marker::Number {
                    value: 1,
                    delimiter: '.',
                },
                (_, Some(Marker::Bullet(bullet))) => Marker::Bullet(bullet),
                _ => match was.as_ref().and_then(item_marker) {
                    Some(Marker::Bullet(bullet)) => Marker::Bullet(bullet),
                    _ => Marker::Bullet('-'),
                },
            };
            let checked = match was {
                Some(Container::Item { checked, .. }) => checked,
                _ => None,
            };
            containers.push(Container::Item {
                marker,
                checked: (kind == BlockKind::Checklist).then_some(checked.unwrap_or_default()),
                first: true,
            });
            let end = if is_item {
                self.item_end(index, level)
            } else {
                index + 1
            };
            let mut blocks = self.document.blocks[index..end].to_vec();
            for block in &mut blocks[1..] {
                // What else is in the item stays in it.
                let mut inside = block.containers.clone();
                inside[level].clone_from(&containers[level]);
                inside[level].set_first(false);
                block.set_containers(inside);
            }
            if blocks[0].containers != containers {
                blocks[0].set_containers(containers);
                self.swap_joined(index..end, blocks);
            }
        }
        self.renumber(selected);
    }

    fn marker_before(&self, index: usize, level: usize) -> Option<Marker> {
        let before = &self.document.blocks[index.checked_sub(1)?];
        before.containers.get(level).and_then(item_marker)
    }

    /// Makes an item of a block, in the list before it if there is one.
    pub(super) fn begin_item(&mut self, index: usize, marker: Marker, checked: Option<bool>) {
        let level = self.document.blocks[index].containers.len();
        let marker = match (marker, self.marker_before(index, level)) {
            (Marker::Bullet(_), Some(Marker::Bullet(bullet))) => Marker::Bullet(bullet),
            (Marker::Number { .. }, Some(Marker::Number { value, delimiter })) => Marker::Number {
                value: value.saturating_add(1),
                delimiter,
            },
            _ => marker,
        };
        let item = Container::Item {
            marker,
            checked,
            first: true,
        };
        self.wrap(index, item);
        self.renumber(index..index + 1);
    }

    /// Gives the item that a block begins a box.
    pub(super) fn add_box(&mut self, index: usize, value: bool) {
        let mut block = self.document.blocks[index].clone();
        let mut containers = block.containers.clone();
        if let Some(item) = containers.last_mut() {
            set_box(item, Some(value));
        }
        block.set_containers(containers);
        self.swap_joined(index..index + 1, vec![block]);
    }

    pub(super) fn wrap(&mut self, index: usize, container: Container) {
        let mut block = self.document.blocks[index].clone();
        let mut containers = block.containers.clone();
        if containers.len() < MAX_DEPTH {
            containers.push(container);
            block.set_containers(containers);
            self.swap_joined(index..index + 1, vec![block]);
        }
    }

    fn quote(&mut self, selected: Range<usize>, is_quoted: bool) {
        // Lists are quoted as a whole.
        let outer = |containers: &[Container]| {
            let is_item = |container: &Container| matches!(container, Container::Item { .. });
            containers
                .iter()
                .position(is_item)
                .unwrap_or(containers.len())
        };
        let level_at = |index: usize| outer(&self.document.blocks[index].containers);
        let mut start = selected.start;
        let mut end = selected.end;
        if level_at(start) < self.document.blocks[start].containers.len() {
            start = self.item_start(start, level_at(start));
        }
        let last = level_at(end - 1);
        if last < self.document.blocks[end - 1].containers.len() {
            end = self.item_end(end - 1, last);
        }
        let level = (start..end).map(level_at).min().unwrap_or_default();
        let blocks = self.document.blocks[start..end]
            .iter()
            .enumerate()
            .map(|(index, block)| {
                let mut block = block.clone();
                let mut containers = block.containers.clone();
                if is_quoted {
                    let quote =
                        |container: &Container| matches!(container, Container::Quote { .. });
                    if let Some(level) = containers.iter().rposition(quote) {
                        containers.remove(level);
                    }
                } else if containers.len() < MAX_DEPTH {
                    containers.insert(level, Container::Quote { first: index == 0 });
                }
                block.set_containers(containers);
                block
            })
            .collect();
        self.swap_joined(start..end, blocks);
        self.renumber(start..end);
    }

    fn paragraphs_to_code(&mut self, selected: Range<usize>) {
        let blocks = &self.document.blocks;
        let is_text = |index: &usize| blocks[*index].text().is_some();
        let Some(start) = selected.clone().find(is_text) else {
            return;
        };
        let end = (start..selected.end)
            .take_while(is_text)
            .last()
            .map_or(start + 1, |last| last + 1);
        let mut code = String::new();
        let mut selection = self.selection;
        for block in &blocks[start..end] {
            let Some(text) = block.text() else {
                continue;
            };
            if block.id != blocks[start].id {
                code.push('\n');
            }
            for at in [&mut selection.anchor, &mut selection.head] {
                if at.block == block.id {
                    let mut before = text.clone();
                    before.split_off(at.offset);
                    before.write_out(|atom| Some(source_of(atom)));
                    at.offset = code.len() + before.text.len();
                    at.block = blocks[start].id;
                }
            }
            let mut text = text.clone();
            text.write_out(|atom| Some(source_of(atom)));
            code.push_str(&text.text);
        }
        let mut block = blocks[start].clone();
        block.set_content(Content::Code {
            language: String::new(),
            info: String::new(),
            code,
        });
        self.swap_joined(start..end, vec![block]);
        self.selection = Selection {
            anchor: self.nearest(selection.anchor),
            head: self.nearest(selection.head),
        };
        self.renumber(start..start + 1);
    }

    fn code_to_paragraphs(&mut self, selected: Range<usize>) {
        for index in selected.rev() {
            let block = self.document.blocks[index].clone();
            let Content::Code { code, .. } = &block.content else {
                continue;
            };
            let mut paragraphs = Vec::new();
            let mut selection = self.selection;
            let mut at = 0;
            for part in code.split("\n\n") {
                let text = Content::Paragraph(Text::plain(part));
                let mut containers = block.containers.clone();
                let paragraph = if paragraphs.is_empty() {
                    let mut paragraph = block.clone();
                    paragraph.set_content(text);
                    paragraph
                } else {
                    containers
                        .iter_mut()
                        .for_each(|container| container.set_first(false));
                    self.document.new_block(containers, text)
                };
                for (end, was) in [
                    (&mut selection.anchor, self.selection.anchor),
                    (&mut selection.head, self.selection.head),
                ] {
                    if was.block == block.id && was.offset >= at {
                        end.block = paragraph.id;
                        end.offset = (was.offset - at).min(part.len());
                    }
                }
                at += part.len() + 2;
                paragraphs.push(paragraph);
            }
            self.swap_joined(index..index + 1, paragraphs);
            self.selection = selection;
        }
    }

    /// The block that begins the item that `index` is in.
    fn item_start(&self, index: usize, level: usize) -> usize {
        let blocks = &self.document.blocks;
        (0..=index)
            .rev()
            .find(|index| blocks[*index].containers[level].is_first())
            .unwrap_or_default()
    }

    /// Past the last block in the item that `index` is in.
    fn item_end(&self, index: usize, level: usize) -> usize {
        let blocks = &self.document.blocks;
        let mut item = blocks[index].containers[..=level].to_vec();
        item.iter_mut()
            .for_each(|container| container.set_first(false));
        let later = blocks[index + 1..].iter();
        index + 1 + later.take_while(|block| is_in(block, &item)).count()
    }

    /// The first blocks of the items in the same list, and where it ends.
    pub(super) fn list_items(&self, index: usize, level: usize) -> (Vec<usize>, usize) {
        let blocks = &self.document.blocks;
        let follows = |index: usize| {
            let (Some(this), Some(before)) = (
                blocks.get(index),
                index.checked_sub(1).and_then(|index| blocks.get(index)),
            ) else {
                return false;
            };
            this.containers.len() > level
                && before.containers.len() > level
                && this.containers[..level].iter().all(|it| !it.is_first())
                && this.containers[level].is_first()
                && this.containers[level].continues_list(&before.containers[level])
        };
        let mut start = self.item_start(index, level);
        while follows(start) {
            start = self.item_start(start - 1, level);
        }
        let mut items = vec![start];
        let mut end = self.item_end(start, level);
        while follows(end) {
            items.push(end);
            end = self.item_end(end, level);
        }
        (items, end)
    }

    fn number(&self, index: usize, level: usize) -> Option<u64> {
        match self.document.blocks[index].containers[level] {
            Container::Item {
                marker: Marker::Number { value, .. },
                ..
            } => Some(value),
            _ => None,
        }
    }

    /// Whether every item of the list has the same number.
    fn repeats(&self, index: usize, level: usize) -> bool {
        let Some(value) = self.number(index, level) else {
            return true;
        };
        let (items, _) = self.list_items(index, level);
        items.len() > 1
            && items
                .iter()
                .all(|item| self.number(*item, level) == Some(value))
    }

    /// Lets the numbered lists around these blocks count up again.
    pub(super) fn renumber(&mut self, around: Range<usize>) {
        let count = self.document.blocks.len();
        // Where the last list of each level ends.
        let mut done: HashMap<usize, usize> = HashMap::new();
        for index in around.start.saturating_sub(1)..(around.end + 1).min(count) {
            for level in 0..self.document.blocks[index].containers.len() {
                if index < done.get(&level).copied().unwrap_or_default()
                    || self.number(index, level).is_none()
                {
                    continue;
                }
                let (_, end) = self.list_items(index, level);
                done.insert(level, end);
                if !self.repeats(index, level) {
                    self.renumber_from(index, level);
                }
            }
        }
    }

    fn renumber_from(&mut self, index: usize, level: usize) {
        if self.number(index, level).is_none() {
            return;
        }
        let (items, _) = self.list_items(index, level);
        let Some(first) = self.number(items[0], level) else {
            return;
        };
        for (value, item) in (first..).zip(items) {
            if self.number(item, level) != Some(value) {
                self.change(item, |block| block.set_number(level, value));
            }
        }
    }
}

impl BlockKind {
    fn is_on(self, block: &Block) -> bool {
        let item = match block.containers.last() {
            Some(Container::Item {
                marker,
                checked,
                first: true,
            }) => Some((*marker, checked.is_some())),
            _ => None,
        };
        match self {
            Self::Paragraph => false,
            Self::Heading(level) => {
                matches!(block.content, Content::Heading { level: is, .. } if is == level)
            }
            Self::Bullets => matches!(item, Some((Marker::Bullet(_), false))),
            Self::Numbers => matches!(item, Some((Marker::Number { .. }, _))),
            Self::Checklist => matches!(item, Some((_, true))),
            Self::Quote => {
                let is_quote = |container: &Container| matches!(container, Container::Quote { .. });
                block.containers.iter().any(is_quote)
            }
            Self::Code => matches!(block.content, Content::Code { .. }),
        }
    }
}

/// The innermost item.
fn item_level(containers: &[Container]) -> Option<usize> {
    let is_item = |container: &Container| matches!(container, Container::Item { .. });
    containers.iter().rposition(is_item)
}

fn item_marker(container: &Container) -> Option<Marker> {
    match container {
        Container::Item { marker, .. } => Some(*marker),
        _ => None,
    }
}

fn set_box(container: &mut Container, value: Option<bool>) {
    if let Container::Item { checked, .. } = container {
        *checked = value;
    }
}
