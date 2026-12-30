pub mod pairing;
use anyhow::{Context, Result, bail, ensure};
use castle_sync::{
    Change, Content, Entry, Request, Revision, digest, path_key, reconcile, valid_id,
    validate_change,
};
use serde_json::{Value, json};
use turso::{Connection, Row, params};

pub async fn init(db: &Connection) -> Result<()> {
    db.execute_batch(include_str!("schema.sql")).await?;
    Ok(())
}
async fn token(db: &Connection) -> Result<String> {
    Ok(db
        .query("SELECT lower(hex(randomblob(32)))", ())
        .await?
        .next()
        .await?
        .unwrap()
        .get(0)?)
}
/// A local app host enrolls itself through its private control channel.
/// No network request can create the first device.
pub async fn enroll_local(db: &Connection, account: &str, label: &str) -> Result<(String, String)> {
    let secret = token(db).await?;
    let id = token(db).await?;
    db.execute(
        "INSERT INTO device VALUES(?,?,?,?)",
        params![id.as_str(), account, label, digest(secret.as_bytes())],
    )
    .await?;
    Ok((secret, id))
}

pub async fn snapshot(db: &Connection, project: &str) -> Result<Vec<Revision>> {
    let mut rows = db.query("SELECT cursor,change,result,conflict,author,accepted_ns FROM revision r JOIN head h ON h.project=r.project AND h.operation=r.operation WHERE r.project=? ORDER BY cursor", [project]).await?;
    let mut items = Vec::new();
    while let Some(row) = rows.next().await? {
        items.push(revision(row)?);
    }
    Ok(items)
}

