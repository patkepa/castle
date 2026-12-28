//! Durable local mutations. Operation IDs are also entry versions, so a client
//! can queue dependent writes while disconnected from the service.
use super::*;

impl Project {
    pub fn sync_endpoint(&self) -> Result<Option<String>> {
        if !self.sync_enabled {
            return Ok(None);
        }
        self.rt.block_on(async {
            let row = self
                .db
                .query("SELECT endpoint FROM sync_state WHERE singleton=1", ())
                .await?
                .next()
                .await?
                .context("Missing sync configuration")?;
            Ok(Some(row.get(0)?))
        })
    }

    pub fn enable_sync(&mut self, endpoint: &str) -> Result<()> {
        ensure!(
            Client::valid_endpoint(endpoint),
            "Pair with an Iroh host first"
        );
        if let Some(existing) = self.sync_endpoint()? {
            ensure!(
                existing == endpoint,
                "Project already belongs to another endpoint"
            );
            return self.checkpoint();
        }
        self.rt.block_on(async {
            self.db.execute("BEGIN IMMEDIATE", ()).await?;
            let result = async {
                self.db.execute_batch(include_str!("sync.sql")).await?;
                self.db.execute("INSERT INTO sync_state(singleton,endpoint) VALUES(1,?)", [endpoint]).await?;
                self.db.execute("INSERT INTO sync_entry SELECT path,lower(hex(randomblob(16))),lower(hex(randomblob(16))) FROM entry", ()).await?;
                let mut rows = self.db.query("SELECT path FROM entry", ()).await?;
                let mut drawings = Vec::new();
                while let Some(row) = rows.next().await? {
                    let path = row.get::<String>(0)?;
                    drawings.extend(drawing_identity(&path).map(|identity| (identity, path)));
                }
                drop(rows);
                for (identity, path) in drawings {
                    self.db.execute("UPDATE sync_entry SET identity=? WHERE path=?", params![identity, path]).await?;
                }
                self.db.execute("INSERT INTO sync_change(operation,identity,path,kind,size,digest,source)
                    SELECT s.head,s.identity,e.path,e.kind,e.size,e.digest,e.source FROM entry e JOIN sync_entry s ON s.path=e.path ORDER BY e.path", ()).await?;
                self.db.execute("UPDATE project SET version=2", ()).await?;
                self.db.execute("COMMIT", ()).await?;
                Ok::<_, anyhow::Error>(())
            }.await;
            if result.is_err() { let _ = self.db.execute("ROLLBACK", ()).await; }
            result
        })?;
        self.sync_enabled = true;
        self.checkpoint()
    }

    pub(super) async fn journal(
        &self,
        path: &str,
        previous_path: &str,
        deleted: bool,
    ) -> Result<()> {
        if !self.sync_enabled {
            return Ok(());
        }
        let prior = self
            .db
            .query(
                "SELECT identity,head,EXISTS(SELECT 1 FROM sync_change WHERE operation=head) FROM sync_entry WHERE path=?",
                [previous_path],
            )
            .await?
            .next()
            .await?;
        let (identity, parent, parent_pending) = match prior {
            Some(row) => (
                Some(row.get::<String>(0)?),
                Some(row.get::<String>(1)?),
                row.get::<i64>(2)?,
            ),
            None => (drawing_identity(path), None, 0),
        };
        let row = self
            .db
            .query(
                "SELECT lower(hex(randomblob(16))),coalesce(?,lower(hex(randomblob(16))))",
                params![identity],
            )
            .await?
            .next()
            .await?
            .context("Missing operation identity")?;
        let operation = row.get::<String>(0)?;
        let identity = row.get::<String>(1)?;
        if previous_path != path || deleted {
            self.db
                .execute("DELETE FROM sync_entry WHERE path=?", [previous_path])
                .await?;
        }
        if deleted {
            self.db.execute("INSERT INTO sync_change(operation,identity,parent,parent_pending,path,kind,size) VALUES(?,?,?,?,?,'deleted',0)",
                params![operation,identity,parent,parent_pending,path]).await?;
        } else {
            self.db.execute("INSERT INTO sync_change(operation,identity,parent,parent_pending,path,kind,size,digest,source)
                SELECT ?,?,?,?,path,kind,size,digest,source FROM entry WHERE path=?",
                params![operation.as_str(),identity.as_str(),parent,parent_pending,path]).await?;
            self.db
                .execute(
                    "INSERT OR REPLACE INTO sync_entry(path,identity,head) VALUES(?,?,?)",
                    params![path, identity, operation],
                )
                .await?;
        }
        Ok(())
    }
}

use base64::{Engine, engine::general_purpose::STANDARD};
use castle_sync::{
    Change, Client, Content, Entry, Request, Revision, drawing_identity, validate_change,
};

/// Visible effect after reconciling local writes and deferred server heads.
#[derive(Debug, PartialEq, Eq)]
pub enum SyncUpdate {
    Unchanged,
    ReplacedFile(String),
    Rebuilt,
}

impl Project {
    pub fn project_id(&self) -> Result<String> {
        self.rt.block_on(self.header_id())
    }

