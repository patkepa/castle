use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Result, anyhow, ensure};
use castle_core::{build_index_projection, locale_compare, normalize_search_text};
use castle_index::{
    IndexPublisher, IndexPublisherOptions, KnowledgeIndex, KnowledgeOverview, SearchRequest,
    SearchResponse, TursoKnowledgeIndex, create_library_key,
};

use crate::{AppSnapshot, CatalogNote, SessionEpoch};

pub(super) struct LibrarySearch {
    epoch: SessionEpoch,
    indexes_root: PathBuf,
    retired: AtomicBool,
    generation: Mutex<Option<PublishedIndex>>,
}

#[derive(Debug)]
pub struct KnowledgeInsights {
    pub overview: KnowledgeOverview,
    pub semantic_available: bool,
}

impl AppSnapshot {
    pub fn fallback_search(&self, query: &str, limit: usize) -> Vec<&CatalogNote> {
        let query = normalize_search_text(query);
        let tokens = query.split_whitespace().collect::<Vec<_>>();
        if tokens.is_empty() || limit == 0 {
            return Vec::new();
        }
        let matches = |text: &str| tokens.iter().all(|token| text.contains(token));
        let mut results = self
            .compilation
            .search_index
            .entries
            .iter()
            .filter_map(|entry| {
                let text = normalize_search_text(&entry.text);
                if !matches(&text) {
                    return None;
                }
                let note = self.note_by_id(&entry.id)?;
                let title = normalize_search_text(&note.title);
                let score = if title == query {
                    1000
                } else if title.starts_with(&query) {
                    750
                } else if matches(&title) {
                    600
                } else if matches(&normalize_search_text(&note.aliases.join(" "))) {
                    520
                } else if matches(&normalize_search_text(&note.tags.join(" "))) {
                    420
                } else if matches(&normalize_search_text(&note.relative_path)) {
                    320
                } else {
                    let occurrences = tokens
                        .iter()
                        .map(|token| text.matches(token).count())
                        .sum::<usize>();
                    let first = tokens
                        .iter()
                        .filter_map(|token| text.find(token))
                        .min()
                        .unwrap_or(0);
                    occurrences.min(25) * 6 + 60_usize.saturating_sub(first / 100)
                };
                Some((note, score))
            })
            .collect::<Vec<_>>();
        results.sort_by(|(left, left_score), (right, right_score)| {
            right_score
                .cmp(left_score)
                .then_with(|| right.modified_at.cmp(&left.modified_at))
                .then_with(|| locale_compare(&left.title, &right.title))
        });
        results
            .into_iter()
            .take(limit)
            .map(|(note, _)| note)
            .collect()
    }
}

struct PublishedIndex {
    sequence: u64,
    publisher: IndexPublisher,
    index: TursoKnowledgeIndex,
}

impl LibrarySearch {
    pub(super) fn new(epoch: SessionEpoch, indexes_root: PathBuf) -> Self {
        Self {
            epoch,
            indexes_root,
            retired: AtomicBool::new(false),
            generation: Mutex::new(None),
        }
    }

    pub(super) fn retire(&self) {
        self.retired.store(true, Ordering::Release);
    }

    pub(super) fn finish_pending(&self) {
        drop(self.generation.lock());
    }

    pub(super) fn search(
        &self,
        snapshot: &AppSnapshot,
        request: SearchRequest,
    ) -> Result<SearchResponse> {
        self.with_index(snapshot, |index| index.search(request))
    }

    pub(super) fn knowledge_insights(&self, snapshot: &AppSnapshot) -> Result<KnowledgeInsights> {
        self.with_index(snapshot, |index| {
            Ok(KnowledgeInsights {
                overview: index.knowledge_overview()?,
                semantic_available: index.metadata().semantic_available,
            })
        })
    }

    pub(super) fn with_index<T>(
        &self,
        snapshot: &AppSnapshot,
        operation: impl FnOnce(&TursoKnowledgeIndex) -> Result<T>,
    ) -> Result<T> {
        ensure!(
            snapshot.epoch() == self.epoch,
            "The library changed before search could start."
        );
        let mut current = self
            .generation
            .lock()
            .map_err(|_| anyhow!("The search index is unavailable."))?;
        ensure!(
            !self.retired.load(Ordering::Acquire),
            "The library search session has closed."
        );
        if let Some(published) = current.as_ref() {
            ensure!(
                snapshot.sequence >= published.sequence,
                "A newer library snapshot is indexed."
            );
            if snapshot.sequence == published.sequence {
                return operation(&published.index);
            }
        }

        let publisher = match current.as_ref() {
            Some(published) => published.publisher.clone(),
            None => IndexPublisher::new(IndexPublisherOptions {
                indexes_root: self.indexes_root.clone(),
                library_key: create_library_key(snapshot.library_root())?,
            })?,
        };
        let projection = build_index_projection(&snapshot.compilation);
        let status = publisher.status()?;
        if status
            .manifest
            .as_ref()
            .is_none_or(|manifest| manifest.source_fingerprint != projection.source_fingerprint)
        {
            publisher.publish(&projection)?;
        }
        let index = TursoKnowledgeIndex::open(&publisher)?;
        let response = operation(&index);
        *current = Some(PublishedIndex {
            sequence: snapshot.sequence,
            publisher,
            index,
        });
        response
    }
}