fn revision(row: Row) -> Result<Revision> {
    Ok(Revision {
        author: row.get(4)?,
        accepted_ns: row.get(5)?,
        cursor: row.get(0)?,
        change: serde_json::from_str(&row.get::<String>(1)?)?,
        result: serde_json::from_str(&row.get::<String>(2)?)?,
        conflict: row.get::<i64>(3)? != 0,
    })
}
async fn path_collision(
    db: &Connection,
    project: &str,
    identity: &str,
    entry: &Entry,
) -> Result<bool> {
    let key = path_key(&entry.path);
    let mut rows=db.query("SELECT h.path_key,r.result FROM head h JOIN revision r ON r.project=h.project AND r.operation=h.operation
        WHERE h.project=? AND h.identity<>? AND (h.path_key=? OR substr(?,1,length(h.path_key)+1)=h.path_key||'/' OR substr(h.path_key,1,length(?)+1)=?||'/')",
        params![project,identity,key.as_str(),key.as_str(),key.as_str(),key.as_str()]).await?;
    while let Some(row) = rows.next().await? {
        let other = row.get::<String>(0)?;
        if other == key {
            return Ok(true);
        }
        let existing: Entry = serde_json::from_str(&row.get::<String>(1)?)?;
        if castle_sync::paths_collide(
            &entry.path,
            matches!(entry.content, Content::Directory),
            &existing.path,
            matches!(existing.content, Content::Directory),
        ) {
            return Ok(true);
        }
    }
    Ok(false)
}
async fn push(db: &Connection, p: &str, author: &str, c: Change) -> Result<Value> {
    validate_change(&c)?;
    let duplicate = db
        .query(
            "SELECT cursor,change,result,conflict,author,accepted_ns FROM revision WHERE project=? AND operation=?",
            params![p, c.operation.as_str()],
        )
        .await?
        .next()
        .await?;
    if let Some(row) = duplicate {
        let rev = revision(row)?;
        ensure!(rev.change == c, "Operation ID already used");
        return Ok(json!(rev));
    }
    let latest=db.query("SELECT cursor,change,result,conflict,author,accepted_ns FROM revision WHERE project=? AND identity=? ORDER BY cursor DESC LIMIT 1",params![p,c.identity.as_str()]).await?.next().await?.map(revision).transpose()?;
    let base = if let Some(parent) = &c.parent {
        let row=db.query("SELECT cursor,change,result,conflict,author,accepted_ns FROM revision WHERE project=? AND identity=? AND operation=?",params![p,c.identity.as_str(),parent.as_str()]).await?.next().await?.context("Unknown parent revision")?;
        Some(revision(row)?)
    } else {
        None
    };
    // Several devices can each start the same drawing file.
    let starts_drawing = base.is_none()
        && c.entry.as_ref().is_some_and(|entry| {
            castle_sync::drawing_identity(&entry.path).as_ref() == Some(&c.identity)
        });
    ensure!(
        latest.is_none() == base.is_none() || starts_drawing,
        "Invalid entry ancestry"
    );
    if let Some(Entry {
        content:
            Content::Binary {
                size,
                digest: expected,
                chunks,
            },
        ..
    }) = &c.entry
    {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        let mut remaining = *size;
        for chunk in chunks {
            let bytes = db
                .query(
                    "SELECT data FROM blob WHERE project=? AND digest=?",
                    params![p, chunk.as_str()],
                )
                .await?
                .next()
                .await?
                .context("Missing chunk")?
                .get::<Vec<u8>>(0)?;
            ensure!(
                bytes.len() as u64 == remaining.min(1024 * 1024),
                "Invalid chunk size"
            );
            remaining -= bytes.len() as u64;
            hash.update(bytes);
        }
        ensure!(
            format!("{:x}", hash.finalize()) == *expected,
            "Attachment digest mismatch"
        );
    }
    let current = latest.as_ref().and_then(|r| r.result.clone());
    let ancestor = base.as_ref().and_then(|r| {
        if c.parent_pending {
            r.change.entry.clone()
        } else {
            r.result.clone()
        }
    });
    let mut merged = reconcile(&ancestor, &c.entry, &current);
    if let Some(Some(entry)) = &merged
        && path_collision(db, p, &c.identity, entry).await?
    {
        merged = None;
    }
    let conflict = merged.is_none();
    if let Some(resolved) = &c.resolves {
        ensure!(!conflict, "Resolve the path collision first");
        ensure!(
            db.execute(
                "DELETE FROM conflict WHERE project=? AND operation=? AND identity=?",
                params![p, resolved.as_str(), c.identity.as_str()]
            )
            .await?
                == 1,
            "Conflict already resolved"
        );
    }
    if conflict {
        db.execute(
            "INSERT INTO conflict VALUES(?,?,?)",
            params![p, c.operation.as_str(), c.identity.as_str()],
        )
        .await?;
    }
    let result = merged.unwrap_or(current);
    let accepted_ns = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos(),
    )?;
    db.execute("INSERT INTO revision(project,operation,identity,change,result,conflict,author,accepted_ns) VALUES(?,?,?,?,?,?,?,?)",
        params![p,c.operation.as_str(),c.identity.as_str(),serde_json::to_string(&c)?,serde_json::to_string(&result)?,i64::from(conflict),author,accepted_ns]).await?;
    let cursor = db.last_insert_rowid();
    db.execute(
        "INSERT OR REPLACE INTO head VALUES(?,?,?,?,?)",
        params![
            p,
            c.identity.as_str(),
            result.as_ref().map(|e| e.path.as_str()),
            result.as_ref().map(|e| path_key(&e.path)),
            c.operation.as_str()
        ],
    )
    .await?;
    Ok(json!(Revision {
        author: author.to_owned(),
        accepted_ns,
        cursor,
        change: c,
        result,
        conflict
    }))
}

pub async fn device_id(db: &Connection, secret: &str) -> Result<Option<String>> {
    Ok(db
        .query(
            "SELECT id FROM device WHERE credential=?",
            [digest(secret.as_bytes())],
        )
        .await?
        .next()
        .await?
        .map(|row| row.get::<String>(0))
        .transpose()?)
}

async fn device_session(db: &Connection, credential: &str) -> Result<Row> {
    db.query(
        "SELECT account,id,label FROM device WHERE credential=?",
        [digest(credential.as_bytes())],
    )
    .await?
    .next()
    .await?
    .context("Sign in required")
}

/// Only devices paired to the embedded host's own account can open Agents.
/// The original device kind distinguishes paired devices from local enrollment.
/// Renaming a device never changes this field.
pub(super) async fn paired_owner(db: &Connection, secret: &str) -> Result<Option<String>> {
    let row = device_session(db, secret).await?;
    if row.get::<String>(0)? != super::desktop::OWNER
        || !pairing::device_kind(&row.get::<String>(2)?)
    {
        return Ok(None);
    }
    Ok(Some(row.get(1)?))
}

