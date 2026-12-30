use std::{
    path::{Path, PathBuf},
    sync::{
        Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Result, anyhow, ensure};
use castle_core::{ProjectionCache, locale_compare, normalize_search_text};
use castle_index::{
    IndexPublisher, IndexPublisherOptions, KnowledgeIndex, TursoKnowledgeIndex, create_library_key,
};
use rayon::prelude::*;

use crate::{AppSnapshot, CatalogNote, SessionEpoch};

pub(super) struct LibrarySearch {
    epoch: SessionEpoch,
    cache_root: PathBuf,
    retired: AtomicBool,
    publication: Mutex<ProjectionCache>,
    generation: RwLock<Option<PublishedIndex>>,
}

pub(super) fn derived_path(cache_root: &Path, project: &Path) -> PathBuf {
    let key = create_library_key(project).unwrap_or_default();
    cache_root.join("compiled").join(format!("v1-{key}.zst"))
}

impl AppSnapshot {
    pub fn fallback_search(&self, query: &str, limit: usize) -> Vec<&CatalogNote> {
        self.fallback_matches(query, limit, false)
    }

    pub fn fallback_library_search(&self, query: &str, limit: usize) -> Vec<&CatalogNote> {
        self.fallback_matches(query, limit, true)
    }

    fn fallback_matches(&self, query: &str, limit: usize, library_only: bool) -> Vec<&CatalogNote> {
        let query = normalize_search_text(query);
        let tokens = query.split_whitespace().collect::<Vec<_>>();
        if tokens.is_empty() || limit == 0 {
            return Vec::new();
        }
        let matches = |text: &str| tokens.iter().all(|token| text.contains(token));
        let entries = &self.compilation.search_index.entries;
        let normalized = self.normalized_search_entries.get_or_init(|| {
            entries
                .par_iter()
                .with_min_len(128)
                .map(|entry| normalize_search_text(&entry.text))
                .collect()
        });
        let mut results = entries
            .iter()
            .zip(normalized)
            .filter_map(|(entry, text)| {
                if !matches(text) {
                    return None;
                }
                let note = self.note_by_id(&entry.id)?;
                if library_only && !castle_core::is_library_section(&note.section) {
                    return None;
                }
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
                    let first_code_unit = text[..first].encode_utf16().count();
                    occurrences.min(25) * 6 + 60_usize.saturating_sub(first_code_unit / 100)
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
    pub(super) fn new(epoch: SessionEpoch, cache_root: PathBuf) -> Self {
        Self {
            epoch,
            cache_root,
            retired: AtomicBool::new(false),
            publication: Mutex::default(),
            generation: RwLock::new(None),
        }
    }

    pub(super) fn retire(&self) {
        self.retired.store(true, Ordering::Release);
    }

    pub(super) fn finish_pending(&self) {
        // Wait for any in-flight publication or query before releasing the index.
        let mut publication = self.publication.lock();
        if let Ok(cache) = &mut publication {
            **cache = ProjectionCache::default();
        }
        if let Ok(mut current) = self.generation.write() {
            *current = None;
        }
    }

    /// Never queue interactive searches behind a build. Readers keep the old
    /// generation alive until they finish, including during session shutdown.
    pub(super) fn with_ready_index<T>(
        &self,
        snapshot: &AppSnapshot,
        operation: impl FnOnce(&TursoKnowledgeIndex) -> Result<T>,
    ) -> Result<Option<T>> {
        ensure!(
            snapshot.epoch() == self.epoch,
            "The library changed before search could start."
        );
        let current = self
            .generation
            .read()
            .map_err(|_| anyhow!("The search index is unavailable."))?;
        ensure!(
            !self.retired.load(Ordering::Acquire),
            "The library search session has closed."
        );
        let Some(published) = current.as_ref() else {
            return Ok(None);
        };
        ensure!(
            snapshot.sequence >= published.sequence,
            "A newer library snapshot is indexed."
        );
        if snapshot.sequence != published.sequence {
            return Ok(None);
        }
        operation(&published.index).map(Some)
    }

    pub(super) fn with_index<T>(
        &self,
        snapshot: &AppSnapshot,
        operation: impl FnOnce(&TursoKnowledgeIndex) -> Result<T>,
    ) -> Result<T> {
        let mut publication = self
            .publication
            .lock()
            .map_err(|_| anyhow!("The search publisher is unavailable."))?;
        if self.with_ready_index(snapshot, |_| Ok(()))?.is_none() {
            self.publish(snapshot, &mut publication)?;
        }
        self.with_ready_index(snapshot, operation)?
            .ok_or_else(|| anyhow!("The library changed before search could start."))
    }

    fn publish(&self, snapshot: &AppSnapshot, cache: &mut ProjectionCache) -> Result<()> {
        let (publisher, previous) = match self
            .generation
            .read()
            .map_err(|_| anyhow!("The search index is unavailable."))?
            .as_ref()
        {
            Some(published) => (published.publisher.clone(), Some(published.index.clone())),
            None => (
                IndexPublisher::new(IndexPublisherOptions {
                    indexes_root: self.cache_root.join("knowledge/indexes"),
                    library_key: create_library_key(&snapshot.project_path)?,
                })?,
                None,
            ),
        };
        let projection = cache.project(&snapshot.compilation);
        if publisher.needs_publication(&projection.source_fingerprint)? {
            publisher.publish(&projection)?;
        }
        let index = TursoKnowledgeIndex::open(&publisher)?;
        ensure!(
            index.metadata().source_fingerprint == projection.source_fingerprint,
            "The library index changed before the snapshot could be queried."
        );
        index.prepare_search(previous.as_ref())?;
        let published = PublishedIndex {
            sequence: snapshot.sequence,
            publisher,
            index,
        };
        *self
            .generation
            .write()
            .map_err(|_| anyhow!("The search index is unavailable."))? = Some(published);
        // The generation is already queryable. Cache derived fields once,
        // on the background publisher, outside the edit and shutdown paths.
        if previous.is_none() && !self.retired.load(Ordering::Acquire) {
            let path = derived_path(&self.cache_root, &snapshot.project_path);
            let _ = snapshot.compilation.cache_derived_fields(&path);
        }
        Ok(())
    }
}
