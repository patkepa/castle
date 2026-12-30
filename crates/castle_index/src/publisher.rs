use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use castle_core::{IndexLink, IndexNote, IndexProjection};
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use turso::{Builder, Connection, params};

use crate::{
    blocks::{self, Document},
    chunking::CHUNKING_VERSION,
    schema::{INDEX_SCHEMA, INDEX_SCHEMA_VERSION},
};

const MANIFEST_SCHEMA_VERSION: u32 = 3;
const RETAINED_GENERATIONS: usize = 2;

#[derive(Debug, Clone)]
pub struct IndexPublisherOptions {
    pub indexes_root: PathBuf,
    pub library_key: String,
}

#[derive(Debug, Clone)]
pub struct IndexPublisher {
    options: IndexPublisherOptions,
    publication_lock: Arc<Mutex<()>>,
    resolution_cache: Arc<Mutex<Option<ResolvedIndex>>>,
    note_cache: Arc<Mutex<HashMap<String, CachedDigest>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CurrentIndexManifest {
    pub manifest_schema_version: u32,
    pub index_schema_version: u32,
    pub generation: String,
    pub database_file: String,
    pub source_fingerprint: String,
    pub published_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishResult {
    pub manifest: CurrentIndexManifest,
    pub database_path: PathBuf,
    pub database_bytes: u64,
    pub build_milliseconds: u128,
    pub note_count: usize,
    pub link_count: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexStatus {
    pub state: &'static str,
    pub manifest: Option<CurrentIndexManifest>,
    pub database_path: Option<PathBuf>,
    pub recovered_manifest: bool,
    pub message: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ResolvedIndex {
    pub manifest: CurrentIndexManifest,
    pub database_path: PathBuf,
    pub recovered_manifest: bool,
}

pub fn create_library_key(library_root: &Path) -> Result<String> {
    let canonical = library_root.canonicalize().with_context(|| {
        format!(
            "Castle could not resolve library root {}",
            library_root.display()
        )
    })?;
    let digest = Sha256::digest(canonical.to_string_lossy().as_bytes());
    Ok(format!("{:x}", digest)[..24].to_owned())
}

impl IndexPublisher {
    pub fn new(options: IndexPublisherOptions) -> Result<Self> {
        ensure!(
            !options.library_key.is_empty()
                && options
                    .library_key
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '_'),
            "Castle index library key must contain only ASCII letters, numbers, or underscores"
        );
        Ok(Self {
            options,
            publication_lock: Arc::new(Mutex::new(())),
            resolution_cache: Arc::new(Mutex::new(None)),
            note_cache: Arc::default(),
        })
    }

    pub fn library_directory(&self) -> PathBuf {
        self.options.indexes_root.join(&self.options.library_key)
    }

    pub fn publish(&self, projection: &IndexProjection) -> Result<PublishResult> {
        ensure!(
            projection.schema_version == castle_core::INDEX_PROJECTION_SCHEMA_VERSION,
            "Castle index projection schema is incompatible"
        );
        let _publication_guard = self
            .publication_lock
            .lock()
            .map_err(|_| anyhow!("Castle index publication lock was poisoned"))?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .context("Castle could not start the index publisher runtime")?;
        runtime.block_on(self.publish_async(projection))
    }

    pub fn status(&self) -> Result<IndexStatus> {
        let directory = self.library_directory();
        if !directory.is_dir() {
            return Ok(IndexStatus {
                state: "unavailable",
                manifest: None,
                database_path: None,
                recovered_manifest: false,
                message: Some("No Castle index has been published yet".to_owned()),
            });
        }
        match self.resolve_current_manifest() {
            Ok((manifest, database_path, recovered_manifest)) => {
                self.cache_resolution(ResolvedIndex {
                    manifest: manifest.clone(),
                    database_path: database_path.clone(),
                    recovered_manifest,
                })?;
                Ok(IndexStatus {
                    state: "ready",
                    manifest: Some(manifest),
                    database_path: Some(database_path),
                    recovered_manifest,
                    message: None,
                })
            }
            Err(reason) => {
                self.cache_resolution_clear()?;
                Ok(IndexStatus {
                    state: "unavailable",
                    manifest: None,
                    database_path: None,
                    recovered_manifest: false,
                    message: Some(format!("{reason:#}")),
                })
            }
        }
    }

    pub fn verify_current(&self) -> Result<CurrentIndexManifest> {
        let resolved = self.resolve_current_verified()?;
        Ok(resolved.manifest)
    }

    pub fn resolve_current(&self) -> Result<ResolvedIndex> {
        if let Some(resolved) = self.cached_current()? {
            return Ok(resolved);
        }
        self.resolve_current_verified()
    }

    /// Skip checking the contents of a known generation we are about to replace.
    /// Reuse, startup and manifest recovery still go through full verification.
    pub fn needs_publication(&self, source_fingerprint: &str) -> Result<bool> {
        if self
            .cached_current()?
            .is_some_and(|cached| cached.manifest.source_fingerprint != source_fingerprint)
        {
            return Ok(true);
        }
        Ok(self
            .status()?
            .manifest
            .is_none_or(|manifest| manifest.source_fingerprint != source_fingerprint))
    }

    fn cached_current(&self) -> Result<Option<ResolvedIndex>> {
        let manifest_path = self.library_directory().join("current.json");
        let declared = fs::read(&manifest_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<CurrentIndexManifest>(&bytes).ok());
        if let Some(declared) = declared {
            let cache = self
                .resolution_cache
                .lock()
                .map_err(|_| anyhow!("Castle index resolution cache was poisoned"))?;
            if let Some(cached) = cache.as_ref()
                && cached.manifest == declared
                && cached.database_path.is_file()
            {
                return Ok(Some(cached.clone()));
            }
        }
        Ok(None)
    }

    fn resolve_current_verified(&self) -> Result<ResolvedIndex> {
        let (manifest, database_path, recovered_manifest) = self.resolve_current_manifest()?;
        let resolved = ResolvedIndex {
            manifest,
            database_path,
            recovered_manifest,
        };
        self.cache_resolution(resolved.clone())?;
        Ok(resolved)
    }

    fn cache_resolution(&self, resolved: ResolvedIndex) -> Result<()> {
        *self
            .resolution_cache
            .lock()
            .map_err(|_| anyhow!("Castle index resolution cache was poisoned"))? = Some(resolved);
        Ok(())
    }

    fn cache_resolution_clear(&self) -> Result<()> {
        *self
            .resolution_cache
            .lock()
            .map_err(|_| anyhow!("Castle index resolution cache was poisoned"))? = None;
        Ok(())
    }

    fn resolve_current_manifest(&self) -> Result<(CurrentIndexManifest, PathBuf, bool)> {
        let directory = self.library_directory();
        let manifest_path = directory.join("current.json");
        if let Ok(bytes) = fs::read(&manifest_path)
            && let Ok(manifest) = serde_json::from_slice::<CurrentIndexManifest>(&bytes)
            && let Ok(database_path) = self.verify_manifest(&manifest)
        {
            return Ok((manifest, database_path, false));
        }

        for database_path in generation_files_newest_first(&directory)? {
            if let Ok(manifest) = verify_generation(&database_path, None) {
                atomic_write_json(&manifest_path, &manifest)?;
                return Ok((manifest, database_path, true));
            }
        }
        bail!("Castle could not find a verified compatible index generation")
    }

    fn verify_manifest(&self, manifest: &CurrentIndexManifest) -> Result<PathBuf> {
        ensure!(
            manifest.manifest_schema_version == MANIFEST_SCHEMA_VERSION,
            "Castle index manifest schema is incompatible"
        );
        ensure!(
            manifest.index_schema_version == INDEX_SCHEMA_VERSION,
            "Castle index schema is incompatible"
        );
        ensure!(
            manifest.database_file == format!("index_{}.db", manifest.generation),
            "Castle index manifest contains an invalid database file"
        );
        let database_path = self.library_directory().join(&manifest.database_file);
        let verified = verify_generation(&database_path, Some(&manifest.source_fingerprint))?;
        ensure!(
            verified == *manifest,
            "Castle index manifest metadata mismatch"
        );
        Ok(database_path)
    }

    async fn publish_async(&self, projection: &IndexProjection) -> Result<PublishResult> {
        let started = std::time::Instant::now();
        let directory = self.library_directory();
        create_private_directory(&directory)?;
        let digests = note_digests(
            projection,
            &mut *self
                .note_cache
                .lock()
                .map_err(|_| anyhow!("The note digest cache is unavailable"))?,
        )?;
        // Only copy an already verified immutable generation. Retry staging
        // from scratch for bulk changes, missing files or an unusable base.
        let staged = if let Some(base) = self.cached_current()? {
            stage_generation(&directory, projection, &digests, Some(&base))
                .await
                .ok()
        } else {
            None
        };
        let (temporary, manifest) = match staged {
            Some(staged) => staged,
            None => stage_generation(&directory, projection, &digests, None).await?,
        };
        let final_path = directory.join(&manifest.database_file);
        fs::rename(&temporary.database_path, &final_path).with_context(|| {
            format!(
                "Castle could not publish index generation {}",
                final_path.display()
            )
        })?;
        harden_database_files(&final_path)?;

        atomic_write_json(&directory.join("current.json"), &manifest)?;
        self.cache_resolution(ResolvedIndex {
            manifest: manifest.clone(),
            database_path: final_path.clone(),
            recovered_manifest: false,
        })?;
        prune_generations(&directory, &manifest.database_file)?;
        let database_bytes = fs::metadata(&final_path)?.len();

        Ok(PublishResult {
            manifest,
            database_path: final_path,
            database_bytes,
            build_milliseconds: started.elapsed().as_millis().max(1),
            note_count: projection.notes.len(),
            link_count: projection.links.len(),
        })
    }
}

async fn stage_generation(
    directory: &Path,
    projection: &IndexProjection,
    digests: &HashMap<&str, String>,
    base: Option<&ResolvedIndex>,
) -> Result<(TemporaryGeneration, CurrentIndexManifest)> {
    let generation = create_generation(&projection.source_fingerprint)?;
    let temporary_path = directory.join(format!(".index_{generation}.building.db"));
    let final_path = directory.join(format!("index_{generation}.db"));
    ensure!(
        !temporary_path.exists() && !final_path.exists(),
        "Castle index generation already exists"
    );

    let temporary = TemporaryGeneration::new(temporary_path.clone());
    if let Some(base) = base {
        fs::copy(&base.database_path, &temporary_path)?;
    }
    let database_path_text = utf8_path(&temporary_path)?;
    let database = Builder::new_local(database_path_text)
        .build()
        .await
        .context("Castle could not create a Turso index generation")?;
    let mut connection = database
        .connect()
        .context("Castle could not connect to a Turso index generation")?;
    let changed = if let Some(base) = base {
        connection.execute("PRAGMA foreign_keys = ON", ()).await?;
        ensure!(
            metadata_string(&connection, "generation").await? == base.manifest.generation
                && metadata_u32(&connection, "schema_version").await? == INDEX_SCHEMA_VERSION,
            "Castle index base changed during publication"
        );
        Some(changed_notes(&connection, digests).await?)
    } else {
        connection
            .execute_batch(INDEX_SCHEMA)
            .await
            .context("Castle could not initialize the index schema")?;
        None
    };
    import_projection(
        &mut connection,
        projection,
        &generation,
        digests,
        changed.as_ref(),
    )
    .await?;
    checkpoint(&connection).await?;
    drop(connection);
    drop(database);
    harden_database_files(&temporary_path)?;
    ensure_sidecars_empty(&temporary_path)?;

    let temporary_manifest = verify_generation_async(
        &temporary_path,
        Some(projection.source_fingerprint.as_str()),
    )
    .await?;
    ensure!(
        temporary_manifest.generation == generation,
        "Castle verified the wrong index generation"
    );
    Ok((temporary, temporary_manifest))
}

// A source revision alone misses changes in resolved wiki links, metadata
// and generated text. Include the complete projection and outgoing edges.
#[derive(Debug)]
struct CachedDigest {
    note: std::sync::Weak<IndexNote>,
    links: Vec<IndexLink>,
    digest: String,
}

fn note_digests<'a>(
    projection: &'a IndexProjection,
    cache: &mut HashMap<String, CachedDigest>,
) -> Result<HashMap<&'a str, String>> {
    let mut previous = std::mem::take(cache);
    let mut links = HashMap::<_, Vec<_>>::new();
    for link in &projection.links {
        links
            .entry(link.source_note_id.as_str())
            .or_default()
            .push(link);
    }
    let mut bytes = Vec::new();
    let mut digests = HashMap::with_capacity(projection.notes.len());
    for note in &projection.notes {
        let outgoing = links.get(note.note_id.as_str());
        let cached = if let Some(old) = previous.remove(&note.note_id)
            && old.note.as_ptr() == Arc::as_ptr(note)
            && old.links.iter().eq(outgoing.into_iter().flatten().copied())
        {
            old
        } else {
            bytes.clear();
            serde_json::to_writer(&mut bytes, &(note, outgoing))?;
            CachedDigest {
                note: Arc::downgrade(note),
                links: outgoing.into_iter().flatten().copied().cloned().collect(),
                digest: format!("{:x}", Sha256::digest(&bytes)),
            }
        };
        digests.insert(note.note_id.as_str(), cached.digest.clone());
        cache.insert(note.note_id.clone(), cached);
    }
    ensure!(
        digests.len() == projection.notes.len(),
        "Duplicate note in index projection"
    );
    ensure!(
        links.keys().all(|id| digests.contains_key(id)),
        "Missing source for index link"
    );
    Ok(digests)
}

#[derive(Default)]
struct Changes {
    notes: HashSet<String>,
    blocks: HashSet<i64>,
    membership: HashMap<String, i64>,
}

async fn changed_notes(
    connection: &Connection,
    digests: &HashMap<&str, String>,
) -> Result<Changes> {
    let mut unseen = digests.keys().copied().collect::<HashSet<_>>();
    let mut changes = Changes::default();
    let mut previous = Vec::with_capacity(digests.len());
    let mut rows = connection
        .query("SELECT note_id, projection_digest, block_id FROM notes", ())
        .await?;
    while let Some(row) = rows.next().await? {
        let id = row.get::<String>(0)?;
        let block = row.get::<i64>(2)?;
        unseen.remove(id.as_str());
        if digests.get(id.as_str()) != Some(&row.get::<String>(1)?) {
            changes.blocks.insert(block);
            changes.notes.insert(id.clone());
        }
        previous.push((id, block));
    }
    // Repack the affected blocks, but preserve the catalog rows and
    // incident links of unchanged neighbors.
    changes.membership = previous
        .into_iter()
        .filter(|(id, block)| changes.blocks.contains(block) && digests.contains_key(id.as_str()))
        .collect();
    changes.notes.extend(unseen.into_iter().map(str::to_owned));
    ensure!(
        changes.membership.len() <= digests.len().div_ceil(2).max(blocks::MAX_NOTES)
            && changes.notes.len() <= digests.len().div_ceil(2),
        "bulk index change"
    );
    Ok(changes)
}

async fn import_projection(
    connection: &mut Connection,
    projection: &IndexProjection,
    generation: &str,
    digests: &HashMap<&str, String>,
    changes: Option<&Changes>,
) -> Result<()> {
    let mut domain_digest = Sha256::new();
    serde_json::to_writer(
        &mut domain_digest,
        &(
            &projection.domain.entities,
            &projection.domain.relationship_graph,
        ),
    )?;
    let domain_digest = format!("{:x}", domain_digest.finalize());
    let changed = changes.map(|changes| &changes.notes);
    let refresh_domain =
        changed.is_none() || metadata_string(connection, "domain_digest").await? != domain_digest;
    let transaction = connection
        .transaction()
        .await
        .context("Castle could not start the index import transaction")?;
    if let Some(changes) = changes {
        transaction
            .execute("DELETE FROM index_metadata", ())
            .await?;
        if refresh_domain {
            transaction
                .execute("DELETE FROM domain_entities", ())
                .await?;
            transaction
                .execute("DELETE FROM domain_documents", ())
                .await?;
            transaction
                .execute("DELETE FROM note_entity_references", ())
                .await?;
        }
        // Remove all changed paths first to allow renames and swaps.
        let mut delete = transaction
            .prepare("DELETE FROM notes WHERE note_id = ?1")
            .await?;
        for id in &changes.notes {
            delete.execute([id.as_str()]).await?;
        }
    }
    let metadata = [
        ("schema_version", INDEX_SCHEMA_VERSION.to_string()),
        ("domain_digest", domain_digest),
        (
            "projection_schema_version",
            projection.schema_version.to_string(),
        ),
        ("generation", generation.to_owned()),
        ("generated_at", projection.generated_at.clone()),
        (
            "published_at",
            Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
        ),
        ("source_fingerprint", projection.source_fingerprint.clone()),
        ("note_count", projection.notes.len().to_string()),
        ("link_count", projection.links.len().to_string()),
        ("chunking_version", CHUNKING_VERSION.to_string()),
        ("lexical_index_version", "castle_scan_v2".to_owned()),
    ];
    let mut insert_metadata = transaction
        .prepare("INSERT INTO index_metadata (key, value) VALUES (?1, ?2)")
        .await?;
    for (key, value) in metadata {
        insert_metadata.execute((key, value)).await?;
    }
    drop(insert_metadata);

    import_notes(&transaction, projection, digests, changes).await?;

    let mut insert_link = transaction
        .prepare(
            "INSERT INTO note_links
             (source_note_id, target_note_id, kind, source_line)
             VALUES (?1, ?2, ?3, ?4)",
        )
        .await?;
    for link in &projection.links {
        if changed.is_some_and(|ids| {
            !ids.contains(&link.source_note_id) && !ids.contains(&link.target_note_id)
        }) {
            continue;
        }
        insert_link
            .execute(params![
                link.source_note_id.clone(),
                link.target_note_id.clone(),
                link.kind.as_str(),
                link.source_line.map(|line| line as i64),
            ])
            .await?;
    }
    drop(insert_link);

    if refresh_domain {
        import_domain(&transaction, projection).await?;
    }
    // A changed note lost its references through ON DELETE CASCADE even
    // when the task and relationship documents themselves did not change.
    let mut insert_reference = transaction
        .prepare(
            "INSERT OR IGNORE INTO note_entity_references
             (note_id, reference_kind, reference_id) VALUES (?1, ?2, ?3)",
        )
        .await?;
    for entity in &projection.domain.entities {
        let Some(note_id) = &entity.note_id else {
            continue;
        };
        if !refresh_domain && changed.is_some_and(|ids| !ids.contains(note_id)) {
            continue;
        }
        for person_note_id in &entity.person_note_ids {
            insert_reference
                .execute((note_id.clone(), "person", person_note_id.clone()))
                .await?;
        }
    }
    drop(insert_reference);

    transaction
        .commit()
        .await
        .context("Castle could not commit the index import transaction")?;
    Ok(())
}

async fn import_notes(
    transaction: &Connection,
    projection: &IndexProjection,
    digests: &HashMap<&str, String>,
    changes: Option<&Changes>,
) -> Result<()> {
    let changed = changes.map(|changes| &changes.notes);
    let mut last_id = scalar_i64(
        transaction,
        "SELECT coalesce(max(block_id), 0) FROM search_blocks",
        (),
    )
    .await?;
    let mut insert_block = transaction
        .prepare("INSERT INTO search_blocks (block_id, documents, markdown, checksum)
                  VALUES (?1, ?2, ?3, ?4) ON CONFLICT(block_id) DO UPDATE SET
                  documents=excluded.documents, markdown=excluded.markdown, checksum=excluded.checksum")
        .await?;
    let mut insert_note = transaction
        .prepare(
            "INSERT INTO notes (
              note_id, block_id, record_id, source_file, route, title, excerpt,
              source_revision, projection_digest, source_line_offset, word_count,
              reading_minutes, chunk_count
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        )
        .await?;
    let mut compressor = zstd::bulk::Compressor::new(1)?;
    compressor.include_checksum(true)?;
    // Group surviving notes by their previous block. New notes and any
    // overflow from growing notes get fresh blocks. Empty blocks disappear.
    let mut groups = BTreeMap::<i64, Vec<&IndexNote>>::new();
    if let Some(changes) = changes {
        for &id in &changes.blocks {
            groups.insert(id, Vec::new());
        }
    }
    for note in &projection.notes {
        let id = note.note_id.as_str();
        let block = match changes {
            Some(changes) if changes.membership.contains_key(id) => changes.membership[id],
            Some(changes) if !changes.notes.contains(id) => continue,
            _ => 0,
        };
        groups.entry(block).or_default().push(note);
    }
    for (old_id, group) in groups {
        if group.is_empty() {
            transaction
                .execute("DELETE FROM search_blocks WHERE block_id=?1", [old_id])
                .await?;
            continue;
        }
        for (i, batch) in blocks::batches(group.into_iter()).enumerate() {
            let block_id = if i == 0 && old_id != 0 {
                old_id
            } else {
                last_id += 1;
                last_id
            };
            let mut documents = Vec::with_capacity(batch.len());
            let mut markdown = Vec::with_capacity(batch.len());
            let mut counts = Vec::with_capacity(batch.len());
            for note in &batch {
                let (document, chunk_count) = Document::build(note);
                counts.push(chunk_count);
                documents.push(document);
                markdown.push((&note.note_id, &note.compiled_markdown));
            }
            let documents = blocks::encode(&mut compressor, &documents)?;
            let markdown = blocks::encode(&mut compressor, &markdown)?;
            let checksum = blocks::checksum(block_id, &documents, &markdown);
            insert_block
                .execute(params![block_id, documents, markdown, checksum])
                .await?;
            for (note, count) in batch.into_iter().zip(counts) {
                if changed.is_some_and(|ids| !ids.contains(&note.note_id)) {
                    if old_id != block_id {
                        transaction
                            .execute(
                                "UPDATE notes SET block_id=?1 WHERE note_id=?2",
                                (block_id, note.note_id.as_str()),
                            )
                            .await?;
                    }
                    continue;
                }
                insert_note
                    .execute(params![
                        note.note_id.clone(),
                        block_id,
                        note.record_id.clone(),
                        note.source_file.clone(),
                        note.route.clone(),
                        note.title.clone(),
                        note.excerpt.clone(),
                        note.source_revision.clone(),
                        digests[note.note_id.as_str()].clone(),
                        note.source_line_offset as i64,
                        note.word_count as i64,
                        note.reading_minutes as i64,
                        count as i64,
                    ])
                    .await?;
            }
        }
    }
    Ok(())
}

async fn import_domain(transaction: &Connection, projection: &IndexProjection) -> Result<()> {
    let mut insert_entity = transaction
        .prepare(
            "INSERT INTO domain_entities (
               kind, entity_id, note_id, ordinal, status, entity_date,
               payload_json
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .await?;
    let mut insert_entity_person = transaction
        .prepare(
            "INSERT OR IGNORE INTO domain_entity_people
             (kind, entity_id, person_note_id) VALUES (?1, ?2, ?3)",
        )
        .await?;
    for entity in &projection.domain.entities {
        let kind = entity.kind.as_str();
        insert_entity
            .execute((
                kind,
                entity.entity_id.clone(),
                entity.note_id.clone(),
                entity.ordinal as i64,
                entity.status.clone(),
                entity.entity_date.clone(),
                serde_json::to_string(&entity.payload)?,
            ))
            .await?;
        for person_note_id in &entity.person_note_ids {
            insert_entity_person
                .execute((kind, entity.entity_id.clone(), person_note_id.clone()))
                .await?;
        }
    }
    drop(insert_entity_person);
    drop(insert_entity);
    let mut insert_document = transaction
        .prepare("INSERT INTO domain_documents (kind, payload_json) VALUES (?1, ?2)")
        .await?;
    insert_document
        .execute((
            "relationship_graph",
            serde_json::to_string(&projection.domain.relationship_graph)?,
        ))
        .await?;
    drop(insert_document);

    Ok(())
}

async fn checkpoint(connection: &Connection) -> Result<()> {
    let mut rows = connection
        .query("PRAGMA wal_checkpoint(TRUNCATE)", ())
        .await
        .context("Castle could not checkpoint the index generation")?;
    while rows.next().await?.is_some() {}
    Ok(())
}

fn verify_generation(
    database_path: &Path,
    expected_fingerprint: Option<&str>,
) -> Result<CurrentIndexManifest> {
    ensure!(database_path.is_file(), "Castle index database is missing");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("Castle could not start the index verification runtime")?;
    let result = runtime.block_on(verify_generation_async(database_path, expected_fingerprint));
    harden_database_files(database_path)?;
    remove_empty_sidecars(database_path)?;
    result
}

async fn verify_generation_async(
    database_path: &Path,
    expected_fingerprint: Option<&str>,
) -> Result<CurrentIndexManifest> {
    let database = Builder::new_local(utf8_path(database_path)?)
        .build()
        .await
        .context("Castle could not open an index generation")?;
    let connection = database
        .connect()
        .context("Castle could not connect to an index generation")?;
    connection.execute("PRAGMA query_only = 1", ()).await?;
    let schema_version = metadata_u32(&connection, "schema_version").await?;
    ensure!(
        schema_version == INDEX_SCHEMA_VERSION,
        "Castle index schema is incompatible"
    );
    let integrity = scalar_string(&connection, "PRAGMA integrity_check", ()).await?;
    ensure!(
        integrity.eq_ignore_ascii_case("ok"),
        "Castle index integrity check failed (result={integrity:?})"
    );
    let mut foreign_key_rows = connection.query("PRAGMA foreign_key_check", ()).await?;
    let mut foreign_key_failures = 0_u64;
    while foreign_key_rows.next().await?.is_some() {
        foreign_key_failures += 1;
    }
    ensure!(
        foreign_key_failures == 0,
        "Castle index foreign keys are invalid"
    );
    let mut blocks = connection
        .query(
            "SELECT block_id, documents, markdown, checksum FROM search_blocks",
            (),
        )
        .await?;
    while let Some(row) = blocks.next().await? {
        let expected = blocks::checksum(
            row.get::<i64>(0)?,
            &row.get::<Vec<u8>>(1)?,
            &row.get::<Vec<u8>>(2)?,
        );
        ensure!(
            row.get::<Vec<u8>>(3)? == expected,
            "Castle index block checksum mismatch"
        );
    }
    let generation = metadata_string(&connection, "generation").await?;
    let source_fingerprint = metadata_string(&connection, "source_fingerprint").await?;
    if let Some(expected) = expected_fingerprint {
        ensure!(
            source_fingerprint == expected,
            "Castle index source fingerprint is stale"
        );
    }
    let expected_note_count = metadata_i64(&connection, "note_count").await?;
    let expected_link_count = metadata_i64(&connection, "link_count").await?;
    ensure!(
        scalar_i64(&connection, "SELECT COUNT(*) FROM notes", ()).await? == expected_note_count,
        "Castle index note count is invalid"
    );
    ensure!(
        scalar_i64(&connection, "SELECT COUNT(*) FROM note_links", ()).await?
            == expected_link_count,
        "Castle index link count is invalid"
    );
    let published_at = metadata_string(&connection, "published_at").await?;
    let database_file = format!("index_{generation}.db");
    Ok(CurrentIndexManifest {
        manifest_schema_version: MANIFEST_SCHEMA_VERSION,
        index_schema_version: schema_version,
        generation,
        database_file,
        source_fingerprint,
        published_at,
    })
}

async fn metadata_string(connection: &Connection, key: &str) -> Result<String> {
    scalar_string(
        connection,
        "SELECT value FROM index_metadata WHERE key = ?1",
        [key],
    )
    .await
}

async fn metadata_u32(connection: &Connection, key: &str) -> Result<u32> {
    metadata_string(connection, key)
        .await?
        .parse()
        .with_context(|| format!("Castle index metadata {key} is invalid"))
}

async fn metadata_i64(connection: &Connection, key: &str) -> Result<i64> {
    metadata_string(connection, key)
        .await?
        .parse()
        .with_context(|| format!("Castle index metadata {key} is invalid"))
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

async fn scalar_i64(
    connection: &Connection,
    sql: &str,
    parameters: impl turso::IntoParams,
) -> Result<i64> {
    let mut rows = connection.query(sql, parameters).await?;
    let row = rows
        .next()
        .await?
        .ok_or_else(|| anyhow!("Castle index query returned no rows: {sql}"))?;
    Ok(row.get(0)?)
}

fn create_generation(source_fingerprint: &str) -> Result<String> {
    ensure!(
        source_fingerprint.len() >= 12
            && source_fingerprint
                .chars()
                .all(|character| character.is_ascii_hexdigit()),
        "Castle index source fingerprint is invalid"
    );
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("Castle system clock is before the Unix epoch")?
        .as_nanos();
    Ok(format!("{timestamp}_{}", &source_fingerprint[..12]))
}

fn utf8_path(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| anyhow!("Castle requires a UTF-8 index path"))
}

fn generation_files_newest_first(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = fs::read_dir(directory)?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("index_") && name.ends_with(".db"))
        })
        .collect::<Vec<_>>();
    paths.sort_by(|left, right| right.file_name().cmp(&left.file_name()));
    Ok(paths)
}

