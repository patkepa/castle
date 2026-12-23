use std::{collections::VecDeque, sync::Arc};

const MAX_UNDO: usize = 49;

pub(super) struct SheetHistory<T> {
    baseline: Option<Arc<T>>,
    past: VecDeque<Arc<T>>,
    future: Vec<Arc<T>>,
}

impl<T> Default for SheetHistory<T> {
    fn default() -> Self {
        Self {
            baseline: None,
            past: VecDeque::new(),
            future: Vec::new(),
        }
    }
}

impl<T> SheetHistory<T> {
    pub(super) fn reset(&mut self, document: Arc<T>) {
        self.baseline = Some(document);
        self.past.clear();
        self.future.clear();
    }

    pub(super) fn remember(&mut self, previous: Arc<T>) {
        self.push_past(previous);
        self.future.clear();
    }

    pub(super) fn dirty(&self, document: &Arc<T>) -> bool {
        self.baseline
            .as_ref()
            .is_some_and(|baseline| !Arc::ptr_eq(baseline, document))
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub(super) fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub(super) fn step(&mut self, current: Arc<T>, forward: bool) -> Option<Arc<T>> {
        if forward {
            let next = self.future.pop()?;
            self.push_past(current);
            Some(next)
        } else {
            let previous = self.past.pop_back()?;
            self.future.push(current);
            Some(previous)
        }
    }

    fn push_past(&mut self, previous: Arc<T>) {
        if self.past.len() == MAX_UNDO {
            self.past.pop_front();
        }
        self.past.push_back(previous);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_clean_baseline_and_drops_redo_when_branching() {
        let mut history = SheetHistory::default();
        let initial = Arc::new("original");
        let edited = Arc::new("changed");
        history.reset(initial.clone());
        history.remember(initial.clone());
        let reverted = history.step(edited.clone(), false).unwrap();
        assert!(!history.dirty(&reverted));
        let resumed = history.step(reverted, true).unwrap();
        assert!(Arc::ptr_eq(&resumed, &edited));
        let reverted = history.step(resumed, false).unwrap();
        history.remember(reverted);
        assert!(history.can_undo());
        assert!(!history.can_redo());
    }

    #[test]
    fn retains_the_latest_fifty_states() {
        let mut history = SheetHistory::default();
        let mut current = Arc::new(0);
        history.reset(current.clone());
        for index in 1..=100 {
            history.remember(current);
            current = Arc::new(index);
        }
        for index in (51..100).rev() {
            current = history.step(current, false).unwrap();
            assert_eq!(*current, index);
        }
        assert!(!history.can_undo());
        assert!(history.dirty(&current));
    }
}