async fn authorize(db: &Connection, p: &str, a: &str, write: bool, owner: bool) -> Result<()> {
    let role = db
        .query(
            "SELECT role FROM member WHERE project=? AND account=?",
            params![p, a],
        )
        .await?
        .next()
        .await?
        .context("Project access denied")?
        .get::<String>(0)?;
    ensure!(
        (!write || role != "viewer") && (!owner || role == "owner"),
        "Project access denied"
    );

    Ok(())
}

async fn store_chunk(db: &Connection, project: &str, hash: &str, bytes: Vec<u8>) -> Result<()> {
    ensure!(
        bytes.len() <= castle_sync::MAX_CHUNK_BYTES && digest(&bytes) == hash,
        "Invalid chunk"
    );
    db.execute(
        "INSERT OR IGNORE INTO blob VALUES(?,?,?)",
        params![project, hash, bytes],
    )
    .await?;
    Ok(())
}

async fn read_chunk(db: &Connection, project: &str, hash: &str) -> Result<Vec<u8>> {
    Ok(db
        .query(
            "SELECT data FROM blob WHERE project=? AND digest=?",
            params![project, hash],
        )
        .await?
        .next()
        .await?
        .context("Missing chunk")?
        .get(0)?)
}

/// Recheck credentials and project access after the request body arrives.
pub(super) async fn binary_chunk(
    db: &mut Connection,
    credential: &str,
    project: &str,
    hash: &str,
    upload: Option<Vec<u8>>,
) -> Result<Vec<u8>> {
    ensure!(
        valid_id(project, 32) && valid_id(hash, 64),
        "Invalid chunk address"
    );
    let tx = db
        .transaction_with_behavior(turso::transaction::TransactionBehavior::Immediate)
        .await?;
    let account = device_session(&tx, credential).await?.get::<String>(0)?;
    authorize(&tx, project, &account, upload.is_some(), false).await?;
    let bytes = if let Some(bytes) = upload {
        store_chunk(&tx, project, hash, bytes).await?;
        Vec::new()
    } else {
        read_chunk(&tx, project, hash).await?
    };
    tx.commit().await?;
    Ok(bytes)
}