    /// Initialize an empty replica in staging so failed downloads never expose a partial file.
    pub fn download(client: &Client, id: &str, dest: &Path) -> Result<()> {
        ensure!(castle_sync::valid_id(id, 32), "Invalid project ID");
        let parent = destination_parent(dest)?;
        let dir = tempfile::tempdir_in(&parent)?;
        let file = tempfile::NamedTempFile::new_in(dir.path())?;
        let mut p = Self::connect(file.path(), true)?;
        p.rt.block_on(p.db.execute("UPDATE project SET uuid=?", [id]))?;
        p.enable_sync(client.endpoint())?;
        let mut after = 0;
        let mut boundary = None;
        loop {
            let page: castle_sync::SnapshotPage = client.call(&Request::SnapshotPage {
                project: id.to_owned(),
                through: boundary,
                after,
            })?;
            ensure!(
                boundary.is_none_or(|b| b == page.through),
                "Snapshot changed during download"
            );
            boundary = Some(page.through);
            if page.revisions.is_empty() {
                p.rt.block_on(p.db.execute("UPDATE sync_state SET cursor=?", [page.through]))?;
                break;
            }
            ensure!(
                page.revisions[0].cursor > after
                    && page.revisions.windows(2).all(|p| p[1].cursor > p[0].cursor)
                    && page.revisions.last().unwrap().cursor <= page.through,
                "Invalid snapshot page"
            );
            after = page.revisions.last().unwrap().cursor;
            p.receive(client, id, &page.revisions)?;
        }
        let mut after = 0;
        loop {
            let page: castle_sync::ConflictPage<Revision> = client.call(&Request::Conflicts {
                project: id.into(),
                after,
                revisions_only: true,
            })?;
            ensure!(!page.more || !page.items.is_empty(), "Empty conflict page");
            for rev in page.items {
                ensure!(
                    rev.cursor > after && rev.conflict,
                    "Invalid conflict revision"
                );
                after = rev.cursor;
                p.rt.block_on(p.db.execute(
                    "INSERT OR IGNORE INTO sync_conflict VALUES(?,?,?)",
                    params![
                        rev.change.operation.as_str(),
                        serde_json::to_string(&rev)?,
                        rev.task_id()
                    ],
                ))?;
            }
            if !page.more {
                break;
            }
        }
        p.exchange(client)?;
        p.checkpoint()?;
        drop(p);
        file.as_file().sync_all()?;
        file.persist_noclobber(dest)?;
        #[cfg(unix)]
        File::open(parent)?.sync_all()?;
        Ok(())
    }

    pub fn publish(&mut self, client: &Client, name: &str) -> Result<()> {
        if let Some(existing) = self.sync_endpoint()? {
            ensure!(
                existing == client.endpoint(),
                "Project belongs to another server"
            );
        }
        let _: bool = client.call(&Request::Create {
            project: self.project_id()?,
            name: name.to_owned(),
        })?;
        self.enable_sync(client.endpoint())?;
        self.exchange(client)
    }

    pub fn upload_pending(&self, client: &Client) -> Result<()> {
        ensure!(
            self.sync_endpoint()?.as_deref() == Some(client.endpoint()),
            "Choose the project's sync server"
        );
        let id = self.project_id()?;
        upload(&self.rt, &self.db, client, &id, &self.uploaded)
    }
    pub fn exchange(&self, client: &Client) -> Result<()> {
        allow_read_only(self.upload_pending(client))?;
        let id = self.project_id()?;
        loop {
            let after = self.rt.block_on(async {
                self.db
                    .query("SELECT cursor FROM sync_state", ())
                    .await?
                    .next()
                    .await?
                    .context("Missing sync state")?
                    .get::<i64>(0)
                    .map_err(anyhow::Error::from)
            })?;
            let page: Vec<Revision> = client.call(&Request::Pull {
                project: id.clone(),
                after,
            })?;
            if page.is_empty() {
                break;
            }
            ensure!(
                page[0].cursor > after && page.windows(2).all(|p| p[1].cursor > p[0].cursor),
                "Invalid server cursor"
            );
            self.receive(client, &id, &page)?;
        }
        self.checkpoint()
    }

    fn receive(&self, client: &Client, id: &str, page: &[Revision]) -> Result<()> {
        if page.is_empty() {
            return Ok(());
        }
        self.rt.block_on(async {
            stage(&self.db, client, id, page).await?;
            self.apply_page(page, None).await
        })?;
        self.checkpoint()
    }

