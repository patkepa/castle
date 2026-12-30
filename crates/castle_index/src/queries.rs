use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

use anyhow::{Context, Result, anyhow, ensure};
use castle_core::normalize_search_text;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use turso::{Builder, Connection};

use crate::{
    CurrentIndexManifest, IndexPublisher, ResolvedIndex,
    blocks::{self, Document, SearchCache},
    publisher::{harden_database_files, remove_empty_sidecars},
};

const MAXIMUM_QUERY_CHARACTERS: usize = 512;
pub const MAXIMUM_SEARCH_RESULTS: usize = 50;
const DEFAULT_SEARCH_RESULTS: usize = 12;
const MAXIMUM_CONTEXT_BYTES: usize = 64 * 1024;
const DEFAULT_CONTEXT_BYTES: usize = 16 * 1024;
const MAXIMUM_STRUCTURED_RESULTS: usize = 100;
const QUERY_DATABASE_CACHE_GENERATIONS: usize = 2;

#[derive(Debug)]
struct QueryDatabase {
    runtime: tokio::runtime::Runtime,
    _database: turso::Database,
    connection: Connection,
}

type SharedQueryDatabase = Arc<Mutex<QueryDatabase>>;

/// Navigation uses one preview per document. Knowledge tools can return
/// multiple matching passages from the same document.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SearchScope {
    Passages,
    AllNotes,
    LibraryNotes,
}

