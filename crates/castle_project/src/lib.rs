//! Versioned Castle project files. Live edits commit to the journal. Portable
//! copies also require the journal to be checkpointed into the main file.
#[cfg(target_vendor = "apple")]
mod bulk_metadata;
mod file_identity;
mod media;
mod reconcile_worktree;
mod recovery;
mod session;
mod storage;
mod sync;
pub use castle_sync::agents;
pub use castle_sync::{
    Client as CloudClient, ConflictReview as CloudConflict, Content as CloudContent,
    DeviceInfo as CloudDevice, Entry as CloudEntry, HistoryPage as CloudHistory, InkKind, LivePeer,
    LiveStroke, LiveView, MemberInfo as CloudMember, NoteCaret, PAIRING_SECONDS, PairingDevice,
    PairingLink, PairingStatus, PresencePage, ProjectInfo as CloudProjectInfo,
    Request as CloudRequest, Revision as CloudRevision, merge_canvas, merge_markdown,
    response_status as cloud_response_status,
};
pub use media::mime as media_mime;
pub use recovery::{RecoverySummary, import_recovery};
pub use session::{ImageResolver, InitialNotes};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File, FileTimes},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant, UNIX_EPOCH},
};
pub use storage::{StorageReport, StorageUsage};
pub use sync::{CloudPoller, SyncUpdate, Transfer};

use anyhow::{Context, Result, bail, ensure};
use castle_sync::is_drawing;
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use tokio::runtime::Runtime;
use turso::{Builder, Connection, params};
use walkdir::WalkDir;

// All projects use one on-disk format, independent of sync state.
const PROJECT_VERSION: i64 = 5;
const CHUNK: usize = castle_sync::MAX_CHUNK_BYTES;
const MAX_TEXT: u64 = 16 * 1024 * 1024;

pub fn is_project(path: &Path) -> bool {
    path.is_file()
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("castle"))
}

