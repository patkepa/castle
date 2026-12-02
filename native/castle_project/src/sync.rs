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
            None => (None, None, 0),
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
use castle_sync::{Change, Client, Content, Entry, Request, Revision, validate_change};

impl Project {
    pub fn project_id(&self) -> Result<String> {
        Ok(self.header()?.0)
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
        let snapshot: Vec<Revision> = client.call(&Request::Snapshot {
            project: id.to_owned(),
        })?;
        p.receive(client, id, &snapshot)?;
        for review in client.conflicts(id)? {
            let rev = review.revision;
            p.rt.block_on(p.db.execute(
                "INSERT OR IGNORE INTO sync_conflict VALUES(?,?)",
                params![rev.change.operation.as_str(), serde_json::to_string(&rev)?],
            ))?;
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

    pub fn exchange(&self, client: &Client) -> Result<()> {
        ensure!(
            self.sync_endpoint()?.as_deref() == Some(client.endpoint()),
            "Choose the project's sync server"
        );
        let id = self.project_id()?;
        upload(&self.rt, &self.db, client, &id)?;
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

    async fn apply_page(&self, page: &[Revision], worktree: Option<(&Path, &Path)>) -> Result<()> {
        let mut swapped = false;
        self.db.execute("BEGIN IMMEDIATE", ()).await?;
        let result=async {
                for rev in page {
                    self.db.execute("DELETE FROM sync_change WHERE operation=?",[rev.change.operation.as_str()]).await?;
                    if let Some(resolved)=&rev.change.resolves { self.db.execute("DELETE FROM sync_conflict WHERE operation=?",[resolved.as_str()]).await?; }
                    if rev.conflict{
                        self.db.execute("INSERT OR IGNORE INTO sync_conflict VALUES(?,?)",params![rev.change.operation.as_str(),serde_json::to_string(rev)?]).await?;
                    }
                    if self.db.query("SELECT 1 FROM sync_change WHERE identity=?",[rev.change.identity.as_str()]).await?.next().await?.is_some(){continue;}
                    self.db.execute("DELETE FROM entry WHERE path IN (SELECT path FROM sync_entry WHERE identity=?)",[rev.change.identity.as_str()]).await?;
                    self.db.execute("DELETE FROM sync_entry WHERE identity=?",[rev.change.identity.as_str()]).await?;
                    if let Some(entry)=&rev.result {
                        let (kind,size,hash,source)=match &entry.content{
                            Content::Directory=>("directory",0,None,None),
                            Content::Text{source}=>("text",source.len() as i64,Some(castle_sync::digest(source.as_bytes())),Some(source.as_str())),
                            Content::Binary{size,digest,chunks}=>{
                                for (i,c) in chunks.iter().enumerate(){self.db.execute("INSERT OR IGNORE INTO piece VALUES(?,?,?)",params![digest.as_str(),i as i64,c.as_str()]).await?;}
                                ("binary",i64::try_from(*size)?,Some(digest.clone()),None)
                            }
                        };
                        self.db.execute("INSERT OR REPLACE INTO entry VALUES(?,?,?,?,?,?)",params![entry.path.as_str(),kind,rev.cursor,size,hash,source]).await?;
                        self.db.execute("INSERT OR REPLACE INTO sync_entry VALUES(?,?,?)",params![entry.path.as_str(),rev.change.identity.as_str(),rev.change.operation.as_str()]).await?;
                    }
                }
                self.db.execute("UPDATE sync_state SET cursor=?",[page.last().unwrap().cursor]).await?;
                self.db.execute("UPDATE project SET revision=revision+1",()).await?;
                self.db.execute("UPDATE cleanup SET pending=1",()).await?;
                if let Some((current,staging))=worktree{
                    self.extract_entries(staging,self.marker.is_some()).await?;
                    reconcile_worktree::exchange(current,staging)?;
                    swapped=true;
                }
                self.db.execute("COMMIT",()).await?;
                Ok::<_,anyhow::Error>(())
            }.await;
        if result.is_err() {
            if swapped && let Some((current, staging)) = worktree {
                reconcile_worktree::exchange(current, staging)?;
            }
            let _ = self.db.execute("ROLLBACK", ()).await;
        }
        result
    }
}

async fn pending(db: &Connection, after: i64) -> Result<Option<(i64, Change)>> {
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

fn upload(rt: &Runtime, db: &Connection, client: &Client, id: &str) -> Result<()> {
    let mut sequence = 0;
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
        let _: Revision = client.call(&Request::Push {
            project: id.to_owned(),
            change,
        })?;
        sequence = next;
    }
    Ok(())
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
            if *size >= 4 * 1024 * 1024 && media::mime(path).is_some() && !pinned {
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
    database: turso::Database,
    pub endpoint: String,
    pub project: String,
    pub cursor: i64,
}
impl Transfer {
    pub fn fetch(self) -> Result<Vec<Revision>> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let db = self.database.connect()?;
        let client = Client::saved(&self.endpoint)?;
        upload(&rt, &db, &client, &self.project)?;
        let page: Vec<Revision> = client.call(&Request::Pull {
            project: self.project.clone(),
            after: self.cursor,
        })?;
        ensure!(
            page.first().is_none_or(|r| r.cursor > self.cursor)
                && page.windows(2).all(|p| p[1].cursor > p[0].cursor),
            "Invalid server cursor"
        );
        rt.block_on(stage(&db, &client, &self.project, &page))?;
        Ok(page)
    }
}

impl Library {
    fn owner(&self) -> Result<&Project> {
        Ok(&self.project.as_ref().context("Open a Castle project")?.0)
    }
    pub fn sync_status(&self) -> Result<serde_json::Value> {
        let p = self.owner()?;
        let endpoint = p.sync_endpoint()?;
        let Some(endpoint) = endpoint else {
            return Ok(serde_json::json!({"enabled":false}));
        };
        p.rt.block_on(async{
            let row=p.db.query("SELECT cursor,(SELECT count(*) FROM sync_change),(SELECT count(*) FROM sync_conflict) FROM sync_state",()).await?.next().await?.context("Missing sync state")?;
            Ok(serde_json::json!({"enabled":true,"endpoint":endpoint,"project":p.header_id().await?,"cursor":row.get::<i64>(0)?,"pending":row.get::<i64>(1)?,"conflicts":row.get::<i64>(2)?}))
        })
    }
    pub fn enable_cloud(&mut self, endpoint: &str) -> Result<()> {
        self.commit()?;
        let p = &mut self.project.as_mut().context("Open a project")?.0;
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
        p.enable_sync(client.endpoint())
    }
    pub fn transfer(&self) -> Result<Option<Transfer>> {
        let p = self.owner()?;
        let Some(endpoint) = p.sync_endpoint()? else {
            return Ok(None);
        };
        let cursor = p.rt.block_on(async {
            Ok::<_, anyhow::Error>(
                p.db.query("SELECT cursor FROM sync_state", ())
                    .await?
                    .next()
                    .await?
                    .context("Missing sync state")?
                    .get::<i64>(0)?,
            )
        })?;
        Ok(Some(Transfer {
            database: p.database.clone(),
            endpoint,
            project: p.project_id()?,
            cursor,
        }))
    }
    pub fn accept_page(&mut self, page: &[Revision]) -> Result<bool> {
        if page.is_empty() {
            return Ok(false);
        }
        self.commit()?;
        let (p, _, known) = self.project.as_mut().context("Open a project")?;
        let staging = tempfile::tempdir_in(
            self.root
                .parent()
                .context("Missing private worktree parent")?,
        )?;
        p.rt.block_on(p.apply_page(page, Some((&self.root, staging.path()))))?;
        *known = scan(&self.root)?;
        p.checkpoint()?;
        Ok(true)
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

pub struct CloudPoller {
    worker: Option<std::thread::JoinHandle<Result<Vec<Revision>>>>,
    next: std::time::Instant,
    pub error: Option<String>,
}
impl Default for CloudPoller {
    fn default() -> Self {
        Self {
            worker: None,
            next: std::time::Instant::now(),
            error: None,
        }
    }
}
impl CloudPoller {
    pub fn tick(&mut self, library: &mut Library) -> Result<bool> {
        if self.worker.as_ref().is_some_and(|w| w.is_finished()) {
            let result = self
                .worker
                .take()
                .unwrap()
                .join()
                .map_err(|_| anyhow::anyhow!("Cloud worker stopped"))?;
            match result {
                Ok(page) => {
                    self.error = None;
                    let more = !page.is_empty();
                    self.next =
                        std::time::Instant::now() + Duration::from_secs(if more { 0 } else { 3 });
                    return library.accept_page(&page);
                }
                Err(reason) => {
                    self.error = Some(format!("{reason:#}"));
                    self.next = std::time::Instant::now() + Duration::from_secs(8);
                }
            }
        }
        if self.worker.is_none() && std::time::Instant::now() >= self.next {
            self.next = std::time::Instant::now() + Duration::from_secs(3);
            if let Some(transfer) = library.transfer()? {
                self.worker = Some(
                    std::thread::Builder::new()
                        .name("castle-cloud-transfer".into())
                        .spawn(move || transfer.fetch())?,
                );
            }
        }
        Ok(false)
    }
}

pub(super) async fn fetch_chunk(db: &Connection, hash: &str) -> Result<Vec<u8>> {
    let config = db
        .query("SELECT endpoint,uuid FROM sync_state,project", ())
        .await?
        .next()
        .await?
        .context("Missing attachment bytes")?;
    let client = Client::saved(&config.get::<String>(0)?)?;
    let encoded: String = client.call(&Request::GetChunk {
        project: config.get(1)?,
        digest: hash.to_owned(),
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
        ensure!(self.sync_enabled, "Enable cloud sync first");
        self.rt.block_on(async{
            let row=self.db.query("SELECT s.identity,e.digest FROM sync_entry s JOIN entry e ON s.path=e.path WHERE e.path=? AND e.kind='binary'",[path]).await?.next().await?.context("Unknown attachment")?;
            self.db.execute("INSERT OR IGNORE INTO sync_pin VALUES(?)",[row.get::<String>(0)?]).await?;
            self.hydrate(Some(row.get(1)?)).await
        })?;
        self.checkpoint()
    }
    async fn hydrate(&self, payload: Option<String>) -> Result<()> {
        loop {
            let row=self.db.query("SELECT p.digest FROM piece p LEFT JOIN chunk c ON p.digest=c.digest WHERE c.digest IS NULL AND (? IS NULL OR p.payload=?) LIMIT 1",params![payload.as_deref(),payload.as_deref()]).await?.next().await?;
            let Some(row) = row else { return Ok(()) };
            fetch_chunk(&self.db, &row.get::<String>(0)?).await?;
        }
    }
    pub(super) fn hydrate_all(&self) -> Result<()> {
        self.rt.block_on(self.hydrate(None))
    }
}

impl Library {
    pub fn keep_attachment_offline(&self, path: &str) -> Result<()> {
        self.owner()?.keep_offline(path)
    }
    pub fn export_pending(&self, destination: &Path) -> Result<()> {
        let p = self.owner()?;
        ensure!(p.sync_enabled, "Choose a cloud project");
        let dir = destination_parent(destination)?;
        let mut output = tempfile::NamedTempFile::new_in(&dir)?;
        let mut writer = std::io::BufWriter::new(output.as_file_mut());
        let mut sequence = 0;
        while let Some((next, change)) = p.rt.block_on(pending(&p.db, sequence))? {
            serde_json::to_writer(&mut writer, &change)?;
            writeln!(writer)?;
            sequence = next;
        }
        writer.flush()?;
        drop(writer);
        output.as_file().sync_all()?;
        output.persist_noclobber(destination)?;
        Ok(())
    }
}