fn prune_generations(directory: &Path, current_file: &str) -> Result<()> {
    let mut paths = generation_files_newest_first(directory)?;
    paths.sort_by_key(|path| {
        if path.file_name().and_then(|name| name.to_str()) == Some(current_file) {
            0
        } else {
            1
        }
    });
    for path in paths.into_iter().skip(RETAINED_GENERATIONS) {
        fs::remove_file(&path).with_context(|| {
            format!(
                "Castle could not prune old index generation {}",
                path.display()
            )
        })?;
        remove_empty_sidecars(&path)?;
    }
    Ok(())
}

pub(crate) fn remove_empty_sidecars(database_path: &Path) -> Result<()> {
    for path in database_sidecars(database_path) {
        if path.is_file() && fs::metadata(&path)?.len() == 0 {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

fn ensure_sidecars_empty(database_path: &Path) -> Result<()> {
    for path in database_sidecars(database_path) {
        if path.is_file() {
            ensure!(
                fs::metadata(&path)?.len() == 0,
                "Castle index generation still has an uncheckpointed sidecar: {}",
                path.display()
            );
        }
    }
    Ok(())
}

fn database_sidecars(database_path: &Path) -> [PathBuf; 2] {
    [
        PathBuf::from(format!("{}-wal", database_path.display())),
        PathBuf::from(format!("{}-shm", database_path.display())),
    ]
}

fn create_private_directory(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub(crate) fn harden_database_files(database_path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in
            std::iter::once(database_path.to_owned()).chain(database_sidecars(database_path))
        {
            if path.exists() {
                fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
            }
        }
    }
    Ok(())
}

fn atomic_write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    let temporary = path.with_extension("json.tmp");
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)?;
    Ok(())
}

struct TemporaryGeneration {
    database_path: PathBuf,
}

impl TemporaryGeneration {
    fn new(database_path: PathBuf) -> Self {
        Self { database_path }
    }
}

impl Drop for TemporaryGeneration {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.database_path);
        for path in database_sidecars(&self.database_path) {
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use castle_core::{CompileOptions, build_index_projection, compile_library};

    use super::*;

    fn fixture() -> (tempfile::TempDir, IndexProjection, IndexPublisher) {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("library");
        fs::create_dir_all(library.join("notes")).unwrap();
        fs::write(
            library.join("notes/first.md"),
            "---\naliases: [Pierwsza]\ntags: [Polska]\n---\n# First\n\nSee [[notes/second]].\n",
        )
        .unwrap();
        fs::write(
            library.join("notes/second.md"),
            "# Żółty second\n\nZażółć gęślą jaźń.\n",
        )
        .unwrap();
        let compilation = compile_library(&CompileOptions::new(&library, root.path())).unwrap();
        let projection = build_index_projection(&compilation);
        let publisher = IndexPublisher::new(IndexPublisherOptions {
            indexes_root: root.path().join("indexes"),
            library_key: create_library_key(&library).unwrap(),
        })
        .unwrap();
        (root, projection, publisher)
    }

    #[test]
    fn rejects_damaged_block_payloads_before_reusing_a_generation() -> Result<()> {
        let (_root, projection, publisher) = fixture();
        let published = publisher.publish(&projection)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let database = Builder::new_local(utf8_path(&published.database_path)?)
                .build()
                .await?;
            let connection = database.connect()?;
            // This is a structurally valid database, but the Markdown frame
            // can no longer be decoded. Search-only reads would miss it.
            connection
                .execute("UPDATE search_blocks SET markdown=?1", [vec![0_u8; 10]])
                .await?;
            checkpoint(&connection).await
        })?;
        assert!(publisher.needs_publication(&projection.source_fingerprint)?);
        let rebuilt = publisher.publish(&projection)?;
        assert_ne!(rebuilt.manifest.generation, published.manifest.generation);
        assert_eq!(publisher.verify_current()?, rebuilt.manifest);
        Ok(())
    }

    #[test]
    fn repacks_growing_notes_and_removes_empty_blocks_without_losing_neighbors() -> Result<()> {
        let (_root, mut projection, publisher) = fixture();
        let mut template = (*projection.notes[0]).clone();
        template.headings.clear();
        projection.links.clear();
        projection.notes = (0..=2 * blocks::MAX_NOTES)
            .map(|i| {
                let mut note = template.clone();
                note.note_id = format!("notes/n{i}");
                note.source_file = format!("notes/n{i}.md");
                note.compiled_markdown = format!("Body {i}");
                note.search_text = note.compiled_markdown.clone();
                Arc::new(note)
            })
            .collect();
        publisher.publish(&projection)?;
        let base = publisher.resolve_current()?;
        projection.notes.pop();
        let note = Arc::make_mut(&mut projection.notes[0]);
        note.compiled_markdown = "growing ".repeat(70_000);
        note.search_text = note.compiled_markdown.clone();
        let digests = note_digests(&projection, &mut HashMap::new())?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let (staged, _) = stage_generation(
                &publisher.library_directory(),
                &projection,
                &digests,
                Some(&base),
            )
            .await?;
            let database = Builder::new_local(utf8_path(&staged.database_path)?)
                .build()
                .await?;
            let connection = database.connect()?;
            assert_eq!(
                scalar_i64(&connection, "SELECT count(*) FROM search_blocks", ()).await?,
                3
            );
            // The final single-note block disappeared. The first block split
            // in two, while the middle block stayed in place.
            assert_eq!(
                scalar_i64(
                    &connection,
                    "SELECT count(*) FROM search_blocks WHERE block_id=3",
                    ()
                )
                .await?,
                0
            );
            let mut rows = connection
                .query(
                    "SELECT note_id, markdown FROM notes JOIN search_blocks USING(block_id)",
                    (),
                )
                .await?;
            let mut received = HashSet::new();
            while let Some(row) = rows.next().await? {
                let id = row.get::<String>(0)?;
                let bodies: Vec<(String, String)> = blocks::decode(&row.get::<Vec<u8>>(1)?)?;
                let (_, body) = bodies.into_iter().find(|(key, _)| key == &id).unwrap();
                assert_eq!(
                    body,
                    projection
                        .notes
                        .iter()
                        .find(|n| n.note_id == id)
                        .unwrap()
                        .compiled_markdown
                );
                received.insert(id);
            }
            assert_eq!(received.len(), projection.notes.len());
            assert!(changed_notes(&connection, &digests).await?.notes.is_empty());
            Ok::<_, anyhow::Error>(())
        })
    }

    #[test]
    fn publishes_and_verifies_an_immutable_generation() {
        let (_root, projection, publisher) = fixture();
        let result = publisher.publish(&projection).unwrap();

        assert_eq!(result.note_count, 2);
        assert!(result.database_bytes > 0);
        assert_eq!(publisher.verify_current().unwrap(), result.manifest);
        let status = publisher.status().unwrap();
        assert_eq!(status.state, "ready");
        assert!(!status.recovered_manifest);
    }

    #[test]
    fn publication_checks_recover_the_manifest_and_verify_before_reuse() {
        let (_root, projection, publisher) = fixture();
        let fingerprint = &projection.source_fingerprint;
        assert!(publisher.needs_publication(fingerprint).unwrap());
        let published = publisher.publish(&projection).unwrap();
        assert!(publisher.needs_publication("changed").unwrap());
        assert!(!publisher.needs_publication(fingerprint).unwrap());

        fs::write(
            publisher.library_directory().join("current.json"),
            b"broken",
        )
        .unwrap();
        assert!(!publisher.needs_publication(fingerprint).unwrap());
        assert!(publisher.resolve_current().unwrap().recovered_manifest);

        fs::write(published.database_path, b"broken").unwrap();
        assert!(publisher.needs_publication(fingerprint).unwrap());
    }

    #[test]
    fn recovers_from_a_corrupt_manifest_without_rebuilding() {
        let (_root, projection, publisher) = fixture();
        let result = publisher.publish(&projection).unwrap();
        fs::write(
            publisher.library_directory().join("current.json"),
            b"broken",
        )
        .unwrap();

        let status = publisher.status().unwrap();
        assert_eq!(status.state, "ready");
        assert!(status.recovered_manifest);
        assert_eq!(status.manifest.unwrap(), result.manifest);
    }

    #[test]
    fn incremental_generation_replaces_resolved_text_and_incident_links() -> Result<()> {
        let (_root, mut projection, publisher) = fixture();
        publisher.publish(&projection)?;
        let base = publisher.resolve_current()?;
        // Simulate derived content changing without a source revision change.
        let note = projection
            .notes
            .iter_mut()
            .find(|note| note.note_id == "notes/second")
            .unwrap();
        let note = Arc::make_mut(note);
        note.compiled_markdown = "Newly resolved link".into();
        note.search_text = note.compiled_markdown.clone();
        note.tags = vec!["fresh".into()];
        projection.source_fingerprint = "d".repeat(64);
        let digests = note_digests(&projection, &mut HashMap::new())?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            let directory = publisher.library_directory();
            // Exercise the incremental path directly so a full rebuild cannot
            // hide a failed delete, stale chunk or missing incoming edge.
            let (staged, _) =
                stage_generation(&directory, &projection, &digests, Some(&base)).await?;
            let database = Builder::new_local(utf8_path(&staged.database_path)?)
                .build()
                .await?;
            let connection = database.connect()?;
            // The first note contributes both a direct and a related edge.
            for link in &projection.links {
                assert_eq!(
                    scalar_i64(
                        &connection,
                        "SELECT COUNT(*) FROM note_links
                         WHERE source_note_id=?1 AND target_note_id=?2 AND kind=?3",
                        (
                            link.source_note_id.as_str(),
                            link.target_note_id.as_str(),
                            link.kind.as_str()
                        ),
                    )
                    .await?,
                    1
                );
            }
            let row = connection.query(
                "SELECT documents FROM search_blocks JOIN notes USING(block_id) WHERE note_id='notes/second'", (),
            ).await?.next().await?.unwrap();
            let documents = blocks::decode::<Vec<Document>>(&row.get::<Vec<u8>>(0)?)?;
            let document = documents.iter().find(|doc| doc.note_id == "notes/second").unwrap();
            assert_eq!(document.tags, "fresh");
            assert_eq!(document.passages[0].excerpt, "Newly resolved link");
            assert!(changed_notes(&connection, &digests).await?.notes.is_empty());
            Ok::<_, anyhow::Error>(())
        })?;
        assert_eq!(publisher.verify_current()?, base.manifest);
        Ok(())
    }

    #[test]
    fn failed_generation_does_not_replace_the_current_manifest() {
        let (_root, projection, publisher) = fixture();
        let first = publisher.publish(&projection).unwrap();
        let mut invalid = projection.clone();
        invalid.links.push(castle_core::IndexLink {
            source_note_id: "notes/first".to_owned(),
            target_note_id: "missing".to_owned(),
            kind: castle_core::IndexLinkKind::Outgoing,
            source_line: None,
        });

        assert!(publisher.publish(&invalid).is_err());
        assert_eq!(publisher.verify_current().unwrap(), first.manifest);
        assert!(
            fs::read_dir(publisher.library_directory())
                .unwrap()
                .all(|entry| !entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains(".building."))
        );
    }

    #[test]
    fn rebuilds_an_outdated_index_even_when_the_library_is_unchanged() {
        let (_root, projection, publisher) = fixture();
        let published = publisher.publish(&projection).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let database = Builder::new_local(published.database_path.to_str().unwrap())
                .build()
                .await
                .unwrap();
            let connection = database.connect().unwrap();
            connection
                .execute(
                    "UPDATE index_metadata SET value = ?1 WHERE key = 'schema_version'",
                    [(INDEX_SCHEMA_VERSION - 1).to_string()],
                )
                .await
                .unwrap();
        });

        let fingerprint = &projection.source_fingerprint;
        assert!(publisher.needs_publication(fingerprint).unwrap());
        let rebuilt = publisher.publish(&projection).unwrap();
        assert_ne!(rebuilt.manifest.generation, published.manifest.generation);
        assert!(!publisher.needs_publication(fingerprint).unwrap());
    }

    #[test]
    fn an_open_reader_remains_on_its_immutable_generation() {
        use crate::{KnowledgeIndex, SearchRequest, TursoKnowledgeIndex};

        let (_root, projection, publisher) = fixture();
        let first = publisher.publish(&projection).unwrap();
        let old_reader = TursoKnowledgeIndex::open(&publisher).unwrap();
        let mut changed = projection.clone();
        let second_note = changed
            .notes
            .iter_mut()
            .find(|note| note.note_id == "notes/second")
            .unwrap();
        let second_note = Arc::make_mut(second_note);
        second_note.title = "Changed title".to_owned();
        second_note.compiled_markdown = "Completely different material.".to_owned();
        second_note.search_text = "Changed title completely different material".to_owned();
        second_note.source_revision = "b".repeat(64);
        changed.source_fingerprint = "c".repeat(64);
        let second = publisher.publish(&changed).unwrap();
        let new_reader = TursoKnowledgeIndex::open(&publisher).unwrap();

        assert_ne!(first.manifest.generation, second.manifest.generation);
        assert_eq!(old_reader.metadata().generation, first.manifest.generation);
        assert_eq!(new_reader.metadata().generation, second.manifest.generation);
        assert_eq!(
            old_reader
                .search(SearchRequest {
                    query: "zażółć".to_owned(),
                    ..SearchRequest::default()
                })
                .unwrap()
                .results[0]
                .note_id,
            "notes/second"
        );
        assert_eq!(
            new_reader
                .search(SearchRequest {
                    query: "different".to_owned(),
                    ..SearchRequest::default()
                })
                .unwrap()
                .results[0]
                .note_id,
            "notes/second"
        );
    }

    #[test]
    fn canonical_library_paths_have_distinct_cache_keys() {
        let root = tempfile::tempdir().unwrap();
        let first = root.path().join("first/library");
        let second = root.path().join("second/library");
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();

        assert_ne!(
            create_library_key(&first).unwrap(),
            create_library_key(&second).unwrap()
        );
    }
}