fn validate_path(path: &str) -> Result<()> {
    for name in path.split('/') {
        ensure!(
            !name.is_empty() && name != "." && name != ".." && !name.contains(['\\', ':', '\0']),
            "Invalid project path: {path:?}"
        );
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    identity: Option<file_identity::Identity>,
    directory: bool,
    size: u64,
    modified_ns: i64,
}

impl Stamp {
    fn file_info(&self) -> Option<(u64, std::time::SystemTime)> {
        if self.directory {
            return None;
        }
        let duration = Duration::from_nanos(self.modified_ns.unsigned_abs());
        let modified = if self.modified_ns < 0 {
            UNIX_EPOCH - duration
        } else {
            UNIX_EPOCH + duration
        };
        Some((self.size, modified))
    }

    fn read(path: &Path) -> Result<Self> {
        let metadata = path.symlink_metadata()?;
        Self::from_metadata(path, &metadata)
    }

    fn from_metadata(path: &Path, metadata: &fs::Metadata) -> Result<Self> {
        ensure!(
            metadata.is_dir() || metadata.is_file(),
            "Unsupported file type: {}",
            path.display()
        );
        // A directory's timestamp changes on every atomic child replacement.
        // Directories have no timestamp on the wire and are restored by name.
        let modified_ns = if metadata.is_dir() {
            0
        } else {
            match metadata.modified()?.duration_since(UNIX_EPOCH) {
                Ok(d) => i64::try_from(d.as_nanos())?,
                Err(e) => -i64::try_from(e.duration().as_nanos())?,
            }
        };
        Ok(Self {
            identity: file_identity::read(path, metadata)?,
            directory: metadata.is_dir(),
            size: if metadata.is_dir() { 0 } else { metadata.len() },
            modified_ns,
        })
    }
}

fn scan(root: &Path) -> Result<BTreeMap<String, Stamp>> {
    scan_with(root, |_, _| {})
}

fn project_path(root: &Path, file: &Path) -> Result<String> {
    let relative = file
        .strip_prefix(root)?
        .to_str()
        .context("Project filenames must be UTF-8")?;
    let path = if std::path::MAIN_SEPARATOR == '/' {
        relative.to_owned()
    } else {
        relative.replace(std::path::MAIN_SEPARATOR, "/")
    };
    validate_path(&path)?;
    Ok(path)
}

fn scan_with(
    root: &Path,
    mut inspect: impl FnMut(&Path, &fs::Metadata),
) -> Result<BTreeMap<String, Stamp>> {
    let mut list = BTreeMap::new();
    for item in WalkDir::new(root).min_depth(1) {
        let item = item?;
        let path = project_path(root, item.path())?;
        let metadata = item.path().symlink_metadata()?;
        list.insert(path, Stamp::from_metadata(item.path(), &metadata)?);
        inspect(item.path(), &metadata);
    }
    Ok(list)
}

// Turso holds the OS database lock. Its process-local connection cache can share
// an engine, so independently edited working trees also need a process-local owner.
struct Owner(PathBuf);
static OPEN: std::sync::LazyLock<std::sync::Mutex<HashSet<PathBuf>>> =
    std::sync::LazyLock::new(Default::default);
impl Drop for Owner {
    fn drop(&mut self) {
        OPEN.lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}

pub struct Project {
    uploaded: sync::Uploaded,
    db: Connection,
    rt: Runtime,
    database: turso::Database,
    _owner: Owner,
    path: PathBuf,
    marker: Option<String>,
    sync_endpoint: Option<String>,
    defer_images: bool,
}

#[derive(Clone, Copy)]
enum Selection<'a> {
    All,
    One(&'a str),
    Deferred(&'a Library),
}

impl Project {
    pub fn create(dest: &Path) -> Result<()> {
        let parent = destination_parent(dest)?;
        let staging = tempfile::tempdir_in(&parent)?;
        let path = staging.path().join("project.castle");
        File::create_new(&path)?;
        let project = Self::connect(&path, true)?;
        project.rt.block_on(async {
            project
                .db
                .execute(
                    "INSERT INTO entry(path,kind,modified_ns,size) VALUES('notes','directory',0,0)",
                    (),
                )
                .await?;
            project
                .db
                .execute("UPDATE project SET revision=1", ())
                .await?;
            Ok::<_, anyhow::Error>(())
        })?;
        project.checkpoint()?;
        drop(project);
        let mut output = tempfile::NamedTempFile::new_in(staging.path())?;
        std::io::copy(&mut File::open(&path)?, &mut output)?;
        output.as_file().sync_all()?;
        output.persist_noclobber(dest)?;
        #[cfg(unix)]
        File::open(parent)?.sync_all()?;
        Ok(())
    }

    fn connect(path: &Path, initialize: bool) -> Result<Self> {
        let (project, version) = Self::read_database(path, initialize)?;
        ensure!(
            version == PROJECT_VERSION,
            "Unsupported Castle project version {version}. Expected {PROJECT_VERSION}."
        );
        Ok(project)
    }

    // Only the managed replica importer may read an older database. No
    // cleanup, checkpoint or editing can run before the version check.
    fn read_database(path: &Path, initialize: bool) -> Result<(Self, i64)> {
        let canonical = path.canonicalize()?;
        ensure!(canonical.is_file(), "Choose a regular project file");
        ensure!(
            OPEN.lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(canonical.clone()),
            "Project already open: {}",
            canonical.display()
        );
        let owner = Owner(canonical);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let database = rt.block_on(
            Builder::new_local(path.to_str().context("Invalid database path")?).build(),
        )?;
        let db = database.connect()?;
        let (version, sync_endpoint) = rt.block_on(async {
            if initialize {
                db.execute_batch(include_str!("schema.sql")).await?;
                db.execute(
                    "INSERT INTO project(format,version,uuid,revision) VALUES('castle',?,lower(hex(randomblob(16))),0)",
                    [PROJECT_VERSION],
                ).await?;
            }
            let mut rows = db
                .query("SELECT version FROM project WHERE format='castle'", ())
                .await
                .context("Invalid Castle project")?;
            let version = rows
                .next()
                .await?
                .context("Missing Castle project header")?
                .get::<i64>(0)?;
            if version != PROJECT_VERSION {
                return Ok::<_, anyhow::Error>((version, None));
            }
            drop(rows);
            let endpoint = db.query("SELECT endpoint FROM project", ()).await?
                .next().await?.context("Missing Castle project header")?
                .get::<Option<String>>(0)?;
            ensure!(endpoint.as_deref().is_none_or(CloudClient::valid_endpoint), "Invalid Castle sync endpoint");
            Ok((version, endpoint))
        })?;
        let project = Self {
            db,
            rt,
            database,
            uploaded: Default::default(),
            _owner: owner,
            path: path.to_owned(),
            marker: None,
            sync_endpoint,
            defer_images: false,
        };
        Ok((project, version))
    }

    fn media_reference<'a>(&self, text: &'a str) -> Option<(&'a str, u64)> {
        let (token, rest) = text.split_once(' ')?;
        if Some(token) != self.marker.as_deref() {
            return None;
        }
        let (digest, size) = rest.split_once(' ')?;
        (digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit()))
            .then_some((digest, size.parse().ok()?))
    }

    fn nonce(&self) -> Result<String> {
        self.rt.block_on(async {
            Ok(self
                .db
                .query("SELECT lower(hex(randomblob(24)))", ())
                .await?
                .next()
                .await?
                .context("Missing nonce")?
                .get::<String>(0)?)
        })
    }

    pub fn open(path: &Path) -> Result<Self> {
        let project = Self::connect(path, false)?;
        project.reclaim()?;
        project.checkpoint()?;
        Ok(project)
    }

    pub fn import(root: &Path, dest: &Path) -> Result<()> {
        Self::import_with_validation(root, dest, |_| Ok(()))
    }

    /// Validate the sources between the two import scans so a concurrent
    /// edit cannot replace an already checked document before it is stored.
    pub fn import_with_validation(
        root: &Path,
        dest: &Path,
        validate: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<()> {
        ensure!(root.is_dir(), "Choose a library directory");
        let root = root.canonicalize()?;
        let parent = destination_parent(dest)?;
        ensure!(
            !parent.starts_with(&root),
            "Choose a destination outside the source library"
        );
        let staging = tempfile::tempdir_in(&parent)?;
        let output = tempfile::NamedTempFile::new_in(staging.path())?;
        let path = output.path().to_owned();
        let project = Self::connect(&path, true)?;
        let before = scan(&root)?;
        validate(&root)?;
        project.apply(&root, &BTreeMap::new(), &before, &HashMap::new())?;
        ensure!(
            before == scan(&root)?,
            "Source library changed during import"
        );
        project.reclaim()?;
        project.checkpoint()?;
        drop(project);
        output.as_file().sync_all()?;
        output.persist_noclobber(dest)?;
        #[cfg(unix)]
        File::open(parent)?.sync_all()?;
        Ok(())
    }

    fn reclaim(&self) -> Result<()> {
        self.rt.block_on(async {
            let row = self.db.query("SELECT pending FROM cleanup", ()).await?
                .next().await?.context("Missing cleanup state")?;
            if row.get::<i64>(0)? != 0 {
                // Deferred revisions can still reference downloaded chunks
                // whose piece rows are created only when the revision lands.
                // Leave cleanup pending until those revisions are resolved.
                if self.sync_endpoint.is_some() && self.db.query("SELECT 1 FROM sync_deferred LIMIT 1", ())
                    .await?.next().await?.is_some() {
                    return Ok(());
                }
                let retain_pending = if self.sync_endpoint.is_some() {
                    "AND NOT EXISTS (SELECT 1 FROM sync_change WHERE sync_change.digest=piece.payload)"
                } else { "" };
                self.db.execute_batch(&format!(
                    "BEGIN;
                     DELETE FROM piece WHERE NOT EXISTS (
                         SELECT 1 FROM entry WHERE entry.digest = piece.payload AND entry.kind = 'binary'
                     ) {retain_pending};
                     DELETE FROM chunk WHERE NOT EXISTS (
                         SELECT 1 FROM piece WHERE piece.digest = chunk.digest
                     );
                     UPDATE cleanup SET pending = 0;
                     COMMIT;"
                )).await?;
            }
            Ok(())
        })
    }

    fn header(&self) -> Result<(String, i64, i64)> {
        self.rt.block_on(async {
            let row = self
                .db
                .query(
                    "SELECT uuid,revision,(SELECT count(*) FROM entry) FROM project",
                    (),
                )
                .await?
                .next()
                .await?
                .context("Missing project header")?;
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
    }

    fn checkpoint(&self) -> Result<()> {
        // A media reader holds a read transaction only while fetching one chunk.
        self.checkpoint_with_timeout(Duration::from_secs(3))
    }

    fn checkpoint_with_timeout(&self, timeout: Duration) -> Result<()> {
        let deadline = Instant::now() + timeout;
        loop {
            let status = self.rt.block_on(async {
                let mut rows = self.db.query("PRAGMA wal_checkpoint(TRUNCATE)", ()).await?;
                let row = rows.next().await?.context("Missing checkpoint status")?;
                Ok::<_, anyhow::Error>(row.get::<i64>(0)? == 0 && row.get::<i64>(1)? == 0)
            });
            match status {
                Ok(true) => return Ok(()),
                Err(error)
                    if !matches!(
                        error.downcast_ref::<turso::Error>(),
                        Some(turso::Error::Busy(_) | turso::Error::BusySnapshot(_))
                    ) =>
                {
                    return Err(error);
                }
                _ if Instant::now() >= deadline => {
                    bail!("Project checkpoint is busy. Keep the project and its journal together.")
                }
                _ => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }

    fn apply(
        &self,
        root: &Path,
        old: &BTreeMap<String, Stamp>,
        new: &BTreeMap<String, Stamp>,
        moves: &HashMap<String, String>,
    ) -> Result<bool> {
        if old == new {
            return Ok(false);
        }
        self.rt.block_on(async {
            // Immutable chunks can be staged in bounded batches before publishing the entry tree.
            let mut cleanup_pending = false;
            let mut updates = Vec::new();
            for (name, stamp) in new {
                if old.get(name) == Some(stamp) {
                    continue;
                }
                let mut stored_size = stamp.size;

                let mut digest = None;
                let kind = if stamp.directory {
                    "directory"
                } else {
                    let path = root.join(name);
                    let text = path
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| {
                            ["md", "mdx", "canvas", "toml", "json", "txt"]
                                .iter()
                                .any(|e| ext.eq_ignore_ascii_case(e))
                        })
                        && stamp.size <= MAX_TEXT;
                    let source = if text {
                        String::from_utf8(fs::read(&path)?).ok()
                    } else {
                        None
                    };
                    if let Some(s) = &source {
                        digest = Some(format!("{:x}", Sha256::digest(s.as_bytes())));
                        "text"
                    } else {
                        let marker = if self.marker.is_some() && stamp.size < 256 {
                            fs::read_to_string(&path).ok()
                        } else {
                            None
                        };
                        if let Some((hash, size)) = marker
                            .as_deref()
                            .and_then(|value| self.media_reference(value))
                        {
                            digest = Some(hash.to_owned());
                            stored_size = size;
                        } else {
                            if !cleanup_pending {
                                self.db
                                    .execute("UPDATE cleanup SET pending=1 WHERE pending=0", ())
                                    .await?;
                                cleanup_pending = true;
                            }
                            digest = Some(self.stage_payload(&path, stamp.size).await?);
                        }
                        "binary"
                    }
                };
                updates.push((name, stamp, kind, digest, stored_size));
            }
            self.db.execute("BEGIN IMMEDIATE", ()).await?;
            let result = async {
                let mut renames = HashMap::<&String, &String>::new();
                if self.sync_endpoint.is_some() {
                    for (to, from) in moves {
                        if !is_drawing(from)
                            && old.contains_key(from)
                            && !new.contains_key(from)
                            && new.contains_key(to)
                            && !old.contains_key(to)
                        {
                            renames.insert(to, from);
                        }
                    }
                    let explicit: HashSet<_> = renames.values().copied().collect();
                    let mut removed = HashMap::new();
                    for (name, stamp) in old
                        .iter()
                        .filter(|(name, _)| !new.contains_key(*name) && !explicit.contains(*name))
                        // A drawing's path is its identity, so it is never moved.
                        .filter(|(name, _)| !is_drawing(name))
                    {
                        if let Some(identity) = stamp.identity {
                            removed
                                .entry(identity)
                                .and_modify(|v| *v = None)
                                .or_insert(Some(name));
                        }
                    }
                    let mut added = HashMap::new();
                    for (name, stamp) in new.iter().filter(|(name, _)| {
                        !old.contains_key(*name) && !renames.contains_key(*name)
                    }) {
                        if let Some(identity) = stamp.identity {
                            added
                                .entry(identity)
                                .and_modify(|v| *v = None)
                                .or_insert(Some(name));
                        }
                    }
                    for (identity, name) in added {
                        if let (Some(name), Some(Some(previous))) = (name, removed.get(&identity)) {
                            renames.insert(name, *previous);
                        }
                    }
                }
                let moved: HashSet<_> = renames.values().copied().collect();
                for name in old.keys().filter(|n| !new.contains_key(*n)) {
                    if !cleanup_pending {
                        self.db
                            .execute("UPDATE cleanup SET pending=1 WHERE pending=0", ())
                            .await?;
                        cleanup_pending = true;
                    }
                    if !moved.contains(name) {
                        self.journal(name, name, true).await?;
                    }
                    self.db
                        .execute("DELETE FROM entry WHERE path=?", [name.as_str()])
                        .await?;
                }
                for (name, st, kind, digest, stored_size) in updates {
                    // A text file can replace binary content at the same path.
                    // Ordinary text edits need no attachment sweep on reopen.
                    if !cleanup_pending && old.get(name).is_some_and(|stamp| !stamp.directory) {
                        self.db
                            .execute(
                                "UPDATE cleanup SET pending=1 WHERE pending=0 AND EXISTS
                             (SELECT 1 FROM entry WHERE path=? AND kind='binary')",
                                [name.as_str()],
                            )
                            .await?;
                    }
                    let source = if kind == "text" {
                        let source = fs::read_to_string(root.join(name))?;
                        ensure!(
                            source.len() as u64 == stored_size
                                && Some(format!("{:x}", Sha256::digest(source.as_bytes())))
                                    == digest,
                            "Source changed while saving {name}"
                        );
                        storage::encode_text(source)?
                    } else {
                        turso::Value::Null
                    };
                    self.db
                        .execute(
                            "INSERT OR REPLACE INTO entry VALUES(?,?,?,?,?,?)",
                            params![
                                name.as_str(),
                                kind,
                                st.modified_ns,
                                i64::try_from(stored_size)?,
                                digest,
                                source
                            ],
                        )
                        .await?;
                    self.journal(name, renames.get(name).copied().unwrap_or(name), false)
                        .await?;
                }
                self.db
                    .execute("UPDATE project SET revision=revision+1", ())
                    .await?;
                self.db.execute("COMMIT", ()).await?;
                Ok::<_, anyhow::Error>(())
            }
            .await;
            if result.is_err() {
                let _ = self.db.execute("ROLLBACK", ()).await;
            }
            result
        })?;
        Ok(true)
    }

    async fn stage_payload(&self, path: &Path, size: u64) -> Result<String> {
        let mut file = File::open(path)?;
        let mut hash = Sha256::new();
        let mut pieces = Vec::new();
        let mut remaining = size;
        while remaining > 0 {
            self.db.execute("BEGIN", ()).await?;
            let batch = async {
                for _ in 0..8 {
                    if remaining == 0 {
                        break;
                    }
                    let count = remaining.min(CHUNK as u64) as usize;
                    let mut buf = vec![0; count];
                    file.read_exact(&mut buf)?;
                    hash.update(&buf);
                    let digest = format!("{:x}", Sha256::digest(&buf));
                    self.db
                        .execute(
                            "INSERT OR IGNORE INTO chunk VALUES(?,?)",
                            params![digest.as_str(), buf],
                        )
                        .await?;
                    pieces.push(digest);
                    remaining -= count as u64;
                }
                self.db.execute("COMMIT", ()).await?;
                Ok::<_, anyhow::Error>(())
            }
            .await;
            if batch.is_err() {
                let _ = self.db.execute("ROLLBACK", ()).await;
            }
            batch?;
        }
        ensure!(file.read(&mut [0])? == 0, "Attachment grew during import");
        let digest = format!("{:x}", hash.finalize());
        self.db.execute("BEGIN", ()).await?;
        let result = async {
            for (i, piece) in pieces.iter().enumerate() {
                self.db
                    .execute(
                        "INSERT OR IGNORE INTO piece VALUES(?,?,?)",
                        params![digest.as_str(), i as i64, piece.as_str()],
                    )
                    .await?;
            }
            self.db.execute("COMMIT", ()).await?;
            Ok::<_, anyhow::Error>(())
        }
        .await;
        if result.is_err() {
            let _ = self.db.execute("ROLLBACK", ()).await;
        }
        result?;
        Ok(digest)
    }

    #[cfg(test)]
    pub(crate) fn read_range(
        &self,
        name: &str,
        offset: u64,
        length: u64,
        output: &mut impl Write,
    ) -> Result<()> {
        self.rt.block_on(async {
            let mut rows = self
                .db
                .query(
                    "SELECT size,digest FROM entry WHERE path=? AND kind='binary'",
                    [name],
                )
                .await?;
            let row = rows.next().await?.context("Missing attachment")?;
            let size = u64::try_from(row.get::<i64>(0)?)?;
            let end = offset.checked_add(length).context("Range overflow")?;
            ensure!(end <= size, "Range outside attachment");
            copy_bytes(&self.db, &row.get::<String>(1)?, offset, end, output).await
        })
    }

    fn extract(&self, root: &Path, live: bool) -> Result<()> {
        self.rt
            .block_on(self.extract_entries(root, live, Selection::All, None, None))
    }

    async fn extract_entries(
        &self,
        root: &Path,
        live: bool,
        selection: Selection<'_>,
        mut sources: Option<&mut BTreeMap<PathBuf, String>>,
        mut initial: Option<&mut InitialNotes>,
    ) -> Result<()> {
        // Keep database reads and directory creation in order. Only independent
        // text writes run in parallel, and all finish before publishing the tree.
        let mut texts = Vec::new();
        let mut pending_bytes = 0;
        let mut budget = 32 * 1024 * 1024;
        let mut rows =
            match selection {
                Selection::One(path) => self
                    .db
                    .query(
                        "SELECT path,kind,size,modified_ns,digest,source FROM entry WHERE path=?",
                        [path],
                    )
                    .await?,
                Selection::All | Selection::Deferred(_) => self
                    .db
                    .query(
                        "SELECT path,kind,size,modified_ns,digest,source FROM entry ORDER BY path",
                        (),
                    )
                    .await?,
            };
        let mut last_parent = root.to_owned();
        while let Some(row) = rows.next().await? {
            let name = row.get::<String>(0)?;
            validate_path(&name)?;
            if let Selection::Deferred(library) = selection
                && !library.deferred.contains(&library.root.join(&name))
            {
                continue;
            }
            let dest = root.join(&name);
            let kind = row.get::<String>(1)?;
            if kind == "directory" {
                fs::create_dir_all(&dest)?;
                last_parent = dest;
                continue;
            }
            let parent = dest.parent().context("Missing entry parent")?;
            if parent != last_parent {
                fs::create_dir_all(parent)?;
                last_parent = parent.to_owned();
            }
            let size = u64::try_from(row.get::<i64>(2)?)?;
            let expected = row.get::<String>(4)?;
            if kind == "text" {
                let source = storage::decode_text(row.get_value(5)?, size)
                    .with_context(|| format!("Invalid text entry {}", dest.display()))?;
                if let Some(notes) = initial.as_deref_mut()
                    && notes.can_defer(&name, source.len())
                {
                    ensure!(
                        source.len() as u64 == size
                            && castle_sync::digest(source.as_bytes()) == expected,
                        "Project entry integrity check failed for {name}"
                    );
                    notes.insert(dest, source, row.get(3)?)?;
                    continue;
                }
                pending_bytes += source.len();
                texts.push(TextFile {
                    dest,
                    source,
                    size,
                    expected,
                    modified_ns: row.get(3)?,
                });
                if texts.len() == 512 || pending_bytes >= 2 * 1024 * 1024 {
                    write_text_batch(&mut texts, sources.as_deref_mut(), &mut budget)?;
                    pending_bytes = 0;
                }
                continue;
            }
            ensure!(kind == "binary", "Unknown project entry type");
            let media_path = dest.to_str().unwrap_or("");
            if live
                && (media::mime(media_path).is_some()
                    || self.defer_images && media::is_image(media_path) && size >= 64 * 1024)
            {
                write!(
                    File::create_new(&dest)?,
                    "{} {expected} {size}",
                    self.marker.as_deref().context("Missing session marker")?
                )?;
                continue;
            }
            let mut writer = HashWriter::create(&dest)?;
            copy_bytes(&self.db, &expected, 0, size, &mut writer).await?;
            writer.finish(&dest, size, &expected, row.get(3)?)?;
        }
        write_text_batch(&mut texts, sources, &mut budget)
    }

    pub fn export(&self, dest: &Path) -> Result<()> {
        let parent = destination_parent(dest)?;
        let staging = tempfile::tempdir_in(&parent)?;
        self.extract(staging.path(), false)?;
        #[cfg(any(
            target_vendor = "apple",
            target_os = "linux",
            target_os = "android",
            target_os = "redox"
        ))]
        rustix::fs::renameat_with(
            rustix::fs::CWD,
            staging.path(),
            rustix::fs::CWD,
            dest,
            rustix::fs::RenameFlags::NOREPLACE,
        )?;
        #[cfg(not(any(
            target_vendor = "apple",
            target_os = "linux",
            target_os = "android",
            target_os = "redox"
        )))]
        fs::rename(staging.path(), dest)?;
        #[cfg(unix)]
        File::open(parent)?.sync_all()?;
        Ok(())
    }
}