static QUERY_DATABASE_CACHE: OnceLock<Mutex<VecDeque<(PathBuf, SharedQueryDatabase)>>> =
    OnceLock::new();

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchFilters {
    pub section: Option<String>,
    pub record_type: Option<String>,
    pub tag: Option<String>,
    pub status: Option<String>,
    pub person_id: Option<String>,
    pub modified_from: Option<String>,
    pub modified_to: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchRequest {
    pub query: String,
    #[serde(default)]
    pub filters: SearchFilters,
    pub current_note_id: Option<String>,
    #[serde(default)]
    pub attached_note_ids: Vec<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub query: String,
    pub generation: String,
    pub source_fingerprint: String,
    pub results: Vec<SearchResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub note_id: String,
    pub record_id: Option<String>,
    pub title: String,
    pub route: String,
    pub source_file: String,
    pub heading_path: String,
    pub start_line: usize,
    pub end_line: usize,
    pub excerpt: String,
    pub lexical_score: f64,
    pub structured_score: f64,
    pub final_score: f64,
    pub explanation_codes: Vec<String>,
    pub source_revision: String,
    pub index_generation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NoteContextRequest {
    pub note_id: String,
    pub start_line: Option<usize>,
    pub end_line: Option<usize>,
    pub max_bytes: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteContext {
    pub note_id: String,
    pub title: String,
    pub route: String,
    pub source_file: String,
    pub start_line: usize,
    pub end_line: usize,
    pub markdown: String,
    pub truncated: bool,
    pub source_revision: String,
    pub index_generation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RelatedNotesRequest {
    pub note_id: String,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    Task,
    Event,
    Person,
    Relationship,
}

impl EntityKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::Event => "event",
            Self::Person => "person",
            Self::Relationship => "relationship",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EntityQuery {
    pub status: Option<String>,
    pub person_id: Option<String>,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    pub relation: Option<String>,
    pub alignment: Option<String>,
    pub known_from: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructuredQueryResponse {
    pub kind: String,
    pub generation: String,
    pub source_fingerprint: String,
    pub items: Vec<JsonValue>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CountBucket {
    pub label: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EntityAnalytics {
    pub kind: String,
    pub total: u64,
    pub statuses: Vec<CountBucket>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NoteAnalytics {
    pub total: u64,
    pub word_count: u64,
    pub reading_minutes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeOverview {
    pub generation: String,
    pub source_fingerprint: String,
    pub notes: NoteAnalytics,
    pub links: u64,
    pub chunks: u64,
    pub entities: Vec<EntityAnalytics>,
}

pub trait KnowledgeIndex: Send + Sync {
    fn metadata(&self) -> &CurrentIndexManifest;
    fn search(&self, request: SearchRequest) -> Result<SearchResponse>;
    fn read_note(&self, request: NoteContextRequest) -> Result<NoteContext>;
    fn related_notes(&self, request: RelatedNotesRequest) -> Result<SearchResponse>;
    fn query_entities(
        &self,
        kind: EntityKind,
        request: EntityQuery,
    ) -> Result<StructuredQueryResponse>;
    fn knowledge_overview(&self) -> Result<KnowledgeOverview>;
    fn read_domain_document(&self, kind: &str) -> Result<JsonValue>;
}

#[derive(Debug, Clone)]
pub struct TursoKnowledgeIndex {
    resolved: ResolvedIndex,
    query_database: SharedQueryDatabase,
    documents: Arc<OnceLock<SearchCache>>,
}

impl TursoKnowledgeIndex {
    /// Decode the bounded search cache on the background publisher, before
    /// interactive queries arrive. Other consumers can load it lazily.
    pub fn prepare_search(&self, previous: Option<&Self>) -> Result<()> {
        self.run(async |connection| {
            let previous = previous.and_then(|index| index.documents.get());
            SearchCache::prepare(connection, &self.documents, previous).await?;
            Ok(())
        })
    }

    pub fn search_in(&self, request: SearchRequest, scope: SearchScope) -> Result<SearchResponse> {
        validate_search_request(&request)?;
        let manifest = self.resolved.manifest.clone();
        self.run(async move |connection| {
            search_async(connection, &self.documents, &manifest, request, scope).await
        })
    }

    pub fn open(publisher: &IndexPublisher) -> Result<Self> {
        let resolved = publisher.resolve_current()?;
        let query_database = open_query_database(&resolved.database_path)?;
        Ok(Self {
            resolved,
            query_database,
            documents: Arc::default(),
        })
    }

    fn run<T: Send>(
        &self,
        operation: impl AsyncFnOnce(&Connection) -> Result<T> + Send,
    ) -> Result<T> {
        // Apple dispatch queues have small stacks. Turso parses nested search SQL
        // synchronously on the thread driving this current-thread runtime.
        #[cfg(target_vendor = "apple")]
        {
            std::thread::scope(|scope| {
                std::thread::Builder::new()
                    .name("castle-index-query".into())
                    .stack_size(8 * 1024 * 1024)
                    .spawn_scoped(scope, || self.run_query(operation))?
                    .join()
                    .map_err(|_| anyhow!("Castle knowledge-query worker stopped"))?
            })
        }
        #[cfg(not(target_vendor = "apple"))]
        self.run_query(operation)
    }

    fn run_query<T>(&self, operation: impl AsyncFnOnce(&Connection) -> Result<T>) -> Result<T> {
        let query_database = self
            .query_database
            .lock()
            .map_err(|_| anyhow!("Castle knowledge-query database lock failed"))?;
        let result = query_database
            .runtime
            .block_on(operation(&query_database.connection));
        drop(query_database);
        harden_database_files(&self.resolved.database_path)?;
        result
    }
}

fn open_query_database(database_path: &Path) -> Result<SharedQueryDatabase> {
    let cache = QUERY_DATABASE_CACHE.get_or_init(|| Mutex::new(VecDeque::new()));
    {
        let cache = cache
            .lock()
            .map_err(|_| anyhow!("Castle knowledge-query cache lock failed"))?;
        if let Some((_, database)) = cache
            .iter()
            .find(|(cached_path, _)| cached_path == database_path)
        {
            return Ok(Arc::clone(database));
        }
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("Castle could not start the knowledge-query runtime")?;
    let database = runtime.block_on(async {
        Builder::new_local(utf8_path(database_path)?)
            .build()
            .await
            .context("Castle could not open the current knowledge index")
    })?;
    harden_database_files(database_path)?;
    remove_empty_sidecars(database_path)?;
    let connection = database
        .connect()
        .context("Castle could not connect to the current knowledge index")?;
    runtime.block_on(connection.execute("PRAGMA query_only = 1", ()))?;
    let loaded = Arc::new(Mutex::new(QueryDatabase {
        runtime,
        _database: database,
        connection,
    }));

    let mut cache = cache
        .lock()
        .map_err(|_| anyhow!("Castle knowledge-query cache lock failed"))?;
    if let Some((_, database)) = cache
        .iter()
        .find(|(cached_path, _)| cached_path == database_path)
    {
        return Ok(Arc::clone(database));
    }
    cache.push_front((database_path.to_path_buf(), Arc::clone(&loaded)));
    cache.truncate(QUERY_DATABASE_CACHE_GENERATIONS);
    Ok(loaded)
}

impl KnowledgeIndex for TursoKnowledgeIndex {
    fn metadata(&self) -> &CurrentIndexManifest {
        &self.resolved.manifest
    }

    fn search(&self, request: SearchRequest) -> Result<SearchResponse> {
        self.search_in(request, SearchScope::Passages)
    }

    fn read_note(&self, request: NoteContextRequest) -> Result<NoteContext> {
        validate_identifier(&request.note_id, "note ID")?;
        let maximum_bytes = request.max_bytes.unwrap_or(DEFAULT_CONTEXT_BYTES);
        ensure!(
            (1..=MAXIMUM_CONTEXT_BYTES).contains(&maximum_bytes),
            "Castle note context byte limit is invalid"
        );
        if let (Some(start), Some(end)) = (request.start_line, request.end_line) {
            ensure!(
                start > 0 && end >= start,
                "Castle note line range is invalid"
            );
        }
        let manifest = self.resolved.manifest.clone();
        self.run(async move |connection| {
            read_note_async(connection, &manifest, request, maximum_bytes).await
        })
    }

    fn related_notes(&self, request: RelatedNotesRequest) -> Result<SearchResponse> {
        validate_identifier(&request.note_id, "note ID")?;
        let limit = bounded_limit(
            request.limit,
            DEFAULT_SEARCH_RESULTS,
            MAXIMUM_SEARCH_RESULTS,
        )?;
        let manifest = self.resolved.manifest.clone();
        self.run(async move |connection| {
            related_notes_async(connection, &manifest, &request.note_id, limit).await
        })
    }

    fn query_entities(
        &self,
        kind: EntityKind,
        request: EntityQuery,
    ) -> Result<StructuredQueryResponse> {
        for value in [
            request.status.as_deref(),
            request.person_id.as_deref(),
            request.date_from.as_deref(),
            request.date_to.as_deref(),
            request.relation.as_deref(),
            request.alignment.as_deref(),
            request.known_from.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            ensure!(
                !value.is_empty() && value.len() <= 512 && !value.contains('\0'),
                "Castle rejected an invalid structured query"
            );
        }
        let limit = bounded_limit(request.limit, 50, MAXIMUM_STRUCTURED_RESULTS)?;
        let manifest = self.resolved.manifest.clone();
        self.run(async move |connection| {
            query_entities_async(connection, &manifest, kind, request, limit).await
        })
    }

    fn knowledge_overview(&self) -> Result<KnowledgeOverview> {
        let manifest = self.resolved.manifest.clone();
        self.run(async move |connection| knowledge_overview_async(connection, &manifest).await)
    }

    fn read_domain_document(&self, kind: &str) -> Result<JsonValue> {
        ensure!(
            kind == "relationship_graph",
            "Castle rejected an unknown domain document"
        );
        let kind = kind.to_owned();
        self.run(async move |connection| {
            let payload = scalar_string(
                connection,
                "SELECT payload_json FROM domain_documents WHERE kind = ?1",
                [kind],
            )
            .await?;
            Ok(serde_json::from_str(&payload)?)
        })
    }
}

async fn search_async(
    connection: &Connection,
    cache: &OnceLock<SearchCache>,
    manifest: &CurrentIndexManifest,
    request: SearchRequest,
    scope: SearchScope,
) -> Result<SearchResponse> {
    let normalized_query = normalize_search_text(&request.query);
    let tokens = normalized_query.split_whitespace().collect::<Vec<_>>();
    let limit = bounded_limit(
        request.limit,
        DEFAULT_SEARCH_RESULTS,
        MAXIMUM_SEARCH_RESULTS,
    )?;
    let reference_filters = load_reference_filters(connection, &request.filters).await?;
    let graph_neighbors = load_graph_neighbors(connection, &request).await?;
    let attached = request
        .attached_note_ids
        .iter()
        .map(String::as_str)
        .collect::<std::collections::HashSet<_>>();
    let mut results = Vec::new();
    let mut previews = HashMap::<String, (String, SearchResult)>::new();
    SearchCache::prepare(connection, cache, None)
        .await?
        .visit(connection, |candidate| {
            if tokens.is_empty()
                || (scope == SearchScope::LibraryNotes
                    && !castle_core::is_library_section(&candidate.section))
                || !passes_filters(candidate, &request.filters, &reference_filters)
            {
                return Ok(());
            }
            // Only passage search includes code and syntax missing from
            // the document. Check those words separately for each passage.
            let mut missing = Vec::new();
            for &token in &tokens {
                if !candidate.text.contains(token) {
                    if scope != SearchScope::Passages {
                        return Ok(());
                    }
                    missing.push(token);
                }
            }
            let title = normalize_search_text(&candidate.title);
            let aliases = &candidate.aliases;
            let tags = &candidate.tags;
            for passage in &candidate.passages {
                let text = passage.text(candidate)?;
                if !missing.iter().all(|token| text.contains(token)) {
                    continue;
                }
                let heading = normalize_search_text(&passage.heading);
                let matched = tokens
                    .iter()
                    .filter(|&&token| {
                        title.contains(token)
                            || aliases.contains(token)
                            || tags.contains(token)
                            || heading.contains(token)
                            || text.contains(token)
                    })
                    .count();
                let whole_passage = matched == tokens.len();

                let mut lexical_score = tokens.len() as f64 * 25.0;
                let mut structured_score = 0.0;
                let mut explanations = Vec::new();
                if title == normalized_query {
                    lexical_score += 1_000.0;
                    explanations.push("exact_title".to_owned());
                } else if title.starts_with(&normalized_query) {
                    lexical_score += 750.0;
                    explanations.push("title_prefix".to_owned());
                } else if tokens.iter().all(|token| title.contains(token)) {
                    lexical_score += 600.0;
                    explanations.push("title_match".to_owned());
                } else if aliases
                    .split_whitespace()
                    .any(|alias| alias == normalized_query)
                {
                    lexical_score += 850.0;
                    explanations.push("exact_alias".to_owned());
                } else if tokens.iter().all(|token| aliases.contains(token)) {
                    lexical_score += 500.0;
                    explanations.push("alias_match".to_owned());
                } else if tokens.iter().all(|token| heading.contains(token)) {
                    lexical_score += 400.0;
                    explanations.push("heading_match".to_owned());
                } else if tokens.iter().all(|token| tags.contains(token)) {
                    lexical_score += 350.0;
                    explanations.push("tag_match".to_owned());
                } else if whole_passage {
                    lexical_score += 100.0;
                    explanations.push("content_match".to_owned());
                } else {
                    lexical_score += 50.0 * matched as f64 / tokens.len() as f64;
                    explanations.push("document_match".to_owned());
                }
                if request.current_note_id.as_deref() == Some(candidate.note_id.as_str()) {
                    structured_score += 80.0;
                    explanations.push("current_note".to_owned());
                }
                if attached.contains(candidate.note_id.as_str()) {
                    structured_score += 160.0;
                    explanations.push("explicit_attachment".to_owned());
                }
                if graph_neighbors.contains(candidate.note_id.as_str()) {
                    structured_score += 40.0;
                    explanations.push("graph_neighbor".to_owned());
                }
                if candidate.pinned {
                    structured_score += 20.0;
                    explanations.push("pinned".to_owned());
                }
                let final_score = lexical_score + structured_score;
                // Keep only the best preview while scanning a document. On a
                // filename or title match, prefer its opening over an arbitrary chunk.
                let preview = scope != SearchScope::Passages || !whole_passage;
                if preview
                    && let Some((_, best)) = previews.get(&candidate.note_id)
                    && (best.final_score > final_score
                        || (best.final_score == final_score
                            && best.start_line <= passage.start_line))
                {
                    continue;
                }
                let ranked = (
                    format!("{}:{}", candidate.modified_at, passage.key),
                    SearchResult {
                        note_id: candidate.note_id.clone(),
                        record_id: candidate.record_id.clone(),
                        title: candidate.title.clone(),
                        route: candidate.route.clone(),
                        source_file: candidate.source_file.clone(),
                        heading_path: passage.heading.clone(),
                        start_line: passage.start_line,
                        end_line: passage.end_line,
                        excerpt: passage.excerpt.clone(),
                        lexical_score,
                        structured_score,
                        final_score,
                        explanation_codes: explanations,
                        source_revision: candidate.source_revision.clone(),
                        index_generation: manifest.generation.clone(),
                    },
                );
                if preview {
                    previews.insert(ranked.1.note_id.clone(), ranked);
                } else {
                    results.push(ranked);
                }
            }
            Ok(())
        })
        .await?;
    // Knowledge tools only need a document preview if no single passage matched.
    for (_, passage) in &results {
        previews.remove(&passage.note_id);
    }
    results.extend(previews.into_values());
    let rank = |left: &(String, SearchResult), right: &(String, SearchResult)| {
        right
            .1
            .final_score
            .total_cmp(&left.1.final_score)
            .then_with(|| right.0.cmp(&left.0))
    };
    // Navigation has one candidate per note. Passage search still needs
    // the full ordering to apply its two-results-per-note rule.
    if scope != SearchScope::Passages && results.len() > limit {
        results.select_nth_unstable_by(limit, rank);
        results.truncate(limit);
    }
    results.sort_by(rank);
    let mut per_note = HashMap::<String, usize>::new();
    let mut deduplicated = Vec::new();
    for (_, result) in results {
        let count = per_note.entry(result.note_id.clone()).or_default();
        if *count >= 2 {
            continue;
        }
        *count += 1;
        deduplicated.push(result);
        if deduplicated.len() == limit {
            break;
        }
    }
    Ok(SearchResponse {
        query: request.query,
        generation: manifest.generation.clone(),
        source_fingerprint: manifest.source_fingerprint.clone(),
        results: deduplicated,
    })
}

async fn read_note_async(
    connection: &Connection,
    manifest: &CurrentIndexManifest,
    request: NoteContextRequest,
    maximum_bytes: usize,
) -> Result<NoteContext> {
    let mut rows = connection
        .query(
            "SELECT title, route, source_file, markdown,
                    source_line_offset, source_revision
             FROM notes JOIN search_blocks USING(block_id) WHERE note_id = ?1",
            [request.note_id.as_str()],
        )
        .await?;
    let row = rows
        .next()
        .await?
        .ok_or_else(|| anyhow!("Castle could not find note {}", request.note_id))?;
    let title: String = row.get(0)?;
    let route: String = row.get(1)?;
    let source_file: String = row.get(2)?;
    let bodies = blocks::decode::<Vec<(String, String)>>(&row.get::<Vec<u8>>(3)?)?;
    let (_, markdown) = bodies
        .into_iter()
        .find(|(id, _)| id == &request.note_id)
        .context("Missing note in index block")?;
    let offset = row.get::<i64>(4)? as usize;
    let source_revision: String = row.get(5)?;
    let lines = markdown.lines().collect::<Vec<_>>();
    let first_source_line = offset + 1;
    let requested_start = request.start_line.unwrap_or(first_source_line);
    let requested_end = request.end_line.unwrap_or(offset + lines.len());
    ensure!(
        requested_start >= first_source_line && requested_end <= offset + lines.len(),
        "Castle note line range is outside the compiled note"
    );
    let first = requested_start - first_source_line;
    let last_exclusive = requested_end - offset;
    let selected = lines[first..last_exclusive].join("\n");
    let (markdown, truncated) = truncate_utf8(&selected, maximum_bytes);
    let returned_lines = markdown.lines().count();
    Ok(NoteContext {
        note_id: request.note_id,
        title,
        route,
        source_file,
        start_line: requested_start,
        end_line: requested_start + returned_lines.saturating_sub(1),
        markdown,
        truncated,
        source_revision,
        index_generation: manifest.generation.clone(),
    })
}

async fn related_notes_async(
    connection: &Connection,
    manifest: &CurrentIndexManifest,
    note_id: &str,
    limit: usize,
) -> Result<SearchResponse> {
    let mut rows = connection
        .query(
            "SELECT DISTINCT n.note_id, n.record_id, n.title, n.route, n.source_file,
                    n.excerpt, n.source_revision,
                    CASE WHEN l.source_note_id = ?1 THEN 'outgoing' ELSE 'backlink' END
             FROM note_links l
             JOIN notes n ON n.note_id = CASE
               WHEN l.source_note_id = ?1 THEN l.target_note_id ELSE l.source_note_id END
             WHERE (l.source_note_id = ?1 OR l.target_note_id = ?1)
             ORDER BY n.title
             LIMIT ?2",
            (note_id, limit as i64),
        )
        .await?;
    let mut results = Vec::new();
    while let Some(row) = rows.next().await? {
        let explanation: String = row.get(7)?;
        results.push(SearchResult {
            note_id: row.get(0)?,
            record_id: row.get(1)?,
            title: row.get(2)?,
            route: row.get(3)?,
            source_file: row.get(4)?,
            heading_path: String::new(),
            start_line: 1,
            end_line: 1,
            excerpt: row.get(5)?,
            lexical_score: 0.0,
            structured_score: 1.0,
            final_score: 1.0,
            explanation_codes: vec![explanation],
            source_revision: row.get(6)?,
            index_generation: manifest.generation.clone(),
        });
    }
    Ok(SearchResponse {
        query: String::new(),
        generation: manifest.generation.clone(),
        source_fingerprint: manifest.source_fingerprint.clone(),
        results,
    })
}

async fn query_entities_async(
    connection: &Connection,
    manifest: &CurrentIndexManifest,
    kind: EntityKind,
    request: EntityQuery,
    limit: usize,
) -> Result<StructuredQueryResponse> {
    let mut rows = connection
        .query(
            "SELECT payload_json FROM domain_entities
             WHERE kind = ?1 ORDER BY ordinal",
            [kind.as_str()],
        )
        .await?;
    let mut items = Vec::new();
    let mut matched = 0;
    while let Some(row) = rows.next().await? {
        let payload: String = row.get(0)?;
        let value: JsonValue = serde_json::from_str(&payload)?;
        if !entity_matches(&value, &request) {
            continue;
        }
        matched += 1;
        if items.len() < limit {
            items.push(value);
        }
    }
    Ok(StructuredQueryResponse {
        kind: kind.as_str().to_owned(),
        generation: manifest.generation.clone(),
        source_fingerprint: manifest.source_fingerprint.clone(),
        truncated: matched > items.len(),
        items,
    })
}

async fn knowledge_overview_async(
    connection: &Connection,
    manifest: &CurrentIndexManifest,
) -> Result<KnowledgeOverview> {
    let mut note_rows = connection
        .query(
            "SELECT COUNT(*), COALESCE(SUM(word_count), 0),
                    COALESCE(SUM(reading_minutes), 0), COALESCE(SUM(chunk_count), 0)
             FROM notes",
            (),
        )
        .await?;
    let note_row = note_rows
        .next()
        .await?
        .ok_or_else(|| anyhow!("Castle index note analytics returned no row"))?;
    let notes = NoteAnalytics {
        total: unsigned_count(note_row.get::<i64>(0)?, "note count")?,
        word_count: unsigned_count(note_row.get::<i64>(1)?, "word count")?,
        reading_minutes: unsigned_count(note_row.get::<i64>(2)?, "reading minutes")?,
    };
    let links = scalar_count(connection, "SELECT COUNT(*) FROM note_links").await?;
    let chunks = unsigned_count(note_row.get::<i64>(3)?, "chunk count")?;

    let mut entity_rows = connection
        .query(
            "SELECT kind, status, COUNT(*)
             FROM domain_entities
             GROUP BY kind, status
             ORDER BY kind, status",
            (),
        )
        .await?;
    let mut entities = Vec::<EntityAnalytics>::new();
    while let Some(row) = entity_rows.next().await? {
        let kind: String = row.get(0)?;
        let status: String = row.get(1)?;
        let count = unsigned_count(row.get::<i64>(2)?, "entity count")?;
        if entities.last().is_none_or(|summary| summary.kind != kind) {
            entities.push(EntityAnalytics {
                kind: kind.clone(),
                total: 0,
                statuses: Vec::new(),
            });
        }
        let summary = entities
            .last_mut()
            .ok_or_else(|| anyhow!("Castle could not assemble entity analytics"))?;
        summary.total += count;
        if !status.is_empty() {
            summary.statuses.push(CountBucket {
                label: status,
                count,
            });
        }
    }

    Ok(KnowledgeOverview {
        generation: manifest.generation.clone(),
        source_fingerprint: manifest.source_fingerprint.clone(),
        notes,
        links,
        chunks,
        entities,
    })
}

fn validate_search_request(request: &SearchRequest) -> Result<()> {
    let query = request.query.trim();
    ensure!(!query.is_empty(), "Castle search query cannot be empty");
    ensure!(
        query.chars().count() <= MAXIMUM_QUERY_CHARACTERS,
        "Castle search query is too long"
    );
    ensure!(
        request.attached_note_ids.len() <= 20,
        "Castle search has too many attached notes"
    );
    for note_id in &request.attached_note_ids {
        validate_identifier(note_id, "attached note ID")?;
    }
    if let Some(note_id) = &request.current_note_id {
        validate_identifier(note_id, "current note ID")?;
    }
    if let Some(value) = request.filters.person_id.as_deref() {
        validate_identifier(value, "person filter")?;
    }
    for value in [
        request.filters.section.as_deref(),
        request.filters.record_type.as_deref(),
        request.filters.tag.as_deref(),
        request.filters.status.as_deref(),
        request.filters.modified_from.as_deref(),
        request.filters.modified_to.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        ensure!(
            !value.is_empty() && value.len() <= 512 && !value.contains('\0'),
            "Castle rejected an invalid search filter"
        );
    }
    bounded_limit(
        request.limit,
        DEFAULT_SEARCH_RESULTS,
        MAXIMUM_SEARCH_RESULTS,
    )?;
    Ok(())
}

fn validate_identifier(value: &str, label: &str) -> Result<()> {
    ensure!(
        !value.is_empty()
            && value.len() <= 512
            && !value.contains('\0')
            && !value.starts_with('/')
            && !value.contains(".."),
        "Castle rejected an invalid {label}"
    );
    Ok(())
}

fn bounded_limit(requested: Option<usize>, default: usize, maximum: usize) -> Result<usize> {
    let value = requested.unwrap_or(default);
    ensure!(
        (1..=maximum).contains(&value),
        "Castle query result limit is invalid"
    );
    Ok(value)
}

#[derive(Default)]
struct ReferenceFilterSets {
    person_notes: Option<HashSet<String>>,
}

async fn load_reference_filters(
    connection: &Connection,
    filters: &SearchFilters,
) -> Result<ReferenceFilterSets> {
    Ok(ReferenceFilterSets {
        person_notes: load_reference_notes(connection, "person", filters.person_id.as_deref())
            .await?,
    })
}

async fn load_reference_notes(
    connection: &Connection,
    kind: &str,
    reference_id: Option<&str>,
) -> Result<Option<HashSet<String>>> {
    let Some(reference_id) = reference_id else {
        return Ok(None);
    };
    let mut rows = connection
        .query(
            "SELECT note_id FROM note_entity_references
             WHERE reference_kind = ?1 AND reference_id = ?2",
            (kind, reference_id),
        )
        .await?;
    let mut note_ids = HashSet::new();
    while let Some(row) = rows.next().await? {
        note_ids.insert(row.get(0)?);
    }
    Ok(Some(note_ids))
}

async fn load_graph_neighbors(
    connection: &Connection,
    request: &SearchRequest,
) -> Result<HashSet<String>> {
    let mut seeds = request
        .attached_note_ids
        .iter()
        .cloned()
        .collect::<HashSet<_>>();
    seeds.extend(request.current_note_id.iter().cloned());
    if seeds.is_empty() {
        return Ok(HashSet::new());
    }
    let mut rows = connection
        .query("SELECT source_note_id, target_note_id FROM note_links", ())
        .await?;
    let mut neighbors = HashSet::new();
    while let Some(row) = rows.next().await? {
        let source: String = row.get(0)?;
        let target: String = row.get(1)?;
        if seeds.contains(&source) && !seeds.contains(&target) {
            neighbors.insert(target);
        } else if seeds.contains(&target) && !seeds.contains(&source) {
            neighbors.insert(source);
        }
    }
    Ok(neighbors)
}

fn passes_filters(
    candidate: &Document,
    filters: &SearchFilters,
    references: &ReferenceFilterSets,
) -> bool {
    filters
        .section
        .as_deref()
        .is_none_or(|value| candidate.section == value)
        && filters
            .record_type
            .as_deref()
            .is_none_or(|value| candidate.record_type.as_deref() == Some(value))
        && filters
            .status
            .as_deref()
            .is_none_or(|value| candidate.status == value)
        && filters.tag.as_deref().is_none_or(|value| {
            let expected = normalize_search_text(value);
            candidate.tags.split_whitespace().any(|tag| tag == expected)
        })
        && filters
            .modified_from
            .as_deref()
            .is_none_or(|value| candidate.modified_at.as_str() >= value)
        && filters
            .modified_to
            .as_deref()
            .is_none_or(|value| candidate.modified_at.as_str() <= value)
        && references
            .person_notes
            .as_ref()
            .is_none_or(|notes| notes.contains(&candidate.note_id))
}

fn entity_matches(value: &JsonValue, request: &EntityQuery) -> bool {
    request
        .status
        .as_deref()
        .is_none_or(|expected| value.get("status").and_then(JsonValue::as_str) == Some(expected))
        && request.person_id.as_deref().is_none_or(|expected| {
            value
                .get("people")
                .and_then(JsonValue::as_array)
                .is_some_and(|people| {
                    people.iter().any(|person| {
                        person.get("noteId").and_then(JsonValue::as_str) == Some(expected)
                    })
                })
        })
        && request
            .date_from
            .as_deref()
            .is_none_or(|expected| entity_date(value).is_some_and(|date| date >= expected))
        && request
            .date_to
            .as_deref()
            .is_none_or(|expected| entity_date(value).is_some_and(|date| date <= expected))
        && request.relation.as_deref().is_none_or(|expected| {
            value.get("relation").and_then(JsonValue::as_str) == Some(expected)
        })
        && request.alignment.as_deref().is_none_or(|expected| {
            value
                .get("alignments")
                .and_then(JsonValue::as_array)
                .is_some_and(|values| values.iter().any(|value| value.as_str() == Some(expected)))
        })
        && request.known_from.as_deref().is_none_or(|expected| {
            value
                .get("knownFrom")
                .and_then(JsonValue::as_array)
                .is_some_and(|values| {
                    values.iter().any(|value| {
                        value.as_str().is_some_and(|value| {
                            value == expected
                                || value
                                    .strip_prefix(expected)
                                    .is_some_and(|suffix| suffix.starts_with('/'))
                        })
                    })
                })
        })
}

fn entity_date(value: &JsonValue) -> Option<&str> {
    ["targetDate", "startDate", "date", "startedAt"]
        .into_iter()
        .find_map(|key| value.get(key).and_then(JsonValue::as_str))
}

fn truncate_utf8(value: &str, maximum_bytes: usize) -> (String, bool) {
    if value.len() <= maximum_bytes {
        return (value.to_owned(), false);
    }
    let mut boundary = maximum_bytes;
    while !value.is_char_boundary(boundary) {
        boundary -= 1;
    }
    (value[..boundary].to_owned(), true)
}

async fn scalar_string(
    connection: &Connection,
    sql: &str,
    parameters: impl turso::IntoParams,
) -> Result<String> {
    let mut rows = connection.query(sql, parameters).await?;
    let row = rows
        .next()
        .await?
        .ok_or_else(|| anyhow!("Castle index query returned no rows: {sql}"))?;
    Ok(row.get(0)?)
}

async fn scalar_count(connection: &Connection, sql: &str) -> Result<u64> {
    let mut rows = connection.query(sql, ()).await?;
    let row = rows
        .next()
        .await?
        .ok_or_else(|| anyhow!("Castle index analytics returned no row: {sql}"))?;
    unsigned_count(row.get::<i64>(0)?, "aggregate count")
}

fn unsigned_count(value: i64, label: &str) -> Result<u64> {
    u64::try_from(value).with_context(|| format!("Castle index returned an invalid {label}"))
}

fn utf8_path(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| anyhow!("Castle requires a UTF-8 index path"))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use castle_core::{CompileOptions, build_index_projection, compile_library};

    use super::*;
    use crate::{IndexPublisherOptions, create_library_key};

    fn fixture() -> (tempfile::TempDir, TursoKnowledgeIndex) {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("library");
        fs::create_dir_all(library.join("notes")).unwrap();
        fs::write(
            library.join("notes/warsaw.md"),
            "---\naliases: [Stolica]\ntags: [Polska]\n---\n# Warszawa\n\n## Historia\n\nZażółć gęślą jaźń w Warszawie.\n",
        )
        .unwrap();
        fs::write(
            library.join("notes/related.md"),
            "# Related\n\nSee [[notes/warsaw]].\n",
        )
        .unwrap();
        let compilation = compile_library(&CompileOptions::new(&library, root.path())).unwrap();
        let projection = build_index_projection(&compilation);
        let publisher = IndexPublisher::new(IndexPublisherOptions {
            indexes_root: root.path().join("indexes"),
            library_key: create_library_key(&library).unwrap(),
        })
        .unwrap();
        publisher.publish(&projection).unwrap();
        let index = TursoKnowledgeIndex::open(&publisher).unwrap();
        (root, index)
    }

    #[test]
    fn streamed_passages_match_cached_search_for_code_and_title_only_notes() -> Result<()> {
        let root = tempfile::tempdir()?;
        let library = root.path().join("library");
        fs::create_dir_all(library.join("notes"))?;
        fs::write(
            library.join("notes/code.md"),
            "# Snippet\n\n```rust\nlet unicodé_marker = 7;\n```\n",
        )?;
        fs::write(library.join("notes/empty.md"), "# Alone\n")?;
        let mut projection = build_index_projection(&compile_library(&CompileOptions::new(
            &library,
            root.path(),
        ))?);
        for note in &mut projection.notes {
            let note = Arc::make_mut(note);
            // Model a compiler search document that omits syntax or code.
            note.search_text = note.title.clone();
        }
        let publisher = IndexPublisher::new(IndexPublisherOptions {
            indexes_root: root.path().join("indexes"),
            library_key: create_library_key(&library)?,
        })?;
        publisher.publish(&projection)?;
        let cached = TursoKnowledgeIndex::open(&publisher)?;
        cached.prepare_search(None)?;
        let streamed = TursoKnowledgeIndex::open(&publisher)?;
        let cache =
            streamed.run(async |connection| SearchCache::load(connection, None, 0).await)?;
        streamed.documents.set(cache).unwrap();
        let request = |text: &str| SearchRequest {
            query: text.into(),
            ..Default::default()
        };
        for term in ["unicode_marker", "alone", "snippet unicode_marker"] {
            let actual = streamed.search(request(term))?;
            assert_eq!(actual.results.len(), 1);
            assert_eq!(
                serde_json::to_value(&actual)?,
                serde_json::to_value(cached.search(request(term))?)?
            );
        }
        assert!(
            cached
                .search_in(request("unicode_marker"), SearchScope::AllNotes)?
                .results
                .is_empty()
        );
        assert_eq!(cached.knowledge_overview()?.chunks, 1);
        Ok(())
    }

    #[cfg(target_vendor = "apple")]
    #[test]
    fn indexed_search_works_from_a_small_dispatch_stack() {
        let (_root, index) = fixture();
        std::thread::Builder::new()
            .stack_size(512 * 1024)
            .spawn(move || {
                for query in ["Warszawa", "zazolc gesla"] {
                    let response = index
                        .search(SearchRequest {
                            query: query.to_owned(),
                            ..SearchRequest::default()
                        })
                        .unwrap();
                    assert_eq!(response.results[0].note_id, "notes/warsaw");
                }
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn document_matches_choose_one_passage_and_preserve_original_source_lines() -> Result<()> {
        let root = tempfile::tempdir()?;
        let library = root.path().join("library");
        fs::create_dir_all(library.join("notes"))?;
        let source = "---\ntags: [places, travel]\n---\n# Itinerary\n\n## Spring\n\nCobalt river.\n\n## Winter\n\nSilver key.\n";
        fs::write(
            library.join("notes/northern_route.md"),
            source.replace('\n', "\r\n"),
        )?;
        let options = CompileOptions::new(&library, root.path());
        let projection = build_index_projection(&compile_library(&options)?);
        let publisher = IndexPublisher::new(IndexPublisherOptions {
            indexes_root: root.path().join("indexes"),
            library_key: create_library_key(&library)?,
        })?;
        publisher.publish(&projection)?;
        let index = TursoKnowledgeIndex::open(&publisher)?;
        let request = |text: &str| SearchRequest {
            query: text.into(),
            ..Default::default()
        };
        for word in ["northern_route", "cobalt silver", "itinerary"] {
            let hits = index
                .search_in(request(word), SearchScope::AllNotes)?
                .results;
            assert_eq!(hits.len(), 1, "{word}");
            assert_eq!(hits[0].note_id, "notes/northern_route");
            assert_eq!(hits[0].start_line, 8);
        }
        assert_eq!(index.search(request("itinerary"))?.results.len(), 2);
        assert_eq!(index.search(request("cobalt silver"))?.results.len(), 1);
        assert!(
            index
                .search_in(request("missing"), SearchScope::AllNotes)?
                .results
                .is_empty()
        );
        for (word, line) in [("cobalt", 8), ("silver", 12)] {
            let hits = index.search(request(word))?.results;
            assert_eq!(hits.len(), 1);
            assert_eq!((hits[0].start_line, hits[0].end_line), (line, line));
            let context = index.read_note(NoteContextRequest {
                note_id: hits[0].note_id.clone(),
                start_line: Some(line),
                end_line: Some(line),
                max_bytes: None,
            })?;
            assert_eq!(context.markdown, source.lines().nth(line - 1).unwrap());
        }
        Ok(())
    }

    #[test]
    fn searches_multilingual_chunks_with_source_lines() {
        let (_root, index) = fixture();
        let response = index
            .search(SearchRequest {
                query: "zazolc gesla".to_owned(),
                ..SearchRequest::default()
            })
            .unwrap();

        assert_eq!(response.results[0].note_id, "notes/warsaw");
        assert!(response.results[0].start_line > 0);
        assert!(!response.results[0].source_revision.is_empty());
    }

    #[test]
    fn reads_bounded_context_and_related_notes() {
        let (_root, index) = fixture();
        let context = index
            .read_note(NoteContextRequest {
                note_id: "notes/warsaw".to_owned(),
                start_line: None,
                end_line: None,
                max_bytes: Some(20),
            })
            .unwrap();
        assert!(context.truncated);
        assert!(context.markdown.len() <= 20);

        let related = index
            .related_notes(RelatedNotesRequest {
                note_id: "notes/warsaw".to_owned(),
                limit: None,
            })
            .unwrap();
        assert!(
            related
                .results
                .iter()
                .any(|result| result.note_id == "notes/related")
        );
    }

    #[test]
    fn applies_person_filters_from_normalized_references() {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("library/notes");
        fs::create_dir_all(&library).unwrap();
        for name in ["project", "task", "person", "other"] {
            fs::write(
                library.join(format!("{name}.md")),
                format!("# {name}\n\nShared searchable material.\n"),
            )
            .unwrap();
        }
        let compilation = compile_library(&CompileOptions::new(
            root.path().join("library"),
            root.path(),
        ))
        .unwrap();
        let mut projection = build_index_projection(&compilation);
        projection.domain.tasks = vec![
            serde_json::from_value(serde_json::json!({
                "id": "task_alpha",
                "noteId": "notes/task",
                "route": "/note/notes/task",
                "title": "Task alpha",
                "description": "Task",
                "status": "todo",
                "targetDate": "2026-08-02",
                "targetTime": "",
                "estimateMinutes": 0,
                "createdAt": "",
                "completedAt": "",
                "sortOrder": 1000,
                "modifiedAt": "2026-08-02T00:00:00Z",
                "tags": [],
                "people": [{
                    "noteId": "notes/person",
                    "name": "Person",
                    "route": "/note/notes/person",
                    "avatarUrl": ""
                }],
                "subtasks": []
            }))
            .unwrap(),
        ];
        projection.domain.relationship_graph = serde_json::json!({
            "nodes": [{
                "id": "person:notes/person",
                "noteId": "notes/person",
                "type": "person",
                "status": "active"
            }],
            "edges": []
        });
        projection.domain.entities = vec![
            castle_core::IndexEntity {
                kind: castle_core::IndexEntityKind::Task,
                entity_id: "task_alpha".to_owned(),
                note_id: Some("notes/task".to_owned()),
                ordinal: 0,
                status: "todo".to_owned(),
                entity_date: "2026-08-02".to_owned(),
                person_note_ids: vec!["notes/person".to_owned()],
                payload: serde_json::to_value(&projection.domain.tasks[0]).unwrap(),
            },
            castle_core::IndexEntity {
                kind: castle_core::IndexEntityKind::Person,
                entity_id: "notes/person".to_owned(),
                note_id: Some("notes/person".to_owned()),
                ordinal: 0,
                status: "active".to_owned(),
                entity_date: String::new(),
                person_note_ids: vec!["notes/person".to_owned()],
                payload: projection.domain.relationship_graph["nodes"][0].clone(),
            },
        ];
        let publisher = IndexPublisher::new(IndexPublisherOptions {
            indexes_root: root.path().join("indexes"),
            library_key: create_library_key(root.path().join("library").as_path()).unwrap(),
        })
        .unwrap();
        publisher.publish(&projection).unwrap();
        let index = TursoKnowledgeIndex::open(&publisher).unwrap();

        let person = index
            .search(SearchRequest {
                query: "shared".to_owned(),
                filters: SearchFilters {
                    person_id: Some("notes/person".to_owned()),
                    ..SearchFilters::default()
                },
                ..SearchRequest::default()
            })
            .unwrap();
        assert_eq!(
            person
                .results
                .iter()
                .map(|result| result.note_id.as_str())
                .collect::<HashSet<_>>(),
            HashSet::from(["notes/person", "notes/task"])
        );
    }

    #[test]
    fn applies_a_bounded_graph_neighbor_boost() {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("library/notes");
        fs::create_dir_all(&library).unwrap();
        fs::write(
            library.join("context.md"),
            "# Context\n\nSee [[notes/neighbor]].\n",
        )
        .unwrap();
        fs::write(
            library.join("neighbor.md"),
            "# Candidate one\n\nShared material.\n",
        )
        .unwrap();
        fs::write(
            library.join("unlinked.md"),
            "# Candidate two\n\nShared material.\n",
        )
        .unwrap();
        let compilation = compile_library(&CompileOptions::new(
            root.path().join("library"),
            root.path(),
        ))
        .unwrap();
        let projection = build_index_projection(&compilation);
        assert!(projection.links.iter().any(|link| {
            link.source_note_id == "notes/context" && link.target_note_id == "notes/neighbor"
        }));
        let publisher = IndexPublisher::new(IndexPublisherOptions {
            indexes_root: root.path().join("indexes"),
            library_key: create_library_key(root.path().join("library").as_path()).unwrap(),
        })
        .unwrap();
        publisher.publish(&projection).unwrap();
        let index = TursoKnowledgeIndex::open(&publisher).unwrap();

        let response = index
            .search(SearchRequest {
                query: "shared".to_owned(),
                current_note_id: Some("notes/context".to_owned()),
                ..SearchRequest::default()
            })
            .unwrap();
        let neighbor = response
            .results
            .iter()
            .find(|result| result.note_id == "notes/neighbor")
            .unwrap();
        assert_eq!(neighbor.structured_score, 40.0);
        assert!(
            neighbor
                .explanation_codes
                .contains(&"graph_neighbor".to_owned())
        );
    }

    #[test]
    fn computes_typed_cross_domain_analytics_with_sql_aggregates() {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("library/notes");
        fs::create_dir_all(&library).unwrap();
        fs::write(library.join("one.md"), "# One\n\nAlpha beta gamma.\n").unwrap();
        let compilation = compile_library(&CompileOptions::new(
            root.path().join("library"),
            root.path(),
        ))
        .unwrap();
        let mut projection = build_index_projection(&compilation);
        projection.domain.entities = vec![
            castle_core::IndexEntity {
                kind: castle_core::IndexEntityKind::Task,
                entity_id: "task_one".to_owned(),
                note_id: Some("notes/one".to_owned()),
                ordinal: 0,
                status: "todo".to_owned(),
                entity_date: String::new(),
                person_note_ids: Vec::new(),
                payload: serde_json::json!({ "id": "task_one", "status": "todo" }),
            },
            castle_core::IndexEntity {
                kind: castle_core::IndexEntityKind::Task,
                entity_id: "task_two".to_owned(),
                note_id: None,
                ordinal: 1,
                status: "done".to_owned(),
                entity_date: String::new(),
                person_note_ids: Vec::new(),
                payload: serde_json::json!({ "id": "task_two", "status": "done" }),
            },
        ];
        let publisher = IndexPublisher::new(IndexPublisherOptions {
            indexes_root: root.path().join("indexes"),
            library_key: create_library_key(root.path().join("library").as_path()).unwrap(),
        })
        .unwrap();
        publisher.publish(&projection).unwrap();
        let overview = TursoKnowledgeIndex::open(&publisher)
            .unwrap()
            .knowledge_overview()
            .unwrap();

        assert_eq!(overview.notes.total, 1);
        assert!(overview.chunks > 0);
        assert_eq!(
            overview.entities,
            vec![EntityAnalytics {
                kind: "task".to_owned(),
                total: 2,
                statuses: vec![
                    CountBucket {
                        label: "done".to_owned(),
                        count: 1,
                    },
                    CountBucket {
                        label: "todo".to_owned(),
                        count: 1,
                    },
                ],
            },]
        );
    }
}