    async fn apply_page(
        &self,
        page: &[Revision],
        worktree: Option<(&Path, &Path)>,
    ) -> Result<SyncUpdate> {
        let mut swapped = None;
        self.db.execute("BEGIN IMMEDIATE", ()).await?;
        let result = async {
            for revision in page {
                let change = &revision.change;
                self.db
                    .execute(
                        "DELETE FROM sync_change WHERE operation=?",
                        [change.operation.as_str()],
                    )
                    .await?;
                if let Some(resolved) = &change.resolves {
                    self.db
                        .execute(
                            "DELETE FROM sync_conflict WHERE operation=?",
                            [resolved.as_str()],
                        )
                        .await?;
                }
                let encoded = serde_json::to_string(revision)?;
                if revision.conflict {
                    self.db
                        .execute(
                            "INSERT OR IGNORE INTO sync_conflict VALUES(?,?,?)",
                            params![
                                change.operation.as_str(),
                                encoded.as_str(),
                                revision.task_id()
                            ],
                        )
                        .await?;
                }
                self.db
                    .execute(
                        "INSERT OR REPLACE INTO sync_deferred VALUES(?,?,?)",
                        params![change.identity.as_str(), revision.cursor, encoded],
                    )
                    .await?;
            }
            let update = self.materialize_confirmed().await?;
            self.db
                .execute(
                    "UPDATE sync_state SET cursor=?",
                    [page.last().unwrap().cursor],
                )
                .await?;
            // Acknowledgements can release chunks retained by the outbox.
            self.db.execute("UPDATE cleanup SET pending=1", ()).await?;
            if update != SyncUpdate::Unchanged {
                self.db
                    .execute("UPDATE project SET revision=revision+1", ())
                    .await?;
                if let Some((current, staging)) = worktree {
                    // A single replacement can use exactly the same atomic
                    // exchange and rollback as a complete tree, at file scope.
                    let only = match &update {
                        SyncUpdate::ReplacedFile(path) => Some(path.as_str()),
                        _ => None,
                    };
                    self.extract_entries(staging, self.marker.is_some(), only, None)
                        .await?;
                    let paths = match only {
                        Some(path) => (current.join(path), staging.join(path)),
                        None => (current.to_owned(), staging.to_owned()),
                    };
                    reconcile_worktree::exchange(&paths.0, &paths.1)?;
                    swapped = Some(paths);
                }
            }
            self.db.execute("COMMIT", ()).await?;
            Ok::<_, anyhow::Error>(update)
        }
        .await;
        if result.is_err() {
            let _ = self.db.execute("ROLLBACK", ()).await;
            if let Some((current, staging)) = swapped {
                reconcile_worktree::exchange(&current, &staging)?;
            }
        }
        result
    }
    async fn materialize_confirmed(&self) -> Result<SyncUpdate> {
        // A remote rename can arrive while a different local entry still owns
        // its destination. Keep the remote head until that local write settles.
        let mut rows = self
            .db
            .query(
                "SELECT revision FROM sync_deferred WHERE identity NOT IN
                 (SELECT identity FROM sync_change) ORDER BY cursor",
                (),
            )
            .await?;
        let mut ready = Vec::new();
        while let Some(row) = rows.next().await? {
            let revision: Revision = serde_json::from_str(&row.get::<String>(0)?)?;
            ready.push(revision);
        }
        drop(rows);
        if ready.is_empty() {
            return Ok(SyncUpdate::Unchanged);
        }

        // A blocked rename leaves its old path occupied too. Start with local
        // writes and propagate only from those roots so swaps remain possible.
        let mut rows = self.db.query(
            "SELECT s.identity,s.path,e.kind FROM sync_entry s JOIN entry e ON s.path=e.path
             WHERE s.identity IN (SELECT identity FROM sync_change UNION SELECT identity FROM sync_deferred)", ()
        ).await?;
        let candidates: HashSet<_> = ready.iter().map(|r| r.change.identity.as_str()).collect();
        let mut occupied = HashMap::new();
        let mut blocked = Vec::new();
        while let Some(row) = rows.next().await? {
            let identity = row.get::<String>(0)?;
            let location = (row.get::<String>(1)?, row.get::<String>(2)? == "directory");
            if candidates.contains(identity.as_str()) {
                occupied.insert(identity, location);
            } else {
                blocked.push(location);
            }
        }
        drop(rows);
        while let Some((path, directory)) = blocked.pop() {
            ready.retain(|revision| {
                let collision = revision.result.as_ref().is_some_and(|entry| {
                    castle_sync::paths_collide(
                        &path,
                        directory,
                        &entry.path,
                        matches!(entry.content, Content::Directory),
                    )
                });
                if collision && let Some(location) = occupied.remove(&revision.change.identity) {
                    blocked.push(location);
                }
                !collision
            });
        }
        // Acknowledgements usually match the local entry exactly. Advance
        // their heads without touching file timestamps or replacing the tree.
        let mut changed = Vec::new();
        for revision in ready {
            let id = revision.change.identity.as_str();
            self.db
                .execute("DELETE FROM sync_deferred WHERE identity=?", [id])
                .await?;
            let same = match (&revision.result, occupied.get(id)) {
                (None, None) => true,
                (Some(entry), Some((path, _))) if &entry.path == path => {
                    let row = self
                        .db
                        .query(
                            "SELECT kind,size,digest FROM entry WHERE path=?",
                            [path.as_str()],
                        )
                        .await?
                        .next()
                        .await?
                        .context("Missing confirmed entry")?;
                    let kind = row.get::<String>(0)?;
                    match &entry.content {
                        Content::Directory => kind == "directory",
                        Content::Text { source } => {
                            kind == "text"
                                && row.get::<String>(2)? == castle_sync::digest(source.as_bytes())
                        }
                        Content::Binary { size, digest, .. } => {
                            kind == "binary"
                                && row.get::<i64>(1)? == i64::try_from(*size)?
                                && row.get::<String>(2)? == *digest
                        }
                    }
                }
                _ => false,
            };
            if same {
                self.db
                    .execute(
                        "UPDATE sync_entry SET head=? WHERE identity=?",
                        params![revision.change.operation.as_str(), id],
                    )
                    .await?;
                continue;
            }
            for statement in [
                "DELETE FROM entry WHERE path IN (SELECT path FROM sync_entry WHERE identity=?)",
                "DELETE FROM sync_entry WHERE identity=?",
            ] {
                self.db.execute(statement, [id]).await?;
            }
            changed.push(revision);
        }
        // Count actual changes, including heads released from earlier pages.
        // Renames, directory changes and batches must remain atomic as a tree.
        let update = match changed.as_slice() {
            [] => SyncUpdate::Unchanged,
            [revision]
                if let Some(entry) = &revision.result
                    && !matches!(entry.content, Content::Directory)
                    && let Some((old_path, false)) = occupied.get(&revision.change.identity)
                    && *old_path == entry.path =>
            {
                SyncUpdate::ReplacedFile(entry.path.clone())
            }
            _ => SyncUpdate::Rebuilt,
        };
        for revision in changed {
            if let Some(entry) = &revision.result {
                let (kind, size, hash, source) = match &entry.content {
                    Content::Directory => ("directory", 0, None, None),
                    Content::Text { source } => (
                        "text",
                        source.len() as i64,
                        Some(castle_sync::digest(source.as_bytes())),
                        Some(source.as_str()),
                    ),
                    Content::Binary {
                        size,
                        digest,
                        chunks,
                    } => {
                        for (ordinal, chunk) in chunks.iter().enumerate() {
                            self.db
                                .execute(
                                    "INSERT OR IGNORE INTO piece VALUES(?,?,?)",
                                    params![digest.as_str(), ordinal as i64, chunk.as_str()],
                                )
                                .await?;
                        }
                        ("binary", i64::try_from(*size)?, Some(digest.clone()), None)
                    }
                };
                self.db
                    .execute(
                        "INSERT INTO entry VALUES(?,?,?,?,?,?)",
                        params![
                            entry.path.as_str(),
                            kind,
                            revision.accepted_ns,
                            size,
                            hash,
                            source
                        ],
                    )
                    .await?;
                self.db
                    .execute(
                        "INSERT INTO sync_entry VALUES(?,?,?)",
                        params![
                            entry.path.as_str(),
                            revision.change.identity.as_str(),
                            revision.change.operation.as_str()
                        ],
                    )
                    .await?;
            }
        }
        Ok(update)
    }
}

pub(super) async fn pending(db: &Connection, after: i64) -> Result<Option<(i64, Change)>> {
    let Some(row)=db.query("SELECT sequence,operation,identity,parent,path,kind,size,digest,source,parent_pending FROM sync_change WHERE sequence>? ORDER BY sequence LIMIT 1",[after]).await?.next().await? else{return Ok(None)};
    let kind = row.get::<String>(5)?;
    let content = match kind.as_str() {
        "deleted" => None,
        "directory" => Some(Content::Directory),
        "text" => Some(Content::Text {
            source: row.get(8)?,
        }),
        "binary" => {
            let digest = row.get::<String>(7)?;
            let mut rows = db
                .query(
                    "SELECT digest FROM piece WHERE payload=? ORDER BY ordinal",
                    [digest.as_str()],
                )
                .await?;
            let mut chunks = Vec::new();
            while let Some(row) = rows.next().await? {
                chunks.push(row.get(0)?);
            }
            Some(Content::Binary {
                size: u64::try_from(row.get::<i64>(6)?)?,
                digest,
                chunks,
            })
        }
        _ => bail!("Invalid queued change"),
    };
    let path = row.get::<String>(4)?;
    Ok(Some((
        row.get(0)?,
        Change {
            operation: row.get(1)?,
            identity: row.get(2)?,
            parent: row.get(3)?,
            parent_pending: row.get::<i64>(9)? != 0,
            resolves: None,
            entry: content.map(|content| Entry { path, content }),
        },
    )))
}

// Only skip an accepted prefix while its final operation is still queued.
// SQLite can reuse sequence numbers after a page clears the outbox.
pub(super) type Uploaded = std::sync::Arc<std::sync::Mutex<Option<String>>>;

// Only an acknowledgement removes a queued change. A viewer can still
// receive unrelated changes and export their pending work for recovery.
fn allow_read_only(upload: Result<()>) -> Result<()> {
    match upload {
        Err(error) if castle_sync::is_forbidden(&error) => Ok(()),
        result => result,
    }
}

async fn forget_identity(db: &Connection, identity: &str) -> Result<()> {
    let row = db
        .query("SELECT lower(hex(randomblob(16)))", ())
        .await?
        .next()
        .await?
        .context("Missing identity")?;
    let fresh = row.get::<String>(0)?;
    db.execute("BEGIN IMMEDIATE", ()).await?;
    let result = async {
        for statement in [
            "UPDATE sync_change SET identity=? WHERE identity=?",
            "UPDATE sync_entry SET identity=? WHERE identity=?",
        ] {
            db.execute(statement, params![fresh.as_str(), identity])
                .await?;
        }
        db.execute("COMMIT", ()).await?;
        Ok::<_, anyhow::Error>(())
    }
    .await;
    if result.is_err() {
        let _ = db.execute("ROLLBACK", ()).await;
    }
    result
}

fn upload(
    rt: &Runtime,
    db: &Connection,
    client: &Client,
    id: &str,
    uploaded: &Uploaded,
) -> Result<()> {
    let mut last = uploaded
        .lock()
        .map_err(|_| anyhow::anyhow!("Upload worker stopped"))?;
    let mut sequence = rt.block_on(async {
        let row = db
            .query(
                "SELECT sequence FROM sync_change WHERE operation=?",
                [last.as_deref()],
            )
            .await?
            .next()
            .await?;
        Ok::<_, anyhow::Error>(match row {
            Some(row) => row.get::<i64>(0)?,
            None => 0,
        })
    })?;
    while let Some((next, change)) = rt.block_on(pending(db, sequence))? {
        if let Some(Entry {
            content: Content::Binary { chunks, .. },
            ..
        }) = &change.entry
        {
            for batch in chunks.chunks(4096) {
                let missing: Vec<String> = client.call(&Request::MissingChunks {
                    project: id.to_owned(),
                    digests: batch.to_vec(),
                })?;
                for hash in missing {
                    ensure!(batch.contains(&hash), "Unexpected chunk request");
                    let bytes = rt.block_on(async {
                        db.query("SELECT bytes FROM chunk WHERE digest=?", [hash.as_str()])
                            .await?
                            .next()
                            .await?
                            .context("Missing local attachment chunk")?
                            .get::<Vec<u8>>(0)
                            .map_err(anyhow::Error::from)
                    })?;
                    let _: bool = client.call(&Request::PutChunk {
                        project: id.to_owned(),
                        digest: hash,
                        data: STANDARD.encode(bytes),
                    })?;
                }
            }
        }
        let started = change.entry.as_ref().filter(|_| change.parent.is_none());
        let shared = started
            .and_then(|entry| drawing_identity(&entry.path))
            .filter(|identity| *identity == change.identity);
        let push = Request::Push {
            project: id.to_owned(),
            change,
        };
        let accepted: Revision = match (client.call(&push), shared) {
            // A server from before drawings takes this for a broken history.
            // As an ordinary new file it can at worst be a conflict to review.
            (Err(error), Some(identity)) if castle_sync::is_rejected(&error) => {
                rt.block_on(forget_identity(db, &identity))?;
                continue;
            }
            (accepted, _) => accepted?,
        };
        *last = Some(accepted.change.operation);
        sequence = next;
    }
    Ok(())
}

fn streamable(path: &str, size: u64) -> bool {
    size >= 4 * 1024 * 1024 && media::mime(path).is_some()
}

async fn stage(db: &Connection, client: &Client, id: &str, page: &[Revision]) -> Result<()> {
    for rev in page {
        validate_change(&rev.change)?;
        validate_change(&Change {
            entry: rev.result.clone(),
            ..rev.change.clone()
        })?;
        if let Some(Entry {
            path,
            content: Content::Binary { chunks, size, .. },
        }) = &rev.result
        {
            let pinned = db
                .query(
                    "SELECT 1 FROM sync_pin WHERE identity=?",
                    [rev.change.identity.as_str()],
                )
                .await?
                .next()
                .await?
                .is_some();
            if streamable(path, *size) && !pinned {
                continue;
            }
            for hash in chunks {
                if db
                    .query("SELECT 1 FROM chunk WHERE digest=?", [hash.as_str()])
                    .await?
                    .next()
                    .await?
                    .is_some()
                {
                    continue;
                }
                let encoded: String = client.call(&Request::GetChunk {
                    project: id.to_owned(),
                    digest: hash.clone(),
                })?;
                let bytes = STANDARD.decode(encoded)?;
                ensure!(
                    castle_sync::digest(&bytes) == *hash,
                    "Downloaded chunk failed integrity check"
                );
                db.execute(
                    "INSERT OR IGNORE INTO chunk VALUES(?,?)",
                    params![hash.as_str(), bytes],
                )
                .await?;
            }
        }
    }
    Ok(())
}

/// Transfer one feed page away from the editor thread. Only the project owner
/// may apply it. New local edits may queue while the network is unavailable.
pub struct Transfer {
    uploaded: Uploaded,
    database: turso::Database,
    pub endpoint: String,
    pub project: String,
    pub cursor: i64,
}
impl Transfer {
    pub fn fetch(self) -> Result<Vec<Revision>> {
        let client = Client::saved(&self.endpoint)?;
        self.fetch_with(&client)
    }

