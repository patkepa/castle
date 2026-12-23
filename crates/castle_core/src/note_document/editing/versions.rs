//! Another version of the same note.

use std::collections::HashMap;

use super::{EditorState, Position, Selection, empty, leaf_text, leaves, start_of};
use crate::note_document::{Block, BlockId, NoteDocument};

/// Which of our blocks each of theirs is, as far as that is certain: both
/// notes have it once.
fn moved(ours: &[Block], theirs: &[Block]) -> HashMap<BlockId, BlockId> {
    fn once(blocks: &[Block]) -> HashMap<String, Option<&Block>> {
        let mut found = HashMap::new();
        for block in blocks {
            let texts = leaves(block)
                .into_iter()
                .map(|cell| leaf_text(block, cell))
                .collect::<Vec<_>>();
            let texts = texts.join("\0");
            if !texts.is_empty() {
                found
                    .entry(texts)
                    .and_modify(|block| *block = None)
                    .or_insert(Some(block));
            }
        }
        found
    }
    let ours = once(ours);
    once(theirs)
        .into_iter()
        .filter_map(|(texts, theirs)| {
            let (ours, theirs) = ((*ours.get(&texts)?)?, theirs?);
            let is_same = ours.content == theirs.content && ours.containers == theirs.containers;
            is_same.then_some((theirs.id, ours.id))
        })
        .collect()
}

impl EditorState {
    /// Shows another version of the note. Undo brings back what was there.
    pub fn take_in(&mut self, mut other: NoteDocument) {
        if let Some(title) = &self.document.frame.title {
            other.lift_title(&title.file);
        }
        if other.blocks.iter().all(|block| leaves(block).is_empty()) {
            other.insert(other.blocks.len(), Vec::new(), empty());
        }
        let ours = &self.document.blocks;
        let theirs = &other.blocks;
        let shortest = ours.len().min(theirs.len());
        let is_same = |(ours, theirs): &(&Block, &Block)| {
            ours.content == theirs.content && ours.containers == theirs.containers
        };
        let before = ours.iter().zip(theirs).take_while(is_same).count();
        let after = ours.iter().rev().zip(theirs.iter().rev());
        let after = after.take(shortest - before).take_while(is_same).count();

        // Blocks that say the same stay the same blocks, also elsewhere.
        let moved = moved(
            &ours[before..ours.len() - after],
            &theirs[before..theirs.len() - after],
        );
        let mut ids = HashMap::new();
        let mut next = self.document.next_id;
        for (index, block) in theirs.iter().enumerate() {
            let from_end = theirs.len() - index;
            let id = if index < before {
                ours[index].id
            } else if from_end <= after {
                ours[ours.len() - from_end].id
            } else if let Some(id) = moved.get(&block.id) {
                *id
            } else {
                next += 1;
                BlockId(next - 1)
            };
            ids.insert(block.id, id);
        }
        let mut blocks = std::mem::take(&mut other.blocks);
        for block in &mut blocks {
            block.id = ids[&block.id];
            if let Some(origin) = &mut block.origin {
                origin.after = origin.after.and_then(|id| ids.get(&id).copied());
            }
        }

        // Those that were read from the same lines need no change at all.
        let is_kept = |(ours, theirs): &(&Block, &Block)| ours.is_as_read(theirs);
        let start = ours.iter().zip(&blocks).take_while(is_kept).count();
        let kept = ours.iter().rev().zip(blocks.iter().rev());
        let kept = kept.take(shortest - start).take_while(is_kept).count();
        let changed = start..ours.len() - kept;
        blocks.truncate(blocks.len() - kept);
        blocks.drain(..start);

        self.document.next_id = next;
        self.step(|state| {
            if !changed.is_empty() || !blocks.is_empty() {
                state.swap(changed, blocks);
            }
            state.swap_frame(other.frame);
            let place = |at: Position| match state.document.index_of(at.block) {
                Some(_) => at,
                None => state.place_near(before),
            };
            let Selection { anchor, head } = state.selection;
            state.selection = Selection {
                anchor: place(anchor),
                head: place(head),
            };
        });
        self.pending = None;
        self.history.end_run();
    }

    /// The first place for the caret from a block on, or else before it.
    fn place_near(&self, index: usize) -> Position {
        let blocks = &self.document.blocks;
        let index = index.min(blocks.len());
        let has_text = |block: &&Block| !leaves(block).is_empty();
        let mut following = blocks[index..].iter();
        let found = following
            .find(has_text)
            .or_else(|| blocks[..index].iter().rfind(has_text));
        found.map_or(self.selection.head, start_of)
    }
}
