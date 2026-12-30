//! Storage encodings and rebuilds. Compaction never edits the input in place.
use super::*;
use serde::Serialize;
use turso::Value;

const MIN_COMPRESS: usize = 512;

enum CopyMode {
    Independent,
    Compact,
    UpgradeReplica,
}

pub(super) fn decode_text(value: Value, size: u64) -> Result<String> {
    ensure!(size <= MAX_TEXT, "Oversized text entry");
    let source = match value {
        Value::Text(source) => source,
        Value::Blob(bytes) => {
            ensure!(bytes.len() as u64 <= MAX_TEXT, "Oversized compressed entry");
            let mut decoder = zstd::bulk::Decompressor::new()?;
            decoder.window_log_max(24)?;
            String::from_utf8(decoder.decompress(&bytes, size as usize)?)?
        }
        _ => bail!("Missing text"),
    };
    ensure!(source.len() as u64 == size, "Incorrect text size");
    Ok(source)
}

#[derive(Default, Debug, Serialize)]
pub struct StorageUsage {
    pub files: u64,
    pub logical_bytes: u64,
}

#[derive(Default, Debug, Serialize)]
pub struct StorageReport {
    pub version: i64,
    pub sync_enabled: bool,
    pub file_bytes: u64,
    pub reusable_bytes: u64,
    pub entries: BTreeMap<&'static str, StorageUsage>,
    pub stored_text_bytes: u64,
    pub local_chunk_bytes: u64,
    pub missing_chunks: u64,
    pub pending_operations: u64,
    pub pending_text_bytes: u64,
    pub stored_pending_text_bytes: u64,
    pub cleanup_pending: bool,
}

pub(super) fn encode_text(source: String) -> Result<Value> {
    ensure!(source.len() as u64 <= MAX_TEXT, "Oversized text entry");
    if source.len() >= MIN_COMPRESS {
        let frame = zstd::bulk::compress(source.as_bytes(), 3)?;
        if frame.len() + 64 < source.len() {
            return Ok(Value::Blob(frame));
        }
    }
    Ok(Value::Text(source))
}

impl Project {
    /// Avoid the cleanup and checkpoint normally performed at open.
    pub fn inspect(path: &Path) -> Result<StorageReport> {
        Self::connect(path, false)?.storage_report()
    }

    pub fn storage_report(&self) -> Result<StorageReport> {
        self.rt.block_on(self.collect_usage())
    }