    fn fetch_with(self, client: &Client) -> Result<Vec<Revision>> {
        ensure!(
            client.endpoint() == self.endpoint,
            "Choose the project's sync server"
        );
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let db = self.database.connect()?;
        allow_read_only(upload(&rt, &db, client, &self.project, &self.uploaded))?;
        let page: Vec<Revision> = client.call(&Request::Pull {
            project: self.project.clone(),
            after: self.cursor,
        })?;
        ensure!(
            page.first().is_none_or(|r| r.cursor > self.cursor)
                && page.windows(2).all(|p| p[1].cursor > p[0].cursor),
            "Invalid server cursor"
        );
        rt.block_on(stage(&db, client, &self.project, &page))?;
        Ok(page)
    }
}

impl Library {
    pub fn sync_status(&self) -> Result<serde_json::Value> {
        let p = &self.project;
        let endpoint = p.sync_endpoint()?;
        let Some(endpoint) = endpoint else {
            return Ok(serde_json::json!({"enabled":false}));
        };
        p.rt.block_on(async{
            let mut rows=p.db.query("SELECT DISTINCT task FROM sync_conflict WHERE task IS NOT NULL",()).await?;
            let mut task_ids=Vec::new();
            while let Some(row)=rows.next().await? {task_ids.push(row.get::<String>(0)?);}
            let row=p.db.query("SELECT cursor,(SELECT count(*) FROM sync_change),(SELECT count(*) FROM sync_conflict) FROM sync_state",()).await?.next().await?.context("Missing sync state")?;
            Ok(serde_json::json!({"enabled":true,"error":self.cloud_error,"taskConflicts":task_ids,"endpoint":endpoint,"project":p.header_id().await?,"cursor":row.get::<i64>(0)?,"pending":row.get::<i64>(1)?,"conflicts":row.get::<i64>(2)?}))
        })
    }
    pub fn enable_cloud(&mut self, endpoint: &str) -> Result<()> {
        self.commit()?;
        let p = &mut self.project;
        let client = Client::saved(endpoint)?;
        if let Some(existing) = p.sync_endpoint()? {
            ensure!(
                existing == client.endpoint(),
                "Already linked to another server"
            );
        }
        let _: bool = client.call(&Request::Create {
            project: p.project_id()?,
            name: p
                .path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        })?;
        p.enable_sync(client.endpoint())?;
        self.upload_requested = true;
        Ok(())
    }
    pub fn transfer(&self) -> Result<Option<Transfer>> {
        let p = &self.project;
        if !p.sync_enabled {
            return Ok(None);
        }
        p.rt.block_on(async {
            let row =
                p.db.query(
                    "SELECT endpoint,uuid,cursor FROM sync_state,project WHERE singleton=1",
                    (),
                )
                .await?
                .next()
                .await?
                .context("Missing sync state")?;
            let endpoint = row.get::<String>(0)?;
            // Keep a legacy replica and its outbox readable offline. Never
            // send either to a different host without the owner's choice.
            if !Client::valid_endpoint(&endpoint) {
                return Ok(None);
            }
            Ok(Some(Transfer {
                uploaded: p.uploaded.clone(),
                database: p.database.clone(),
                endpoint,
                project: row.get(1)?,
                cursor: row.get(2)?,
            }))
        })
    }
    #[cfg(test)]
    pub(crate) fn accept_page(&mut self, page: &[Revision]) -> Result<bool> {
        Ok(self.accept_page_update(page)? != SyncUpdate::Unchanged)
    }