async fn run(db: &Connection, credential: &str, request: Request) -> Result<Value> {
    if let Request::PairDevice { id, device } = &request {
        return pairing::claim(db, credential, id, device).await;
    }
    if let Request::CancelPairing { id } = &request {
        let hash = digest(credential.as_bytes());
        db.execute(
            "DELETE FROM pairing WHERE id=? AND (credential=? OR issuer IN (SELECT id FROM device WHERE credential=?))",
            params![id.as_str(), hash.as_str(), hash.as_str()],
        ).await?;
        return Ok(json!(true));
    }
    let session = device_session(db, credential).await?;
    let account = session.get::<String>(0)?;
    let a = account.as_str();
    let (project, write, owner) = match &request {
        Request::Resolve { project, .. } | Request::Push { project, .. } => {
            (Some(project), true, false)
        }
        Request::StartProjectPairing { project }
        | Request::Conflicts { project, .. }
        | Request::Watch { project, .. }
        | Request::Pull { project, .. }
        | Request::History { project, .. }
        | Request::MissingChunks { project, .. }
        | Request::SnapshotPage { project, .. }
        | Request::Snapshot { project } => (Some(project), false, false),
        Request::SetRole { project, .. }
        | Request::Members { project }
        | Request::RemoveMember { project, .. }
        | Request::Invite { project, .. } => (Some(project), true, true),
        _ => (None, false, false),
    };
    if let Some(p) = project {
        authorize(db, p, a, write, owner).await?;
    }
    match request {
        Request::Create { project, name } => {
            ensure!(
                valid_id(&project, 32) && name.len() <= 256,
                "Invalid project"
            );
            if let Some(row) = db
                .query(
                    "SELECT role FROM member WHERE project=? AND account=?",
                    params![project.as_str(), a],
                )
                .await?
                .next()
                .await?
            {
                ensure!(row.get::<String>(0)? == "owner", "Project access denied");
            } else {
                db.execute(
                    "INSERT INTO project VALUES(?,?)",
                    params![project.as_str(), name],
                )
                .await?;
                db.execute(
                    "INSERT INTO member VALUES(?,?,'owner')",
                    params![project, a],
                )
                .await?;
            }
        }
        Request::Projects => {
            let mut rows=db.query("SELECT p.id,p.name,m.role FROM project p JOIN member m ON m.project=p.id WHERE m.account=? ORDER BY p.name",[a]).await?;
            let mut items = Vec::new();
            while let Some(r) = rows.next().await? {
                items.push(json!({"id":r.get::<String>(0)?,"name":r.get::<String>(1)?,"role":r.get::<String>(2)?}));
            }
            return Ok(json!(items));
        }
        Request::Push { project, change } => {
            ensure!(
                change.resolves.is_none(),
                "Use conflict resolution for this operation"
            );
            return push(db, &project, a, change).await;
        }
        Request::Members { project } => {
            let mut rows = db
                .query(
                    "SELECT account,role FROM member WHERE project=? ORDER BY account",
                    [project],
                )
                .await?;
            let mut values = Vec::new();
            while let Some(row) = rows.next().await? {
                values.push(json!({"account":row.get::<String>(0)?,"role":row.get::<String>(1)?}));
            }
            return Ok(json!(values));
        }
        Request::SetRole {
            project,
            account,
            role,
        } => {
            ensure!(matches!(role.as_str(), "editor" | "viewer"), "Invalid role");
            ensure!(
                db.execute(
                    "UPDATE member SET role=? WHERE project=? AND account=? AND role<>'owner'",
                    params![role, project, account]
                )
                .await?
                    == 1,
                "Unknown member"
            );
        }
        Request::RemoveMember { project, account } => {
            ensure!(
                db.execute(
                    "DELETE FROM member WHERE project=? AND account=? AND role<>'owner'",
                    params![project, account]
                )
                .await?
                    == 1,
                "Unknown member"
            );
        }
        Request::Conflicts {
            project,
            after,
            revisions_only,
        } => {
            // Downloads need the historical result. Reviews need the current
            // head instead. Keep each response to at most two large entries per item.
            let mut rows=db.query("SELECT r.cursor,r.change,r.result,r.conflict,r.author,r.accepted_ns,h.operation,v.result
                FROM conflict c JOIN revision r ON r.project=c.project AND r.operation=c.operation
                JOIN head h ON h.project=c.project AND h.identity=c.identity
                JOIN revision v ON v.project=h.project AND v.operation=h.operation
                WHERE c.project=? AND r.cursor>? ORDER BY r.cursor LIMIT 33",params![project.as_str(),after]).await?;
            let mut values = Vec::new();
            let mut bytes = 0;
            let mut more = false;
            while let Some(row) = rows.next().await? {
                if values.len() == 32 || bytes >= 2 * 1024 * 1024 {
                    more = true;
                    break;
                }
                bytes += row.get::<String>(1)?.len()
                    + row.get::<String>(if revisions_only { 2 } else { 7 })?.len();
                if revisions_only {
                    values.push(json!(revision(row)?));
                    continue;
                }
                let head = row.get::<String>(6)?;
                let current: Option<Entry> = serde_json::from_str(&row.get::<String>(7)?)?;
                let revision = revision(row)?;
                let mut recovery_path = None;
                if let Some(entry) = &revision.change.entry
                    && path_collision(db, &project, &revision.change.identity, entry).await?
                {
                    let mut candidate = entry.clone();
                    let extension = std::path::Path::new(&entry.path)
                        .extension()
                        .and_then(|e| e.to_str());
                    // A file can also block an entire parent directory. Try
                    // another collection instead of looping under that parent.
                    let markdown = extension.is_some_and(|ext| {
                        ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("mdx")
                    });
                    let prefixes: &[&str] = if markdown {
                        &["notes/", "wiki/", "journal/", "personal/", "projects/"]
                    } else {
                        &[""]
                    };
                    for prefix in prefixes {
                        candidate.path = format!("{prefix}recovered-{}", token(db).await?);
                        if let Some(extension) = extension {
                            candidate.path.push('.');
                            candidate.path.push_str(extension);
                        }
                        if !path_collision(db, &project, &revision.change.identity, &candidate)
                            .await?
                        {
                            recovery_path = Some(candidate.path);
                            break;
                        }
                    }
                }
                values.push(json!({"head":head,"task":revision.task_id(),"current":current,"cursor":revision.cursor,"change":revision.change,"recovery_path":recovery_path}));
            }
            return Ok(json!({"items":values,"more":more}));
        }
        Request::Resolve {
            project,
            conflict,
            head,
            operation,
            use_incoming,
            rename_to,
        } => {
            if let Some(row)=db.query("SELECT cursor,change,result,conflict,author,accepted_ns FROM revision WHERE project=? AND operation=?",params![project.as_str(),operation.as_str()]).await?.next().await? {
                let prior=revision(row)?;
                ensure!(prior.change.resolves.as_ref()==Some(&conflict),"Operation ID already used");
                return Ok(json!(prior));
            }
            let row=db.query("SELECT r.cursor,r.change,r.result,r.conflict,r.author,r.accepted_ns,h.operation,v.result FROM conflict c JOIN revision r ON r.project=c.project AND r.operation=c.operation JOIN head h ON h.project=c.project AND h.identity=c.identity JOIN revision v ON v.project=h.project AND v.operation=h.operation WHERE c.project=? AND c.operation=?",params![project.as_str(),conflict.as_str()]).await?.next().await?.context("Conflict already resolved")?;
            ensure!(row.get::<String>(6)? == head, "Entry changed during review");
            let current = serde_json::from_str(&row.get::<String>(7)?)?;
            let rev = revision(row)?;
            let base = if let Some(parent) = &rev.change.parent {
                let base_row=db.query("SELECT cursor,change,result,conflict,author,accepted_ns FROM revision WHERE project=? AND operation=?",params![project.as_str(),parent.as_str()]).await?.next().await?.context("Missing conflict base")?;
                let parent = revision(base_row)?;
                if rev.change.parent_pending {
                    parent.change.entry
                } else {
                    parent.result
                }
            } else {
                None
            };
            let (preferred, other) = if use_incoming {
                (rev.change.entry, current)
            } else {
                (current, rev.change.entry)
            };
            let mut entry = castle_sync::resolve_overlap(&base, preferred, other);
            if let Some(path) = rename_to {
                entry.as_mut().context("Cannot rename a deletion")?.path = path;
            }
            return push(
                db,
                &project,
                a,
                Change {
                    identity: rev.change.identity,
                    operation,
                    parent: Some(head),
                    parent_pending: false,
                    resolves: Some(conflict),
                    entry,
                },
            )
            .await;
        }
        Request::Watch { project, .. } => {
            let row = db
                .query(
                    "SELECT coalesce(max(cursor),0) FROM revision WHERE project=?",
                    [project],
                )
                .await?
                .next()
                .await?
                .context("Missing project cursor")?;
            return Ok(json!(row.get::<i64>(0)?));
        }
        Request::History { project, before } => {
            // The activity view needs only metadata. Never send the note contents
            // or attachment manifests when paging through older changes.
            let mut rows = db.query(
                "SELECT cursor, json_extract(change, '$.entry.path'), author, accepted_ns, conflict
                 FROM revision WHERE project=? AND cursor<? ORDER BY cursor DESC LIMIT 51",
                params![project, before.unwrap_or(i64::MAX)],
            ).await?;
            let mut items = Vec::new();
            while let Some(row) = rows.next().await? {
                items.push(castle_sync::HistoryItem {
                    cursor: row.get(0)?,
                    path: row.get(1)?,
                    author: row.get(2)?,
                    accepted_ns: row.get(3)?,
                    conflict: row.get::<i64>(4)? != 0,
                });
            }
            let more = items.len() > 50;
            items.truncate(50);
            return Ok(json!(castle_sync::HistoryPage { items, more }));
        }
        Request::Pull { project, after } => {
            let mut rows=db.query("SELECT cursor,change,result,conflict,author,accepted_ns FROM revision WHERE project=? AND cursor>? ORDER BY cursor LIMIT 32",params![project,after]).await?;
            let mut items = Vec::new();
            let mut bytes = 0;
            while let Some(row) = rows.next().await? {
                bytes += row.get::<String>(1)?.len() + row.get::<String>(2)?.len();
                items.push(revision(row)?);
                if bytes > 2 * 1024 * 1024 {
                    break;
                }
            }
            return Ok(json!(items));
        }
        Request::SnapshotPage {
            project,
            through,
            after,
        } => {
            let head = db
                .query(
                    "SELECT coalesce(max(cursor),0) FROM revision WHERE project=?",
                    [project.as_str()],
                )
                .await?
                .next()
                .await?
                .context("Missing project cursor")?
                .get::<i64>(0)?;
            let through = through.unwrap_or(head);
            ensure!(
                0 <= after && after <= through && through <= head,
                "Invalid snapshot cursor"
            );
            let mut rows=db.query("SELECT cursor,change,result,conflict,author,accepted_ns FROM revision r WHERE r.project=? AND cursor>? AND cursor<=?
                AND NOT EXISTS(SELECT 1 FROM revision n WHERE n.project=r.project AND n.identity=r.identity AND n.cursor>r.cursor AND n.cursor<=?)
                ORDER BY cursor LIMIT 32",params![project,after,through,through]).await?;
            let mut revisions = Vec::new();
            let mut bytes = 0;
            while let Some(row) = rows.next().await? {
                bytes += row.get::<String>(1)?.len() + row.get::<String>(2)?.len();
                revisions.push(revision(row)?);
                if bytes > 2 * 1024 * 1024 {
                    break;
                }
            }
            return Ok(json!(castle_sync::SnapshotPage { through, revisions }));
        }
        Request::Snapshot { project } => return Ok(json!(snapshot(db, &project).await?)),
        Request::MissingChunks { project, digests } => {
            ensure!(digests.len() <= 4096, "Too many chunks");
            let mut missing = Vec::new();
            for hash in digests {
                if db
                    .query(
                        "SELECT 1 FROM blob WHERE project=? AND digest=?",
                        params![project.as_str(), hash.as_str()],
                    )
                    .await?
                    .next()
                    .await?
                    .is_none()
                {
                    missing.push(hash);
                }
            }
            return Ok(json!(missing));
        }
        Request::Invite { project, role } => {
            ensure!(matches!(role.as_str(), "editor" | "viewer"), "Invalid role");
            let ticket = token(db).await?;
            db.execute(
                "INSERT INTO invitation VALUES(?,?,?)",
                params![digest(ticket.as_bytes()), project, role],
            )
            .await?;
            return Ok(json!(ticket));
        }
        Request::Accept { ticket } => {
            let hash = digest(ticket.as_bytes());
            let row = db
                .query(
                    "SELECT project,role FROM invitation WHERE ticket=?",
                    [hash.as_str()],
                )
                .await?
                .next()
                .await?
                .context("Invalid invitation")?;
            db.execute(
                "INSERT OR IGNORE INTO member VALUES(?,?,?)",
                params![row.get::<String>(0)?, a, row.get::<String>(1)?],
            )
            .await?;
            db.execute("DELETE FROM invitation WHERE ticket=?", [hash])
                .await?;
        }
        Request::StartPairing => return pairing::start(db, &session.get::<String>(1)?, None).await,
        Request::StartProjectPairing { project } => {
            return pairing::start(db, &session.get::<String>(1)?, Some(&project)).await;
        }
        Request::PairingProject { id } => {
            return pairing::project(db, &session.get::<String>(1)?, a, &id).await;
        }
        Request::CheckPairing { id } => {
            return pairing::check(db, &session.get::<String>(1)?, &id).await;
        }
        Request::ApprovePairing { id, code } => {
            return pairing::approve(db, &session.get::<String>(1)?, a, &id, &code).await;
        }
        Request::RenameDevice { name } => {
            let name = name.trim();
            ensure!(
                !name.is_empty() && name.chars().count() <= 40 && !name.contains(char::is_control),
                "Invalid device name"
            );
            db.execute(
                "INSERT OR REPLACE INTO device_name VALUES(?,?)",
                params![session.get::<String>(1)?, name],
            )
            .await?;
        }
        Request::Devices => {
            let mut rows = db
                .query(
                    "SELECT d.id,COALESCE(n.name,d.label),d.credential,d.label FROM device d LEFT JOIN device_name n ON n.device=d.id WHERE d.account=? ORDER BY COALESCE(n.name,d.label),d.id",
                    [a],
                )
                .await?;
            let mut devices = Vec::new();
            let current = digest(credential.as_bytes());
            while let Some(row) = rows.next().await? {
                devices.push(json!({
                    "id": row.get::<String>(0)?,
                    "label": row.get::<String>(1)?,
                    "kind": row.get::<String>(3)?,
                    "current": row.get::<String>(2)? == current
                }));
            }
            return Ok(json!(devices));
        }
        Request::Revoke { device } => {
            let removed = db
                .execute(
                    "DELETE FROM device WHERE id=? AND account=?",
                    params![device.as_str(), a],
                )
                .await?;
            ensure!(removed > 0, "Device is not paired with this account");
            db.execute("DELETE FROM device_name WHERE device=?", [device.as_str()])
                .await?;
            db.execute("DELETE FROM pairing WHERE issuer=?", [device])
                .await?;
        }
        Request::AgentsV1 { .. } => bail!("Agents are ephemeral"),
        Request::PairDevice { .. } | Request::CancelPairing { .. } => {
            bail!("Unexpected sign-in")
        }
    }
    Ok(json!(true))
}
pub async fn handle(db: &mut Connection, credential: &str, request: Request) -> Result<Value> {
    // A disconnected or timed-out request can drop this future at any
    // await. Turso rolls back an unfinished transaction on the next access.
    let tx = db
        .transaction_with_behavior(turso::transaction::TransactionBehavior::Immediate)
        .await?;
    let value = run(&tx, credential, request).await?;
    tx.commit().await?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn raw_chunks_enforce_integrity_and_membership_checks() -> Result<()> {
        let storage = turso::Builder::new_local(":memory:").build().await?;
        let mut db = storage.connect()?;
        init(&db).await?;
        let (token, _) = enroll_local(&db, "owner", "Host").await?;
        let project = "a".repeat(32);
        handle(
            &mut db,
            &token,
            Request::Create {
                project: project.clone(),
                name: "Test".into(),
            },
        )
        .await?;
        let data = vec![0, 255, 1, 128, 0];
        let hash = digest(&data);
        assert!(
            binary_chunk(&mut db, &token, &project, &hash, Some(vec![0]))
                .await
                .is_err()
        );
        assert!(
            binary_chunk(&mut db, &token, &project, &hash, Some(data.clone()))
                .await?
                .is_empty()
        );
        assert!(
            binary_chunk(
                &mut db,
                &token,
                &project,
                &hash,
                Some(vec![0; castle_sync::MAX_CHUNK_BYTES + 1])
            )
            .await
            .is_err()
        );
        db.execute("UPDATE member SET role='viewer'", ()).await?;
        assert!(
            binary_chunk(&mut db, &token, &project, &hash, Some(data.clone()))
                .await
                .is_err()
        );
        assert!(
            binary_chunk(&mut db, "bad", &project, &hash, None)
                .await
                .is_err()
        );
        assert_eq!(
            binary_chunk(&mut db, &token, &project, &hash, None).await?,
            data
        );
        db.execute("DELETE FROM member", ()).await?;
        assert!(
            binary_chunk(&mut db, &token, &project, &hash, None)
                .await
                .is_err()
        );
        Ok(())
    }

    #[tokio::test]
    async fn interrupted_enrollment_rolls_back_before_the_next_request() -> Result<()> {
        let storage = turso::Builder::new_local(":memory:").build().await?;
        let mut db = storage.connect()?;
        init(&db).await?;
        {
            let tx = db
                .transaction_with_behavior(turso::transaction::TransactionBehavior::Immediate)
                .await?;
            enroll_local(&tx, "owner", "Interrupted").await?;
        }
        let (secret, _) = enroll_local(&db, "owner", "Host").await?;
        let token = secret.as_str();
        let devices = handle(&mut db, token, Request::Devices).await?;
        assert_eq!(devices.as_array().unwrap().len(), 1);
        Ok(())
    }
}