    async fn collect_usage(&self) -> Result<StorageReport> {
        let mut report = StorageReport {
            file_bytes: self.path.metadata()?.len(),
            version: PROJECT_VERSION,
            sync_enabled: self.sync_endpoint.is_some(),
            ..Default::default()
        };
        let number = |sql: &'static str| async move {
            let row = self
                .db
                .query(sql, ())
                .await?
                .next()
                .await?
                .context("Missing storage statistic")?;
            Ok::<_, anyhow::Error>(u64::try_from(row.get::<i64>(0)?)?)
        };
        report.reusable_bytes =
            number("PRAGMA page_size").await? * number("PRAGMA freelist_count").await?;
        report.cleanup_pending = number("SELECT pending FROM cleanup").await? != 0;
        report.local_chunk_bytes =
            number("SELECT coalesce(sum(length(bytes)),0) FROM chunk").await?;
        report.missing_chunks = number("SELECT count(DISTINCT p.digest) FROM piece p JOIN entry e ON e.digest=p.payload AND e.kind='binary' LEFT JOIN chunk c ON c.digest=p.digest WHERE c.digest IS NULL").await?;
        let mut rows = self.db.query("SELECT path,kind,size,length(CAST(source AS BLOB)) FROM entry WHERE kind!='directory'", ()).await?;
        while let Some(row) = rows.next().await? {
            let path = row.get::<String>(0)?;
            let category = if path.starts_with(".castle/trash/")
                || path.starts_with("castle-drawings/trash/")
            {
                "trash"
            } else if path.starts_with("castle-drawings/") {
                "drawings"
            } else if path.starts_with("sheets/") {
                "sheets"
            } else if media::mime(&path).is_some() {
                "audio_video"
            } else if media::is_image(&path) {
                "images"
            } else if path.ends_with(".canvas") {
                "canvas"
            } else if path.ends_with(".md") || path.ends_with(".mdx") {
                "markdown"
            } else {
                "other"
            };
            let usage = report.entries.entry(category).or_default();
            usage.files += 1;
            usage.logical_bytes += u64::try_from(row.get::<i64>(2)?)?;
            if row.get::<String>(1)? == "text" {
                report.stored_text_bytes += u64::try_from(row.get::<i64>(3)?)?;
            }
        }
        if self.sync_endpoint.is_some() {
            report.pending_operations = number("SELECT count(*) FROM sync_change").await?;
            report.pending_text_bytes =
                number("SELECT coalesce(sum(size),0) FROM sync_change WHERE kind='text'").await?;
            report.stored_pending_text_bytes = number("SELECT coalesce(sum(length(CAST(source AS BLOB))),0) FROM sync_change WHERE kind='text'").await?;
        }
        Ok(report)
    }

    /// Standalone copies must contain every referenced attachment, including
    /// chunks not yet downloaded by this device. Never copy old database pages.
    pub fn publish_copy(&self, dest: &Path) -> Result<()> {
        destination_parent(dest)?;
        if self.sync_endpoint.is_some() {
            self.hydrate_all()?;
        }
        self.rebuild(dest, CopyMode::Independent)
    }

    /// Offline maintenance keeps the project ID and all sync/recovery state.
    pub fn compact_into(&self, dest: &Path) -> Result<()> {
        self.rebuild(dest, CopyMode::Compact)
    }

    /// Keep the project ID as the filename so the app can recover its display
    /// name, and keep the original file and its journal together.
    pub fn upgraded_replica_path(path: &Path) -> Option<PathBuf> {
        Some(
            path.parent()?
                .join(format!("v{PROJECT_VERSION}"))
                .join(path.file_name()?),
        )
    }

    /// Resolve the local copy before switching away from the current project.
    /// Older synced files keep their cursor in sync_state. Rebuild them once
    /// beside the original, including any edits that haven't reached the host.
    pub fn prepare_replica(client: &CloudClient, id: &str, path: &Path) -> Result<PathBuf> {
        ensure!(castle_sync::valid_id(id, 32), "Invalid project ID");
        let upgraded = Self::upgraded_replica_path(path).context("Invalid replica path")?;
        let cached = if upgraded.try_exists()? {
            upgraded.as_path()
        } else if path.try_exists()? {
            path
        } else {
            Self::download(client, id, path)?;
            return Ok(path.to_owned());
        };
        let (mut source, version) = Self::read_database(cached, false)?;
        ensure!(
            source.project_id()? == id,
            "The cached project ID does not match"
        );
        if version == PROJECT_VERSION {
            ensure!(
                source.sync_endpoint() == Some(client.endpoint()),
                "The cached project belongs to a different host"
            );
            return Ok(cached.to_owned());
        }
        ensure!(
            cached == path && matches!(version, 2 | 4),
            "Unsupported Castle replica version {version}. Expected {PROJECT_VERSION}."
        );
        let endpoint = source.rt.block_on(async {
            Ok::<_, anyhow::Error>(
                source
                    .db
                    .query("SELECT endpoint FROM sync_state WHERE singleton=1", ())
                    .await?
                    .next()
                    .await?
                    .context("Missing sync configuration")?
                    .get::<String>(0)?,
            )
        })?;
        ensure!(
            endpoint == client.endpoint(),
            "The cached project belongs to a different host"
        );
        source.sync_endpoint = Some(endpoint);
        fs::create_dir_all(upgraded.parent().context("Missing replica directory")?)?;
        source.rebuild(&upgraded, CopyMode::UpgradeReplica)?;
        Ok(upgraded)
    }

    /// A bundled database is read-only. Only create a journal by the staged copy.
    pub fn install_sample(source: &Path, dest: &Path) -> Result<()> {
        let dir = tempfile::tempdir_in(destination_parent(dest)?)?;
        let staged = dir.path().join("sample.castle");
        std::io::copy(&mut File::open(source)?, &mut File::create_new(&staged)?)?;
        let sample = Self::connect(&staged, false)?;
        ensure!(
            sample.sync_endpoint.is_none(),
            "Expected an independent sample project"
        );
        sample.publish_copy(dest)
    }

    fn rebuild(&self, dest: &Path, mode: CopyMode) -> Result<()> {
        let parent = destination_parent(dest)?;
        if !matches!(mode, CopyMode::UpgradeReplica) {
            self.reclaim()?;
            self.checkpoint()?;
        }
        let preserve_identity = !matches!(mode, CopyMode::Independent);
        let cursor = match mode {
            CopyMode::Independent => None,
            CopyMode::Compact if self.sync_endpoint.is_none() => None,
            CopyMode::Compact => Some("SELECT cursor FROM project"),
            CopyMode::UpgradeReplica => Some("SELECT cursor FROM sync_state WHERE singleton=1"),
        };
        let header = self.header()?;
        let staging = tempfile::tempdir_in(&parent)?;
        let output = tempfile::NamedTempFile::new_in(staging.path())?;
        let target = Self::connect(output.path(), true)?;
        // The output is private until publication, so batch large copies
        // without keeping a movie-sized transaction or rollback log.
        let identity = preserve_identity.then_some(header.0.as_str());
        if let Err(error) = self
            .rt
            .block_on(self.populate(&target, header.1, identity, cursor))
        {
            let _ = self.rt.block_on(target.db.execute("ROLLBACK", ()));
            return Err(error);
        }
        target.checkpoint()?;
        drop(target);
        let reopened = Self::connect(output.path(), false)?;
        let (id, revision, count) = reopened.header()?;
        ensure!(
            reopened.sync_endpoint() == self.sync_endpoint().filter(|_| preserve_identity)
                && (id == header.0) == preserve_identity
                && revision == header.1
                && count == header.2
                && self.header()? == header,
            "Project copy has a stale revision"
        );
        reopened.checkpoint()?;
        drop(reopened);
        output.as_file().sync_all()?;
        output.persist_noclobber(dest)?;
        #[cfg(unix)]
        File::open(parent)?.sync_all()?;
        Ok(())
    }

    async fn populate(
        &self,
        target: &Self,
        revision: i64,
        identity: Option<&str>,
        cursor_query: Option<&str>,
    ) -> Result<()> {
        let db = &target.db;
        let replica = cursor_query.is_some();
        if replica {
            db.execute_batch(include_str!("sync.sql")).await?;
        }
        db.execute("BEGIN IMMEDIATE", ()).await?;
        db.execute(
            "UPDATE project SET revision=?,uuid=coalesce(?,uuid)",
            params![revision, identity],
        )
        .await?;
        self.copy_rows(
            target,
            "entry",
            "path,kind,modified_ns,size,digest,source",
            "",
        )
        .await?;
        if let Some(query) = cursor_query {
            let cursor = self
                .db
                .query(query, ())
                .await?
                .next()
                .await?
                .context("Missing sync cursor")?
                .get::<i64>(0)?;
            db.execute(
                "UPDATE project SET endpoint=?,cursor=?",
                params![self.sync_endpoint(), cursor],
            )
            .await?;
            for (table, columns) in [
                ("sync_entry", "path,identity,head"),
                (
                    "sync_change",
                    "sequence,operation,identity,parent,parent_pending,path,kind,size,digest,source",
                ),
                ("sync_conflict", "operation,revision,task"),
                ("sync_pin", "identity"),
                ("sync_deferred", "identity,cursor,revision"),
            ] {
                self.copy_rows(target, table, columns, "").await?;
            }
            // A deferred head may own chunks with no piece rows yet.
            db.execute("UPDATE cleanup SET pending=1", ()).await?;
        }
        let pieces = "WHERE payload IN (SELECT digest FROM entry WHERE kind='binary')";
        let chunks = "WHERE digest IN (SELECT p.digest FROM piece p
                      JOIN entry e ON p.payload=e.digest WHERE e.kind='binary')";
        self.copy_rows(
            target,
            "piece",
            "payload,ordinal,digest",
            if replica { "" } else { pieces },
        )
        .await?;
        self.copy_rows(
            target,
            "chunk",
            "digest,bytes",
            if replica { "" } else { chunks },
        )
        .await?;
        db.execute("COMMIT", ()).await?;
        if !replica {
            verify_payloads(db).await?;
        }
        Ok(())
    }

    // Only the fixed table and column lists above are interpolated. The last
    // three columns of both text-bearing tables are size, digest and source.
    async fn copy_rows(
        &self,
        target: &Self,
        table: &str,
        columns: &str,
        filter: &str,
    ) -> Result<()> {
        let mut rows = self
            .db
            .query(&format!("SELECT {columns} FROM {table} {filter}"), ())
            .await?;
        let n = columns.split(',').count();
        ensure!(rows.column_count() == n, "Unexpected storage columns");
        let slots = vec!["?"; n].join(",");
        let mut insert = target
            .db
            .prepare(&format!("INSERT INTO {table}({columns}) VALUES({slots})"))
            .await?;
        let mut bytes = 0;
        while let Some(row) = rows.next().await? {
            let values = (0..n)
                .map(|i| row.get_value(i))
                .collect::<turso::Result<Vec<_>>>()?;
            if matches!(table, "entry" | "sync_change") {
                let kind = row.get::<String>(if table == "entry" { 1 } else { 6 })?;
                if table == "entry" {
                    validate_path(&row.get::<String>(0)?)?;
                }
                if kind == "text" {
                    // Copy the verified original frame without recompressing it.
                    let source = decode_text(
                        values[n - 1].clone(),
                        u64::try_from(row.get::<i64>(n - 3)?)?,
                    )?;
                    ensure!(
                        castle_sync::digest(source.as_bytes()) == row.get::<String>(n - 2)?,
                        "Corrupt project text"
                    );
                    bytes += source.len();
                }
            } else if table == "chunk" {
                let Value::Blob(chunk) = &values[1] else {
                    bail!("Missing attachment bytes")
                };
                ensure!(
                    chunk.len() <= CHUNK && castle_sync::digest(chunk) == row.get::<String>(0)?,
                    "Invalid attachment chunk"
                );
                bytes += chunk.len();
            }
            insert.execute(values).await?;
            if bytes >= 8 * CHUNK {
                target.db.execute_batch("COMMIT; BEGIN IMMEDIATE;").await?;
                bytes = 0;
            }
        }
        Ok(())
    }
}

async fn verify_payloads(db: &Connection) -> Result<()> {
    let mut rows = db
        .query(
            "SELECT DISTINCT digest,size FROM entry WHERE kind='binary'",
            (),
        )
        .await?;
    while let Some(row) = rows.next().await? {
        let digest = row.get::<String>(0)?;
        let size = u64::try_from(row.get::<i64>(1)?)?;
        let mut hash = Sha256::new();
        copy_bytes(db, &digest, 0, size, &mut hash).await?;
        ensure!(
            format!("{:x}", hash.finalize()) == digest,
            "Corrupt attachment in project copy"
        );
    }
    Ok(())
}