    pub fn accept_page_update(&mut self, page: &[Revision]) -> Result<SyncUpdate> {
        if page.is_empty() {
            return Ok(SyncUpdate::Unchanged);
        }
        self.commit_changes()?;
        let p = &mut self.project;
        let staging = tempfile::tempdir_in(
            self.root
                .parent()
                .context("Missing private worktree parent")?,
        )?;
        let update =
            p.rt.block_on(p.apply_page(page, Some((&self.root, staging.path()))))?;
        match &update {
            SyncUpdate::Unchanged => {}
            SyncUpdate::ReplacedFile(path) => {
                self.known
                    .insert(path.clone(), Stamp::read(&self.root.join(path))?);
            }
            SyncUpdate::Rebuilt => self.known = scan(&self.root)?,
        }
        // The cursor and files have already advanced. Publish this update
        // even if an active reader delays checkpointing the journal.
        self.try_live_checkpoint(Duration::from_millis(100));
        Ok(update)
    }
}

impl Project {
    async fn header_id(&self) -> Result<String> {
        Ok(self
            .db
            .query("SELECT uuid FROM project", ())
            .await?
            .next()
            .await?
            .context("Missing project ID")?
            .get(0)?)
    }
}

type Completion<T> = std::sync::mpsc::Receiver<Result<T>>;
type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;

fn background<T: Send + 'static>(
    name: &str,
    wake: Wake,
    run: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<Completion<T>> {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name(name.into())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            let _ = send.send(run());
            wake();
        })?;
    Ok(receive)
}

