//! One variable-height list item per turn. Only turns in or near the viewport
//! build Markdown, controls and diff summaries.
use std::{
    cell::{OnceCell, RefCell},
    collections::{HashMap, HashSet},
};

use gpui::{
    Context, Div, FollowMode, ListAlignment, ListOffset, ListState, Pixels, Stateful, div, list,
    prelude::*, px,
};

use super::{Activity, CastleApp, TEXT_END, Thread, patch, progress, toolbar_button};
use crate::ui::coding::Action;

struct StepStats {
    patch_len: usize,
    counts: (usize, usize),
}

pub(in crate::ui) struct Transcript {
    pub(in crate::ui::coding) folds: HashSet<(usize, super::Fold)>,
    pub list: ListState,
    /// The optional "Load earlier messages" row precedes turn zero.
    older: bool,
    summaries: Vec<OnceCell<patch::Stats>>,
    /// How much a step added and removed, for as long as its patch is.
    steps: RefCell<HashMap<(usize, usize), StepStats>>,
}

impl Default for Transcript {
    fn default() -> Self {
        Self {
            // A short conversation is next to the message box.
            list: ListState::new(0, ListAlignment::Bottom, px(200.)),
            older: false,
            folds: HashSet::new(),
            summaries: Vec::new(),
            steps: RefCell::default(),
        }
    }
}

impl Transcript {
    pub fn replace(&mut self, count: usize) {
        self.folds.clear();
        self.summaries.clear();
        self.steps.take();
        self.summaries.resize_with(count, OnceCell::new);
        self.list.reset(count + usize::from(self.older));
        self.follow();
    }

    /// Keeps everything in view where it is while something there opens. At
    /// its end, the list would show the end of what opened instead.
    pub fn hold(&self) {
        let list = &self.list;
        if list.logical_scroll_top().item_ix >= list.item_count() {
            list.scroll_by(-list.viewport_bounds().size.height);
        }
        list.pause_following_tail();
    }

    /// Splicing above the viewport keeps the same turn and pixel offset
    /// anchored, even when none of the incoming turns have been measured.
    pub fn prepend(&mut self, count: usize) {
        self.list.pause_following_tail();
        self.steps.take();
        self.folds = self.folds.drain().map(|(i, f)| (i + count, f)).collect();
        let start = usize::from(self.older);
        self.list.splice(start..start, count);
        self.summaries
            .splice(0..0, (0..count).map(|_| OnceCell::new()));
    }

    pub fn sync(&mut self, count: usize, older: bool) {
        if self.older != older {
            self.list
                .splice(0..usize::from(self.older), usize::from(older));
            self.older = older;
        }
        let previous = self.summaries.len();
        if count < previous {
            self.replace(count);
        } else if count > previous {
            let end = self.list.item_count();
            self.list.splice(end..end, count - previous);
            self.summaries.resize_with(count, OnceCell::new);
        }
    }

    pub fn diff_changed(&mut self) {
        if let Some(summary) = self.summaries.last_mut() {
            summary.take();
        }
    }

    pub(super) fn stats(&self, index: usize, diff: &str) -> &patch::Stats {
        self.summaries[index].get_or_init(|| patch::stats(diff))
    }

    pub(super) fn step_stats(&self, at: (usize, usize), patch: &str) -> (usize, usize) {
        let mut steps = self.steps.borrow_mut();
        if let Some(known) = steps.get(&at).filter(|step| step.patch_len == patch.len()) {
            return known.counts;
        }
        let stats = patch::stats(patch);
        let counts = (stats.added, stats.removed);
        steps.insert(
            at,
            StepStats {
                patch_len: patch.len(),
                counts,
            },
        );
        counts
    }

    pub fn reveal_turn(&self, index: usize) {
        self.list.scroll_to(ListOffset {
            item_ix: index + usize::from(self.older),
            offset_in_item: px(0.),
        });
    }

    pub fn distance_to_end(&self) -> Pixels {
        if self.list.is_following_tail() {
            return px(0.);
        }
        self.list.max_offset_for_scrollbar().y + self.list.scroll_px_offset_for_scrollbar().y
    }

    /// Markdown can finish reflowing after the frame that received a delta.
    pub fn follow(&self) {
        self.list.set_follow_mode(FollowMode::Tail);
    }
}

impl CastleApp {
    pub(in crate::ui::coding) fn code_transcript(
        &self,
        thread: &Thread,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let key = thread.key();
        let render = cx.processor(move |app, row: usize, _, cx| {
            let thread = app.coding.current();
            if row == 0
                && let Some(cursor) = thread.older.clone()
            {
                return div()
                    .w_full()
                    .child(
                        toolbar_button("code-older")
                            .label("Load earlier messages")
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.coding.current_mut().older = None;
                                app.coding.send(Action::Older {
                                    key,
                                    before: cursor.clone(),
                                });
                                cx.notify();
                            })),
                    )
                    .into_any_element();
            }
            let index = row - usize::from(thread.older.is_some());
            let turn = app.code_turn(&super::Chat::local(thread), index, &thread.turns[index], cx);
            let mut view = div().w_full().child(turn);
            if index + 1 == thread.turns.len() {
                if let Some(message) = &thread.recovered {
                    let coming = app.pending(thread, &message.prompt, cx);
                    view = view.child(coming.pt(px(12.)).pb(px(TEXT_END)));
                } else {
                    view = match thread.activity {
                        Activity::Compacting => {
                            view.child(progress("Compacting…").pb(px(TEXT_END)))
                        }
                        Activity::Stopping if thread.started.is_none() => {
                            view.child(progress("Stopping…").pb(px(TEXT_END)))
                        }
                        _ => view,
                    };
                }
            }
            view.into_any_element()
        });
        div()
            .id(("code-transcript", thread.draft.entity_id()))
            .debug_selector(|| "code-transcript".into())
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(list(thread.transcript.list.clone(), render).size_full())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_follow_turns_and_expire_on_new_diffs_and_replaced_history() {
        let mut transcript = Transcript::default();
        transcript.replace(2);
        assert_eq!(transcript.stats(1, "+one").added, 1);
        assert!(transcript.summaries[0].get().is_none());
        transcript.prepend(3);
        transcript.sync(5, true);
        assert_eq!(transcript.summaries[4].get().unwrap().added, 1);
        assert!(transcript.summaries[1].get().is_none());
        transcript.diff_changed();
        assert_eq!(transcript.stats(4, "-one").removed, 1);
        transcript.replace(5);
        assert!(transcript.summaries.iter().all(|slot| slot.get().is_none()));
    }
}
