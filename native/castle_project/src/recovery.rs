//! Reconstruct pending content in a new, independent project. The journal
//! contains only the changes that were awaiting upload on the exporting device.
use super::*;
use castle_sync::{Change, Content, validate_change};
use std::io::{BufRead, BufReader};

#[derive(Debug, PartialEq, Eq)]
pub struct RecoverySummary {
    pub restored: usize,
    pub deleted: usize,
}

pub fn import_recovery(archive: &Path, destination: &Path) -> Result<RecoverySummary> {
    let parent = destination_parent(destination)?;
    ensure!(is_project(archive), "Choose a .castle recovery archive");
    let staging = tempfile::tempdir_in(parent)?;
    let source = staging.path().join("archive");
    let output = staging.path().join("project");
    fs::create_dir(&source)?;
    fs::create_dir(&output)?;
    {
        // Do not reclaim, checkpoint, or sync the user's archive.
        let project = Project::connect(archive, false)?;
        ensure!(!project.sync_enabled, "Choose an exported recovery archive");
        project.extract(&source, false)?;
    }
    let recovery = source.join("recovery");
    let log = File::open(recovery.join("changes.ndjson"))
        .context("Choose an archive created with Export pending edits")?;
    let mut latest = HashMap::<String, Change>::new();
    let mut operations = HashSet::new();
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
        validate_change(&change)?;
        ensure!(
            operations.insert(change.operation.clone()),
            "Duplicate recovery operation"
        );
        // Parent operations can already have been acknowledged by the server.
        if let Some(previous) = latest.get(&change.identity) {
            ensure!(
                change.parent.as_ref() == Some(&previous.operation),
                "Out-of-order recovery edits"
            );
        }
        latest.insert(change.identity.clone(), change);
    }

    let mut entries = BTreeMap::new();
    let mut deleted = 0;
    for change in latest.into_values() {
        let Some(entry) = change.entry else {
            deleted += 1;
            continue;
        };
        ensure!(
            entries
                .insert(entry.path, (entry.content, change.stash_date))
                .is_none(),
            "Two recovered items use the same path"
        );
    }
    ensure!(
        !entries.is_empty(),
        "This archive has no surviving pending content"
    );
    let restored = entries.len();
    let mut dates = HashMap::new();
    for (name, (content, date)) in entries {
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
        if let Some(date) = date {
            dates.insert(name, date);
        }
    }
    Project::import_with_dates(&output, destination, &dates)?;
    Ok(RecoverySummary { restored, deleted })
}