fn completed<T>(job: &mut Option<Completion<T>>) -> Option<Result<T>> {
    use std::sync::mpsc::TryRecvError;
    let result = match job.as_ref()?.try_recv() {
        Ok(value) => value,
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("Cloud worker stopped")),
    };
    *job = None;
    Some(result)
}

type SharedClient = std::sync::Arc<Client>;
pub struct CloudPoller {
    client: Option<SharedClient>,
    worker: Option<Completion<(Vec<Revision>, SharedClient)>>,
    watch: Option<Completion<i64>>,
    wake: Wake,
    next: std::time::Instant,
    watch_retry: std::time::Instant,
    watch_stale: bool,
    reconnect_requested: bool,
    failures: u32,
    pub sign_in_required: bool,
    pub error: Option<String>,
}
impl Default for CloudPoller {
    fn default() -> Self {
        Self::new(|| {})
    }
}
impl CloudPoller {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let now = std::time::Instant::now();
        Self {
            client: None,
            worker: None,
            watch: None,
            wake: std::sync::Arc::new(wake),
            next: now,
            watch_retry: now,
            watch_stale: false,
            reconnect_requested: false,
            failures: 0,
            sign_in_required: false,
            error: None,
        }
    }

    /// Use a signed-in client for this session without storing a credential.
    pub fn with_client(mut self, client: std::sync::Arc<Client>) -> Self {
        self.client = Some(client);
        self
    }

    /// Queue a fresh transfer after a network change, even if an old watch
    /// is still asleep. Never run two transfers against the same cursor.
    pub fn reconnect(&mut self) {
        if !self.reconnect_requested {
            Client::network_change();
        }
        self.reconnect_requested = true;
        self.client = None;
        self.watch_stale = self.watch.is_some();
        self.watch_retry = std::time::Instant::now();
        self.failures = 0;
    }

    fn failed(&mut self, reason: &anyhow::Error, now: std::time::Instant) {
        self.sign_in_required = castle_sync::is_unauthorized(reason);
        self.error = Some(format!("{reason:#}"));
        let seconds = if self.sign_in_required || castle_sync::is_forbidden(reason) {
            60
        } else {
            (1 << self.failures.min(5)).min(30)
        };
        self.failures = self.failures.saturating_add(1);
        self.next = now + Duration::from_secs(seconds);
    }

    pub fn tick(&mut self, library: &mut Library) -> Result<bool> {
        Ok(self.tick_update(library)? != SyncUpdate::Unchanged)
    }

    pub fn tick_update(&mut self, library: &mut Library) -> Result<SyncUpdate> {
        let now = std::time::Instant::now();
        if let Some(result) = completed(&mut self.watch) {
            if result.is_err() && !self.watch_stale {
                self.watch_retry = now + Duration::from_secs(5);
            }
            self.watch_stale = false;
            if self.error.is_none() {
                self.next = now;
            }
        }
        if let Some(result) = completed(&mut self.worker) {
            match result {
                Ok((page, client)) => {
                    if !self.reconnect_requested {
                        self.client = Some(client.clone());
                    }
                    self.error = None;
                    self.sign_in_required = false;
                    self.failures = 0;
                    library.cloud_error = None;
                    self.next = now;
                    if !page.is_empty() {
                        let update = library.accept_page_update(&page)?;
                        // The owner needs to publish this page before taking
                        // another. Don't wait for its idle timer to resume.
                        (self.wake)();
                        return Ok(update);
                    }
                    if self.watch.is_none()
                        && now >= self.watch_retry
                        && let Some(t) = library.transfer()?
                    {
                        // Only the project owner applies revisions. The independent watcher can
                        // sleep on the server while another worker uploads new local edits.
                        let (project, after) = (t.project, t.cursor);
                        self.watch = Some(background(
                            "castle-cloud-watch",
                            self.wake.clone(),
                            move || client.call(&Request::Watch { project, after }),
                        )?);
                    }
                    self.next = now
                        + Duration::from_secs(if self.watch.is_some() && !self.watch_stale {
                            12
                        } else {
                            1
                        });
                }
                Err(reason) => {
                    if castle_sync::is_unauthorized(&reason) {
                        self.client = None;
                    }
                    self.failed(&reason, now);
                    library.cloud_error = self.error.clone();
                }
            }
        }
        let upload_due = library.upload_requested && self.error.is_none();
        if self.worker.is_none() && (self.reconnect_requested || upload_due || now >= self.next) {
            self.reconnect_requested = false;
            self.next = now + Duration::from_secs(3);
            if let Some(transfer) = library.transfer()? {
                let cached = self.client.clone();
                self.worker = Some(background(
                    "castle-cloud-transfer",
                    self.wake.clone(),
                    move || {
                        let client = match cached {
                            Some(client) => client,
                            None => std::sync::Arc::new(Client::saved(&transfer.endpoint)?),
                        };
                        let page = transfer.fetch_with(&client)?;
                        Ok((page, client))
                    },
                )?);
            }
            // The durable outbox is untouched if a legacy address has no
            // transfer. Consume the wake so the owner can still go idle.
            library.upload_requested = false;
        }
        Ok(SyncUpdate::Unchanged)
    }
}