struct TextFile {
    dest: PathBuf,
    source: String,
    size: u64,
    expected: String,
    modified_ns: i64,
}

impl TextFile {
    fn write(&self) -> Result<()> {
        let mut writer = HashWriter::create(&self.dest)?;
        writer.write_all(self.source.as_bytes())?;
        writer.finish(&self.dest, self.size, &self.expected, self.modified_ns)
    }
}

fn write_text_batch(
    files: &mut Vec<TextFile>,
    sources: Option<&mut BTreeMap<PathBuf, String>>,
    budget: &mut usize,
) -> Result<()> {
    if files.len() < 128 {
        files.iter().try_for_each(TextFile::write)?;
    } else if let Some(error) = files
        .par_iter()
        .with_min_len(64)
        .find_map_first(|file| file.write().err())
    {
        return Err(error);
    }
    // Only the first compilation consumes these strings. Fill its cache
    // in database order and let the compiler read remaining files normally.
    if let Some(sources) = sources {
        for file in files.drain(..) {
            if file.source.len() <= *budget
                && matches!(
                    file.dest.extension().and_then(|ext| ext.to_str()),
                    Some("md" | "mdx")
                )
            {
                *budget -= file.source.len();
                sources.insert(file.dest, file.source);
            }
        }
    } else {
        files.clear();
    }
    Ok(())
}

