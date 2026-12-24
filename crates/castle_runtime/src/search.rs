use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Result, anyhow, ensure};
use castle_core::{build_index_projection, locale_compare, normalize_search_text};
use castle_index::{
    CastleToolService, EmbeddingRuntime, EmbeddingRuntimeStatus, IndexPublisher,
    IndexPublisherOptions, KnowledgeIndex, KnowledgeOverview, SearchMode, SearchRequest,
    SearchResponse, TursoKnowledgeIndex, create_library_key,
};

use crate::{AppSnapshot, CatalogNote, SessionEpoch};

pub(super) struct LibrarySearch {
    epoch: SessionEpoch,
    knowledge_root: PathBuf,
    #[cfg(not(target_os = "ios"))]
    local_embeddings: bool,
    retired: AtomicBool,
    generation: Mutex<Option<PublishedIndex>>,
}

#[derive(Debug)]
pub struct KnowledgeInsights {
    pub overview: KnowledgeOverview,
    pub semantic_available: bool,
    pub embedding: Option<EmbeddingRuntimeStatus>,
}

impl AppSnapshot {
    pub fn fallback_search(&self, query: &str, limit: usize) -> Vec<&CatalogNote> {
        let query = normalize_search_text(query);
        let tokens = query.split_whitespace().collect::<Vec<_>>();
        if tokens.is_empty() || limit == 0 {
            return Vec::new();
        }
        let matches = |text: &str| tokens.iter().all(|token| text.contains(token));
        let entries = &self.compilation.search_index.entries;
        let normalized = self.normalized_search_entries.get_or_init(|| {
            entries
                .iter()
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
    embeddings: Option<EmbeddingRuntime>,
}

impl PublishedIndex {
    fn tools(&self) -> CastleToolService {
        let mut tools = CastleToolService::new(Arc::new(self.index.clone()));
        if let Some(provider) = self
            .embeddings
            .as_ref()
            .and_then(|runtime| runtime.provider().ok().flatten())
        {
            tools = tools.with_embedding_provider(provider);
        }
        tools
    }
}

impl LibrarySearch {
    /// Pin one immutable generation for the turn, releasing the publication
    /// lock before the first network request.
    pub(super) fn chat_tools(&self, snapshot: &AppSnapshot) -> Result<CastleToolService> {
        self.with_generation(snapshot, |published| Ok(published.tools()))
    }

    pub(super) fn new(
        epoch: SessionEpoch,
        knowledge_root: PathBuf,
        #[cfg_attr(target_os = "ios", allow(unused_variables))] local_embeddings: bool,
    ) -> Self {
        Self {
            epoch,
            knowledge_root,
            #[cfg(not(target_os = "ios"))]
            local_embeddings,
            retired: AtomicBool::new(false),
            generation: Mutex::new(None),
        }
    }

    pub(super) fn retire(&self) {
        self.retired.store(true, Ordering::Release);
    }

    pub(super) fn finish_pending(&self) {
        let current = self
            .generation
            .lock()
            .ok()
            .and_then(|mut current| current.take());
        if let Some(embeddings) = current.and_then(|published| published.embeddings) {
            let _ = embeddings.shutdown();
        }
    }

    pub(super) fn search(
        &self,
        snapshot: &AppSnapshot,
        request: SearchRequest,
    ) -> Result<SearchResponse> {
        self.with_generation(snapshot, |published| {
            if request.mode == SearchMode::Lexical {
                return published.index.search(request);
            }
            published.tools().search_knowledge(request)
        })
    }

    pub(super) fn knowledge_insights(&self, snapshot: &AppSnapshot) -> Result<KnowledgeInsights> {
        self.with_generation(snapshot, |published| {
            Ok(KnowledgeInsights {
                overview: published.index.knowledge_overview()?,
                semantic_available: published.index.metadata().semantic_available,
                embedding: published
                    .embeddings
                    .as_ref()
                    .map(EmbeddingRuntime::status)
                    .transpose()?,
            })
        })
    }

    pub(super) fn with_index<T>(
        &self,
        snapshot: &AppSnapshot,
        operation: impl FnOnce(&TursoKnowledgeIndex) -> Result<T>,
    ) -> Result<T> {
        self.with_generation(snapshot, |published| operation(&published.index))
    }

    fn with_generation<T>(
        &self,
        snapshot: &AppSnapshot,
        operation: impl FnOnce(&PublishedIndex) -> Result<T>,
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
        if let Some(published) = current.as_mut() {
            ensure!(
                snapshot.sequence >= published.sequence,
                "A newer library snapshot is indexed."
            );
            if snapshot.sequence == published.sequence {
                // The embedding worker may have replaced the lexical generation
                // without a new Markdown snapshot.
                if let Ok(resolved) = published.publisher.resolve_current()
                    && resolved.manifest.generation != published.index.metadata().generation
                    && let Ok(index) = TursoKnowledgeIndex::open(&published.publisher)
                    && index.metadata().source_fingerprint
                        == published.index.metadata().source_fingerprint
                {
                    published.index = index;
                }
                return operation(published);
            }
        }

        let publisher = match current.as_ref() {
            Some(published) => published.publisher.clone(),
            None => IndexPublisher::new(IndexPublisherOptions {
                indexes_root: self.knowledge_root.join("indexes"),
                library_key: create_library_key(&snapshot.project_path)?,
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
        ensure!(
            index.metadata().source_fingerprint == projection.source_fingerprint,
            "The library index changed before the snapshot could be queried."
        );
        let embeddings = match current.as_ref() {
            Some(published) => published.embeddings.clone(),
            #[cfg(not(target_os = "ios"))]
            None if self.local_embeddings => {
                EmbeddingRuntime::start_local(publisher.clone(), &self.knowledge_root).ok()
            }
            None => None,
        };
        if let Some(runtime) = &embeddings
            && !index.metadata().semantic_available
            && current.as_ref().is_none_or(|published| {
                published.index.metadata().source_fingerprint != projection.source_fingerprint
            })
        {
            let _ = runtime.schedule(projection);
        }
        let published = PublishedIndex {
            sequence: snapshot.sequence,
            publisher,
            index,
            embeddings,
        };
        let response = operation(&published);
        *current = Some(published);
        response
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs, thread,
        time::{Duration, Instant},
    };

    use castle_core::{CompileOptions, compile_library};
    use castle_index::{
        DeterministicEmbeddingProvider, EmbeddingCache, EmbeddingProvider, EmbeddingSyncOptions,
    };

    use super::*;

    #[test]
    fn adopts_semantic_publications_without_a_new_markdown_snapshot() {
        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        fs::create_dir_all(library.join("notes")).unwrap();
        fs::write(
            library.join("notes/one.md"),
            "# One\n\nLocal semantic retrieval.",
        )
        .unwrap();
        let epoch = SessionEpoch::next();
        let snapshot = || {
            AppSnapshot::new(
                epoch,
                Arc::new(
                    compile_library(&CompileOptions::new(&library, temporary.path())).unwrap(),
                ),
                library.clone(),
                None,
                None,
            )
        };
        let initial = snapshot();
        let search = LibrarySearch::new(epoch, temporary.path().join("knowledge"), false);
        let request = SearchRequest {
            query: "semantic retrieval".into(),
            mode: SearchMode::Hybrid,
            ..Default::default()
        };
        let fallback = search.search(&initial, request.clone()).unwrap();
        assert_eq!(fallback.mode_used, SearchMode::Lexical);

        let provider = Arc::new(DeterministicEmbeddingProvider::new(16).unwrap());
        let mut current = search.generation.lock().unwrap();
        let published = current.as_mut().unwrap();
        let runtime = EmbeddingRuntime::start(
            published.publisher.clone(),
            EmbeddingCache::new(temporary.path().join("embeddings.db")),
            provider.metadata(),
            EmbeddingSyncOptions::default(),
            move || Ok(provider),
        )
        .unwrap();
        runtime
            .schedule(build_index_projection(&initial.compilation))
            .unwrap();
        published.embeddings = Some(runtime.clone());
        drop(current);

        let wait_for_embeddings = |snapshot: &AppSnapshot| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let insights = search.knowledge_insights(snapshot).unwrap();
                if insights.semantic_available {
                    return insights;
                }
                assert!(Instant::now() < deadline, "{:?}", insights.embedding);
                thread::sleep(Duration::from_millis(10));
            }
        };
        let insights = wait_for_embeddings(&initial);
        assert_ne!(insights.overview.generation, fallback.generation);
        assert!(insights.overview.embedded_chunks > 0);
        assert_eq!(
            search.search(&initial, request.clone()).unwrap().mode_used,
            SearchMode::Hybrid
        );

        fs::write(
            library.join("notes/two.md"),
            "# Two\n\nAnother searchable note.",
        )
        .unwrap();
        let updated = snapshot();
        let insights = wait_for_embeddings(&updated);
        assert_eq!(insights.overview.notes.total, 2);
        let response = search.search(&updated, request).unwrap();
        assert_eq!(response.mode_used, SearchMode::Hybrid);
        assert_eq!(response.generation, insights.overview.generation);
        assert!(search.knowledge_insights(&initial).is_err());
        search.retire();
        search.finish_pending();
        assert_eq!(
            runtime.status().unwrap().state,
            castle_index::EmbeddingRuntimeState::Shutdown
        );
    }
}