pub(super) async fn fetch_chunk(db: &Connection, hash: &str) -> Result<Vec<u8>> {
    let config = db
        .query("SELECT endpoint,uuid FROM sync_state,project", ())
        .await?
        .next()
        .await?
        .context("Missing attachment bytes")?;
    let endpoint = config.get::<String>(0)?;
    ensure!(
        Client::valid_endpoint(&endpoint),
        "An attachment is missing on this device. Recover it from a complete copy or host backup."
    );
    let client = Client::saved(&endpoint)?;
    download_chunk(db, &client, &config.get::<String>(1)?, hash).await
}
async fn download_chunk(
    db: &Connection,
    client: &Client,
    project: &str,
    hash: &str,
) -> Result<Vec<u8>> {
    let encoded: String = client.call(&Request::GetChunk {
        project: project.into(),
        digest: hash.into(),
    })?;
    let bytes = STANDARD.decode(encoded)?;
    ensure!(
        bytes.len() <= CHUNK && castle_sync::digest(&bytes) == hash,
        "Invalid attachment chunk"
    );
    db.execute(
        "INSERT OR IGNORE INTO chunk VALUES(?,?)",
        params![hash, bytes.clone()],
    )
    .await?;
    Ok(bytes)
}
impl Project {
    pub fn keep_offline(&self, path: &str) -> Result<()> {
        let endpoint = self.sync_endpoint()?.context("Enable sync first")?;
        self.keep_offline_with(&Client::saved(&endpoint)?, path)
    }
    pub fn keep_offline_with(&self, client: &Client, path: &str) -> Result<()> {
        ensure!(
            self.sync_endpoint()?.as_deref() == Some(client.endpoint()),
            "Choose the project's sync server"
        );
        let project = self.project_id()?;
        self.rt.block_on(async{
            let row=self.db.query("SELECT s.identity,e.digest FROM sync_entry s JOIN entry e ON s.path=e.path WHERE e.path=? AND e.kind='binary'",[path]).await?.next().await?.context("Unknown attachment")?;
            self.db.execute("INSERT OR IGNORE INTO sync_pin VALUES(?)",[row.get::<String>(0)?]).await?;
            self.hydrate(Some(row.get(1)?),Some((client,&project))).await
        })?;
        self.checkpoint()
    }
    async fn hydrate(
        &self,
        payload: Option<String>,
        remote: Option<(&Client, &str)>,
    ) -> Result<()> {
        loop {
            let row=self.db.query("SELECT p.digest FROM piece p JOIN entry e ON e.digest=p.payload AND e.kind='binary' LEFT JOIN chunk c ON p.digest=c.digest WHERE c.digest IS NULL AND (? IS NULL OR p.payload=?) LIMIT 1",params![payload.as_deref(),payload.as_deref()]).await?.next().await?;
            let Some(row) = row else { return Ok(()) };
            let hash = row.get::<String>(0)?;
            match remote {
                Some((client, id)) => download_chunk(&self.db, client, id, &hash).await?,
                None => fetch_chunk(&self.db, &hash).await?,
            };
        }
    }
    pub(super) fn hydrate_all(&self) -> Result<()> {
        self.rt.block_on(self.hydrate(None, None))
    }
}

