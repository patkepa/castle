//! Reconstruct pending content in a new, independent project. The journal
//! contains only the changes that were awaiting upload on the exporting device.
use super::*;
use castle_sync::{Change, Content, validate_change};
use std::io::{BufRead, BufReader};

#[derive(Debug, PartialEq, Eq)]
pub struct RecoverySummary {
    pub restored: usize,
    pub deleted: usize,
    pub unavailable: usize,
}

/// Earlier browser replicas exported a JSON object. Only the outbox holds
/// unsent edits. Discard cached entries, cursor and server-side conflicts.
#[derive(serde::Deserialize)]
struct LocalChanges {
    pending: Vec<Change>,
}

fn read_changes(archive: &Path, source: &Path) -> Result<HashMap<String, Change>> {
    let mut latest = HashMap::<String, Change>::new();
    let mut operations = HashSet::new();
    let mut record = |change: Change| -> Result<()> {
        validate_change(&change)?;
        ensure!(
            operations.insert(change.operation.clone()),
            "Duplicate recovery operation"
        );
        // Parent operations can already have been acknowledged by the server.
        if let Some(previous) = latest.get(&change.identity) {
            // Restoring ink from Trash recreates the path with its original
            // deterministic identity, but the deletion removed its head.
            let restored_drawing = previous.entry.is_none()
                && change.parent.is_none()
                && !change.parent_pending
                && change.entry.as_ref().is_some_and(|entry| {
                    castle_sync::drawing_identity(&entry.path).as_ref() == Some(&change.identity)
                });
            ensure!(
                restored_drawing || change.parent.as_ref() == Some(&previous.operation),
                "Out-of-order recovery edits"
            );
        }
        latest.insert(change.identity.clone(), change);
        Ok(())
    };

    if archive
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        let file = File::open(archive)?;
        let export: LocalChanges = serde_json::from_reader(BufReader::new(file))
            .context("Choose a JSON file created with Export local changes")?;
        for change in export.pending {
            ensure!(
                change
                    .entry
                    .as_ref()
                    .is_some_and(|e| matches!(e.content, Content::Text { .. })),
                "Expected a pending text edit"
            );
            record(change)?;
        }
        return Ok(latest);
    }

    ensure!(
        is_project(archive),
        "Choose a .castle recovery archive or JSON export"
    );
    {
        // Do not reclaim, checkpoint, or sync the user's archive.
        let project = Project::connect(archive, false)?;
        ensure!(!project.sync_enabled, "Choose an exported recovery archive");
        project.extract(source, false)?;
    }
    let log = File::open(source.join("recovery/changes.ndjson"))
        .context("Choose an archive created with Export pending edits")?;
    let mut reader = BufReader::new(log);
    let mut line = Vec::new();
    // A JSON-escaped control character can occupy six bytes.
    const MAX_RECORD: u64 = 6 * MAX_TEXT + CHUNK as u64;
    loop {
        line.clear();
        let size = reader
            .by_ref()
            .take(MAX_RECORD + 1)
            .read_until(b'\n', &mut line)?;
        if size == 0 {
            break;
        }
        ensure!(size as u64 <= MAX_RECORD, "Oversized recovery record");
        let change: Change = serde_json::from_slice(&line).context("Invalid recovery record")?;
        record(change)?;
    }
    Ok(latest)
}

pub fn import_recovery(archive: &Path, destination: &Path) -> Result<RecoverySummary> {
    let parent = destination_parent(destination)?;
    let staging = tempfile::tempdir_in(parent)?;
    let source = staging.path().join("archive");
    let output = staging.path().join("project");
    fs::create_dir(&source)?;
    fs::create_dir(&output)?;
    let latest = read_changes(archive, &source)?;
    let recovery = source.join("recovery");
    let missing = recovery.join("remote-only.json");
    let remote_only: HashSet<String> = if missing.try_exists()? {
        serde_json::from_reader(BufReader::new(File::open(missing)?))?
    } else {
        HashSet::new()
    };
    let mut unavailable = 0;
    let mut entries = BTreeMap::new();
    let mut deleted = 0;
    for change in latest.into_values() {
        let Some(entry) = change.entry else {
            deleted += 1;
            continue;
        };
        // Unmarked missing or corrupt chunks still fail recovery.
        if let Content::Binary { digest, .. } = &entry.content
            && remote_only.contains(digest)
        {
            unavailable += 1;
            continue;
        }
        ensure!(
            entries.insert(entry.path, entry.content).is_none(),
            "Two recovered items use the same path"
        );
    }
    ensure!(
        !entries.is_empty(),
        "This archive has no surviving pending content"
    );
    let restored = entries.len();
    for (name, content) in entries {
        validate_path(&name)?;
        let path = output.join(&name);
        fs::create_dir_all(path.parent().context("Missing recovery parent")?)?;
        match content {
            Content::Directory => fs::create_dir(&path)?,
            Content::Text { source } => File::create_new(&path)?.write_all(source.as_bytes())?,
            Content::Binary {
                size,
                digest,
                chunks,
            } => {
                let mut file = File::create_new(&path)?;
                let mut hash = Sha256::new();
                let mut remaining = size;
                for chunk in chunks {
                    let mut bytes = Vec::new();
                    File::open(recovery.join("chunks").join(&chunk))
                        .with_context(|| format!("Missing attachment chunk for {name}"))?
                        .take(CHUNK as u64 + 1)
                        .read_to_end(&mut bytes)?;
                    ensure!(
                        bytes.len() as u64 == remaining.min(CHUNK as u64)
                            && castle_sync::digest(&bytes) == chunk,
                        "Corrupt attachment chunk for {name}"
                    );
                    file.write_all(&bytes)?;
                    hash.update(&bytes);
                    remaining -= bytes.len() as u64;
                }
                ensure!(
                    remaining == 0 && format!("{:x}", hash.finalize()) == digest,
                    "Attachment integrity check failed for {name}"
                );
            }
        }
    }
    Project::import(&output, destination)?;
    Ok(RecoverySummary {
        restored,
        deleted,
        unavailable,
    })
}
