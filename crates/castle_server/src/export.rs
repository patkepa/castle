use super::*;
use castle_sync::{Content, Request as CloudRequest, Revision, digest};
use std::io::Write;
use turso::params;

/// Materialize a consistent server snapshot under a private temporary directory.
pub async fn project(
    db: &mut Connection,
    credential: &str,
    id: &str,
) -> Result<tempfile::NamedTempFile> {
    let snapshot = store::handle(
        db,
        credential,
        CloudRequest::Snapshot {
            project: id.to_owned(),
        },
    )
    .await?;
    let revisions: Vec<Revision> = serde_json::from_value(snapshot)?;
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("source");
    std::fs::create_dir(&root)?;
    for revision in revisions {
        let Some(entry) = revision.result else {
            continue;
        };
        let path = root.join(&entry.path);
        std::fs::create_dir_all(path.parent().context("Missing entry parent")?)?;
        match entry.content {
            Content::Directory => std::fs::create_dir_all(path)?,
            Content::Text { source } => {
                std::fs::File::create_new(path)?.write_all(source.as_bytes())?
            }
            Content::Binary { chunks, .. } => {
                let mut file = std::fs::File::create_new(path)?;
                for hash in chunks {
                    let bytes = db
                        .query(
                            "SELECT data FROM blob WHERE project=? AND digest=?",
                            params![id, hash.as_str()],
                        )
                        .await?
                        .next()
                        .await?
                        .context("Missing attachment chunk")?
                        .get::<Vec<u8>>(0)?;
                    ensure!(digest(&bytes) == hash, "Invalid stored chunk");
                    file.write_all(&bytes)?;
                }
            }
        }
    }
    tokio::task::spawn_blocking(move || {
        let path = dir.path().join("export.castle");
        castle_project::Project::import(&root, &path)?;
        let mut output = tempfile::NamedTempFile::new()?;
        std::io::copy(&mut std::fs::File::open(path)?, &mut output)?;
        use std::io::Seek;
        output.rewind()?;
        Ok(output)
    })
    .await?
}