impl Library {
    pub fn attachment_paths(&self) -> Result<Vec<String>> {
        let p = &self.project;
        p.rt.block_on(async {
            let mut rows =
                p.db.query(
                    "SELECT path FROM entry WHERE kind='binary' ORDER BY path",
                    (),
                )
                .await?;
            let mut files = Vec::new();
            while let Some(r) = rows.next().await? {
                files.push(r.get(0)?);
            }
            Ok(files)
        })
    }
    pub fn keep_attachment_offline(&self, path: &str) -> Result<()> {
        self.project.keep_offline(path)
    }
    /// Returns the number of remote-only attachments the archive could not
    /// include. Preserve their manifests and all available edits even offline.
    pub fn export_pending(&self, destination: &Path) -> Result<usize> {
        let p = &self.project;
        ensure!(p.sync_enabled, "Choose a synced project");
        destination_parent(destination)?;
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let chunks = root.join("recovery/chunks");
        fs::create_dir_all(&chunks)?;
        let mut writer =
            std::io::BufWriter::new(File::create_new(root.join("recovery/changes.ndjson"))?);
        let mut sequence = 0;
        let mut unavailable = HashSet::new();
        let mut offline = false;
        while let Some((next, change)) = p.rt.block_on(pending(&p.db, sequence))? {
            validate_change(&change)?;
            serde_json::to_writer(&mut writer, &change)?;
            writeln!(writer)?;
            if let Some(Entry {
                content:
                    Content::Binary {
                        chunks: manifest,
                        digest,
                        size,
                    },
                path,
            }) = change.entry
            {
                for hash in manifest {
                    let dest = chunks.join(&hash);
                    if dest.try_exists()? {
                        continue;
                    }
                    let row = p.rt.block_on(async {
                        p.db.query("SELECT bytes FROM chunk WHERE digest=?", [hash.as_str()])
                            .await?
                            .next()
                            .await
                    })?;
                    let bytes = if let Some(row) = row {
                        row.get::<Vec<u8>>(0)?
                    } else {
                        ensure!(
                            streamable(&path, size),
                            "Missing pending attachment chunk for {path}"
                        );
                        if offline {
                            unavailable.insert(digest);
                            break;
                        }
                        match p.rt.block_on(fetch_chunk(&p.db, &hash)) {
                            Ok(bytes) => bytes,
                            Err(_) => {
                                offline = true;
                                unavailable.insert(digest);
                                break;
                            }
                        }
                    };
                    fs::write(dest, bytes)?;
                }
            }
            sequence = next;
        }
        writer.flush()?;
        drop(writer);
        if !unavailable.is_empty() {
            fs::write(
                root.join("recovery/remote-only.json"),
                serde_json::to_vec(&unavailable)?,
            )?;
        }
        Project::import(root, destination)?;
        Ok(unavailable.len())
    }
}

#[cfg(test)]
mod poller_tests {
    use super::*;
    use std::{sync::mpsc::channel, time::Instant};

    #[test]
    fn path_change_bypasses_backoff_and_does_not_duplicate_a_transfer() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.castle");
        Project::create(&path)?;
        let mut library = Library::open(&path)?;
        let mut poll = CloudPoller::default();
        let now = Instant::now();
        for delay in [1, 2, 4, 8, 16, 30, 30] {
            poll.failed(&anyhow::anyhow!("offline"), now);
            assert_eq!(poll.next - now, Duration::from_secs(delay));
        }
        let (watch, pending_watch) = channel();
        let (transfer, pending_transfer) = channel();
        poll.watch = Some(pending_watch);
        poll.worker = Some(pending_transfer);
        poll.reconnect();
        poll.reconnect();
        poll.tick(&mut library)?;
        assert!(poll.reconnect_requested && poll.watch_stale);
        assert!(poll.worker.is_some());
        assert_eq!(poll.failures, 0);
        transfer
            .send(Err(anyhow::anyhow!("stale connection")))
            .unwrap();
        poll.tick(&mut library)?;
        assert!(poll.worker.is_none() && !poll.reconnect_requested);
        assert!(poll.watch_stale);
        let retry = poll.watch_retry;
        watch.send(Err(anyhow::anyhow!("old path"))).unwrap();
        poll.tick(&mut library)?;
        assert!(!poll.watch_stale);
        assert_eq!(poll.watch_retry, retry);
        Ok(())
    }
}