struct HashWriter {
    out: File,
    hash: Sha256,
}

impl HashWriter {
    fn create(dest: &Path) -> Result<Self> {
        Ok(Self {
            out: File::create_new(dest)?,
            hash: Sha256::new(),
        })
    }

    fn finish(self, dest: &Path, size: u64, expected: &str, modified_ns: i64) -> Result<()> {
        ensure!(
            format!("{:x}", self.hash.finalize()) == expected && self.out.metadata()?.len() == size,
            "Project entry integrity check failed for {}",
            dest.display()
        );
        let duration = Duration::from_nanos(modified_ns.unsigned_abs());
        let time = if modified_ns < 0 {
            UNIX_EPOCH - duration
        } else {
            UNIX_EPOCH + duration
        };
        self.out.set_times(FileTimes::new().set_modified(time))?;
        Ok(())
    }
}

impl Write for HashWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.out.write(buf)?;
        self.hash.update(&buf[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

fn destination_parent(path: &Path) -> Result<PathBuf> {
    ensure!(
        !path.try_exists()?,
        "Destination already exists: {}",
        path.display()
    );
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .context("Missing destination directory")
}

/// A project and its private working tree for file-based editors.
pub struct Library {
    pending_checkpoint: Option<PendingCheckpoint>,
    upload_requested: bool,
    sync_revision: u64,
    cloud_error: Option<String>,
    server: Option<media::MediaServer>,
    root: PathBuf,
    project: Project,
    _directory: tempfile::TempDir,
    known: BTreeMap<String, Stamp>,
    deferred: std::collections::BTreeSet<PathBuf>,
    deferred_folders: HashMap<PathBuf, usize>,
    images: Option<std::sync::Arc<session::Images>>,
    moves: HashMap<String, String>,
}

/// A preflight scan of the private working tree, valid for one file edit.
pub struct LiveFileScan {
    root: PathBuf,
    // None means every entry was checked against the committed tree in place.
    entries: Option<BTreeMap<String, Stamp>>,
}

struct PendingCheckpoint {
    warning: String,
    retry_at: Instant,
}

impl Library {
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_mode(path, false, false, None, None)
    }
    pub fn open_live(path: &Path) -> Result<Self> {
        Self::open_mode(path, true, true, None, None)
    }
    pub fn open_for_compilation(path: &Path) -> Result<Self> {
        Self::open_mode(path, true, false, None, None)
    }
    /// Hand off the verified Markdown only for the initial compilation,
    /// before the working directory is exposed to editors or sync.
    pub fn open_live_with_sources(path: &Path) -> Result<(Self, BTreeMap<PathBuf, String>)> {
        let mut sources = BTreeMap::new();
        let library = Self::open_mode(path, true, true, Some(&mut sources), None)?;
        Ok((library, sources))
    }

    /// The last committed state, before any uncommitted working file edits.
    pub fn committed_files(
        &self,
    ) -> impl Iterator<Item = (&Path, Option<(u64, std::time::SystemTime)>)> {
        self.known
            .iter()
            .map(|(name, stamp)| (Path::new(name), stamp.file_info()))
    }

    fn open_mode(
        path: &Path,
        defer_media: bool,
        live: bool,
        sources: Option<&mut BTreeMap<PathBuf, String>>,
        mut initial: Option<&mut InitialNotes>,
    ) -> Result<Self> {
        ensure!(is_project(path), "Choose a valid .castle project file");
        let mut project = Project::open(path)?;
        if defer_media {
            project.marker = Some(project.nonce()?);
        }
        let server = if live {
            Some(media::MediaServer::start(
                project.database.clone(),
                project.nonce()?,
            )?)
        } else {
            None
        };
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let images = if let Some(notes) = initial.as_deref_mut() {
            notes.prepare(&project)?;
            project.defer_images = true;
            Some(session::Images::new(&project, &root)?)
        } else {
            None
        };
        project.rt.block_on(project.extract_entries(
            &root,
            defer_media,
            Selection::All,
            sources,
            initial.as_deref_mut(),
        ))?;
        let deferred: std::collections::BTreeSet<PathBuf> = initial
            .map(|notes| notes.modified.keys().cloned().collect())
            .unwrap_or_default();
        let mut deferred_folders = HashMap::new();
        for path in &deferred {
            *deferred_folders
                .entry(path.parent().unwrap().to_owned())
                .or_default() += 1;
        }
        let known = scan(&root)?;
        Ok(Self {
            pending_checkpoint: None,
            server,
            cloud_error: None,
            upload_requested: false,
            sync_revision: 0,
            root,
            project,
            _directory: dir,
            known,
            deferred,
            deferred_folders,
            images,
            moves: HashMap::new(),
        })
    }
    /// Stage an original media file and publish a project-relative link in one edit.
    pub fn add_media(&mut self, source: &Path) -> Result<String> {
        let name = source
            .file_name()
            .and_then(|s| s.to_str())
            .context("Choose a media file")?;
        validate_path(name)?;
        let image = media::is_image(name);
        ensure!(
            image || media::mime(name).is_some(),
            "Unsupported image, audio or video format"
        );
        let project = &self.project;
        let size = source.metadata()?.len();
        ensure!(source.is_file(), "Choose a regular file");
        let relative = format!("assets/{name}");
        let directory = self.root.join("assets");
        fs::create_dir_all(&directory)?;
        let dest = self.root.join(&relative);
        ensure!(!dest.try_exists()?, "An attachment already uses {relative}");
        let marker = project
            .marker
            .as_deref()
            .context("Open a live project to add media")?;
        // The image renderer reads a local file, while playback uses the
        // streaming server. Keep images materialized just as extract() does.
        if image {
            let mut file = tempfile::NamedTempFile::new_in(&directory)?;
            std::io::copy(&mut fs::File::open(source)?, &mut file)?;
            file.persist_noclobber(&dest)?;
            self.commit_created_file(&relative)?;
            return Ok(relative);
        }
        project
            .rt
            .block_on(project.db.execute("UPDATE cleanup SET pending=1", ()))?;
        let digest = project.rt.block_on(project.stage_payload(source, size))?;
        let mut file = tempfile::NamedTempFile::new_in(&directory)?;
        write!(file, "{marker} {digest} {size}")?;
        file.persist_noclobber(&dest)?;
        self.commit_created_file(&relative)?;
        Ok(relative)
    }

    /// The canvas, sheet and settings editors publish by atomic replacement.
    /// An open handle retains the prior contents without copying them on
    /// successful saves. Only roll back the file owned by this command.
    pub fn commit_replacement<T>(
        &mut self,
        relative: &str,
        replace: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        validate_path(relative)?;
        let path = self.root.join(relative);
        let original = if path.try_exists()? {
            ensure!(
                path.canonicalize()? == path && path.is_file(),
                "Invalid file to replace"
            );
            Some(File::open(&path)?)
        } else {
            None
        };
        let result = replace()?;
        self.commit_file(&path, original)?;
        Ok(result)
    }

    pub fn commit_created_file(&mut self, relative: &str) -> Result<()> {
        validate_path(relative)?;
        self.commit_file(&self.root.join(relative), None)
    }

    fn commit_file(&mut self, path: &Path, original: Option<File>) -> Result<()> {
        let written = path.symlink_metadata()?;
        ensure!(
            written.is_file() && path.canonicalize()? == path,
            "Invalid project file"
        );
        let identity = file_identity::read(path, &written)?;
        if let Err(error) = self.commit_live_edit() {
            let current = path.symlink_metadata()?;
            ensure!(
                current.is_file()
                    && identity == file_identity::read(path, &current)?
                    && written.modified()? == current.modified()?
                    && written.len() == current.len(),
                "File changed during a failed save: {error:#}"
            );
            if let Some(mut original) = original {
                let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
                std::io::copy(&mut original, &mut temp)?;
                temp.as_file()
                    .set_permissions(original.metadata()?.permissions())?;
                temp.persist(path)?;
            } else {
                fs::remove_file(path)?;
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn save_copy(&mut self, dest: &Path) -> Result<()> {
        self.commit()?;
        self.project.publish_copy(dest)
    }
    pub fn media_base(&self) -> Option<&str> {
        self.server.as_ref().map(|s| s.base.as_str())
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn identity(&self) -> &Path {
        &self.project.path
    }
    pub fn commit(&mut self) -> Result<()> {
        self.commit_changes()?;
        self.checkpoint()
    }

    /// Once the transaction succeeds, replaying the edit could create a
    /// duplicate task or toggle a checkbox twice. Only retry the checkpoint.
    pub fn commit_live_edit(&mut self) -> Result<()> {
        self.commit_changes()?;
        self.try_live_checkpoint(Duration::from_millis(100));
        Ok(())
    }

    /// Let the editor check its published catalog during the project scan.
    pub fn scan_live_files(
        &self,
        inspect: impl FnMut(&Path, &fs::Metadata),
    ) -> Result<LiveFileScan> {
        Ok(LiveFileScan {
            root: self.root.clone(),
            entries: Some(scan_with(&self.root, inspect)?),
        })
    }

    /// Synchronously check both the committed tree and the editor's last
    /// published snapshot without allocating another tree. A directory has no
    /// file length or modification time. Any uncertainty needs a normal scan.
    pub fn unchanged_live_files(
        &self,
        mut inspect: impl FnMut(&Path, Option<(u64, std::time::SystemTime)>) -> bool,
    ) -> Option<LiveFileScan> {
        if !self.moves.is_empty() {
            return None;
        }
        let mut count = 0;
        let mut check = |path: &Path, stamp: &Stamp| {
            let Ok(relative) = path.strip_prefix(&self.root) else {
                return false;
            };
            let Some(name) = relative.to_str() else {
                return false;
            };
            #[cfg(windows)]
            let name = &*name.replace('\\', "/");
            if self.known.get(name) != Some(stamp) {
                return false;
            }
            count += 1;
            inspect(path, stamp.file_info())
        };
        #[cfg(target_vendor = "apple")]
        bulk_metadata::visit(&self.root, &mut check)?;
        #[cfg(not(target_vendor = "apple"))]
        for item in WalkDir::new(&self.root).min_depth(1) {
            let item = item.ok()?;
            if !check(item.path(), &Stamp::read(item.path()).ok()?) {
                return None;
            }
        }
        (count == self.known.len()).then(|| LiveFileScan {
            root: self.root.clone(),
            entries: None,
        })
    }

    /// Only the command's file may have changed since preflight. If another
    /// edit was already pending, rediscover the full transaction as usual.
    pub fn commit_live_file(&mut self, scan: LiveFileScan, file: Option<&Path>) -> Result<()> {
        ensure!(scan.root == self.root, "Scan belongs to another library");
        let relative = file
            .map(|file| project_path(&self.root, file))
            .transpose()?;
        if !self.moves.is_empty() {
            return self.commit_live_edit();
        }
        if let Some(mut entries) = scan.entries {
            if let Some(path) = &relative {
                // A new path is scanned after creation, a replacement before writing.
                if !entries.contains_key(path) {
                    return self.commit_live_edit();
                }
                if !self.known.contains_key(path) {
                    entries.remove(path);
                }
            }
            if entries != self.known {
                return self.commit_live_edit();
            }
        } else if relative
            .as_ref()
            .is_some_and(|path| !self.known.contains_key(path))
        {
            return self.commit_live_edit();
        }
        if let (Some(file), Some(relative)) = (file, relative) {
            let stamp = Stamp::read(file)?;
            ensure!(
                !stamp.directory && file.canonicalize()? == file,
                "Invalid project file"
            );
            // With no moves, additions of parents or external writes, the
            // transaction's entire diff consists of the one file.
            let mut old = BTreeMap::new();
            if let Some(previous) = self.known.get(&relative) {
                old.insert(relative.clone(), previous.clone());
            }
            let new = BTreeMap::from([(relative.clone(), stamp.clone())]);
            if self.project.apply(&self.root, &old, &new, &self.moves)?
                && self.project.sync_endpoint.is_some()
            {
                self.request_upload();
            }
            self.known.insert(relative, stamp);
        }
        self.try_live_checkpoint(Duration::from_millis(100));
        Ok(())
    }

    pub fn checkpoint_warning(&self) -> Option<&str> {
        self.pending_checkpoint
            .as_ref()
            .map(|pending| pending.warning.as_str())
    }

    pub fn checkpoint_deadline(&self) -> Option<Instant> {
        self.pending_checkpoint
            .as_ref()
            .map(|pending| pending.retry_at)
    }

    /// Called by both live session loops, including when there are no edits.
    pub fn retry_checkpoint(&mut self) {
        if self
            .pending_checkpoint
            .as_ref()
            .is_some_and(|pending| Instant::now() >= pending.retry_at)
        {
            // A busy reader must not stall the session loop on every retry.
            self.try_live_checkpoint(Duration::ZERO);
        }
    }

    fn try_live_checkpoint(&mut self, timeout: Duration) {
        self.pending_checkpoint =
            self.project
                .checkpoint_with_timeout(timeout)
                .err()
                .map(|error| PendingCheckpoint {
                    warning: format!(
                        "Changes saved. Castle will retry the checkpoint automatically. {error:#}"
                    ),
                    retry_at: Instant::now() + Duration::from_millis(500),
                });
    }

    /// Atomic replacement can change the file ID before a rename. Keep the
    /// original committed path through chained moves, including a move back.
    pub fn record_move(&mut self, from: &str, to: &str) {
        if self.project.sync_endpoint.is_some() {
            let original = self.moves.remove(from).unwrap_or_else(|| from.to_owned());
            if original != to && self.known.contains_key(&original) {
                self.moves.insert(to.to_owned(), original);
            }
        }
    }

    /// Commit the database transaction before checkpointing. Callers that
    /// roll back working files must distinguish these two failure points.
    fn commit_changes(&mut self) -> Result<()> {
        let current = scan(&self.root)?;
        self.commit_scanned(current)
    }

    fn commit_scanned(&mut self, current: BTreeMap<String, Stamp>) -> Result<()> {
        // A newly created working path cannot silently replace a virtual file.
        if !self.deferred.is_empty() {
            for name in current
                .keys()
                .filter(|name| !self.known.contains_key(*name))
            {
                ensure!(
                    !self.deferred.contains(&self.root.join(name)),
                    "Working file conflicts with a stored note: {name}"
                );
            }
        }
        if self
            .project
            .apply(&self.root, &self.known, &current, &self.moves)?
            && self.project.sync_endpoint.is_some()
        {
            self.request_upload();
        }
        self.moves.clear();
        self.known = current;
        Ok(())
    }

    pub fn checkpoint(&mut self) -> Result<()> {
        self.project.checkpoint()?;
        self.pending_checkpoint = None;
        Ok(())
    }
}
async fn copy_bytes(
    db: &Connection,
    digest: &str,
    mut pos: u64,
    end: u64,
    out: &mut impl Write,
) -> Result<()> {
    while pos < end {
        let ordinal = pos / CHUNK as u64;
        let row=db.query("SELECT piece.digest,chunk.bytes FROM piece LEFT JOIN chunk ON chunk.digest=piece.digest WHERE piece.payload=? AND piece.ordinal=?",params![digest,ordinal as i64]).await?.next().await?.context("Missing attachment manifest")?;
        let bytes = match row.get::<Option<Vec<u8>>>(1)? {
            Some(bytes) => bytes,
            None => sync::fetch_chunk(db, &row.get::<String>(0)?).await?,
        };
        let start = (pos % CHUNK as u64) as usize;
        let count = (end - pos).min((CHUNK - start) as u64) as usize;
        out.write_all(
            bytes
                .get(start..start + count)
                .context("Incomplete project chunk")?,
        )?;
        pos += count as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
