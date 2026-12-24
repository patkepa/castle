//! Undo steps.

use std::time::{Duration, Instant};

use super::{EditorState, Position, Selection};
use crate::note_document::{Block, Frame};

/// Typing or deleting in one place is one step until it stops this long.
const PAUSE: Duration = Duration::from_secs(1);

#[derive(Clone, Default)]
pub(super) struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Changes go into the last undo step.
    is_open: bool,
    run: Option<Run>,
}

/// Everything that is undone together.
#[derive(Clone)]
struct Step {
    changes: Vec<Change>,
    before: Selection,
    after: Selection,
    /// Undoing it leaves symbols that stay as they were typed.
    is_conversion: bool,
    /// What stood around the blocks, if that changed too.
    frame: Option<Frame>,
}

/// Puts `blocks` in place of the `count` blocks from `index` on.
#[derive(Clone)]
struct Change {
    index: usize,
    count: usize,
    blocks: Vec<Block>,
}

/// An edit that the next one can be part of.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Run {
    kind: RunKind,
    at: Position,
    last: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RunKind {
    Typing,
    Deleting,
    Title,
}

impl History {
    /// The next edit joins this step, however long ago that was.
    pub(super) fn extend_run(&mut self, now: Instant) {
        if let Some(run) = &mut self.run {
            run.last = now;
        }
    }

    /// The next edit starts a step of its own.
    pub(super) fn end_run(&mut self) {
        self.run = None;
    }
}

impl EditorState {
    /// A containing document can mirror the editor's undo steps. One key can
    /// both complete a typing run and convert it into formatting. In that case
    /// the intermediate text was never drawn, but Undo should still reach it.
    pub fn field_history(&self) -> (usize, Option<String>) {
        let depth = self.history.undo.len();
        let Some(step) = self.history.undo.last().filter(|step| step.is_conversion) else {
            return (depth, None);
        };
        let mut before = Self::new(self.document.clone());
        before.history.undo.push(step.clone());
        before.undo();
        (depth, Some(before.document.write()))
    }

    /// Makes one undo step of everything `edit` changes. An edit inside
    /// another one is part of it.
    pub(super) fn step<R>(&mut self, edit: impl FnOnce(&mut Self) -> R) -> R {
        self.step_of(None, edit)
    }

    /// Like `step`, for what replaces typed symbols.
    pub(super) fn convert(&mut self, edit: impl FnOnce(&mut Self)) {
        self.step(edit);
        if let Some(step) = self.history.undo.last_mut() {
            step.is_conversion = true;
        }
    }

    /// Like `step`, but joins the step before if that did the same thing here
    /// a moment ago.
    pub(super) fn run<R>(
        &mut self,
        kind: RunKind,
        now: Instant,
        edit: impl FnOnce(&mut Self) -> R,
    ) -> R {
        self.step_of(Some((kind, now)), edit)
    }

    fn step_of<R>(
        &mut self,
        kind: Option<(RunKind, Instant)>,
        edit: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if self.history.is_open {
            return edit(self);
        }
        self.just_typed_divider = false;
        let caret = self.selection.head;
        let goes_on = (self.selection.is_caret() || matches!(kind, Some((RunKind::Title, _))))
            && self.history.run.is_some_and(|run| {
                kind.is_some_and(|(kind, now)| {
                    run.kind == kind
                        && run.at == caret
                        && now.saturating_duration_since(run.last) < PAUSE
                })
            });
        if !goes_on {
            self.history.undo.push(Step {
                changes: Vec::new(),
                before: self.selection,
                after: self.selection,
                is_conversion: false,
                frame: None,
            });
        }
        self.history.is_open = true;
        let result = edit(self);
        self.history.is_open = false;
        self.history.run = kind.map(|(kind, last)| Run {
            kind,
            at: self.selection.head,
            last,
        });
        if let Some(step) = self.history.undo.last_mut() {
            step.after = self.selection;
            if step.changes.is_empty() && step.frame.is_none() {
                self.history.undo.pop();
                self.history.end_run();
            }
        }
        result
    }

    /// Swaps the blocks in `range` for `blocks`. Every edit goes through here.
    pub(super) fn swap(&mut self, range: std::ops::Range<usize>, blocks: Vec<Block>) {
        debug_assert!(self.history.is_open);
        let (index, count) = (range.start, blocks.len());
        self.changes.push((range.clone(), count));
        let blocks = self.document.splice(range, blocks);
        self.history.redo.clear();
        let Some(step) = self.history.undo.last_mut() else {
            return;
        };
        // More typing in the same blocks is undone by what is already kept.
        let is_known = step.changes.last().is_some_and(|last| {
            last.index == index && last.count == count && blocks.len() == count
        });
        if !is_known {
            step.changes.push(Change {
                index,
                count,
                blocks,
            });
        }
    }

    /// Takes over what surrounds the blocks of another version.
    pub(super) fn swap_frame(&mut self, mut frame: Frame) {
        debug_assert!(self.history.is_open);
        if frame == self.document.frame {
            return;
        }
        std::mem::swap(&mut frame, &mut self.document.frame);
        self.history.redo.clear();
        if let Some(step) = self.history.undo.last_mut() {
            step.frame.get_or_insert(frame);
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(mut step) = self.history.undo.pop() else {
            return false;
        };
        for change in step.changes.iter_mut().rev() {
            self.swap_back(change);
        }
        if let Some(frame) = &mut step.frame {
            std::mem::swap(frame, &mut self.document.frame);
        }
        self.restore(step.before);
        self.declined = step.is_conversion.then_some(step.before.head.block);
        self.history.redo.push(step);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(mut step) = self.history.redo.pop() else {
            return false;
        };
        for change in &mut step.changes {
            self.swap_back(change);
        }
        if let Some(frame) = &mut step.frame {
            std::mem::swap(frame, &mut self.document.frame);
        }
        self.restore(step.after);
        self.history.undo.push(step);
        true
    }

    fn swap_back(&mut self, change: &mut Change) {
        let range = change.index..change.index + change.count;
        let count = change.blocks.len();
        self.changes.push((range.clone(), count));
        let blocks = std::mem::take(&mut change.blocks);
        change.blocks = self.document.splice(range, blocks);
        change.count = count;
    }

    fn restore(&mut self, selection: Selection) {
        self.just_typed_divider = false;
        self.selection = selection;
        self.pending = None;
        self.history.end_run();
    }
}
