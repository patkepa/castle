//! Private recovery files stay outside the shared project and are replaced
//! atomically. An empty queue has no file.
use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::Result;
use serde::{Serialize, de::DeserializeOwned};

pub(super) fn path(cache: &Path, project: &Path, kind: &str) -> PathBuf {
    let identity = castle_runtime::source_revision(&format!("{:?}", project.as_os_str()));
    cache
        .join("task-drafts")
        .join(format!("{identity}-{kind}.json"))
}

pub(super) fn load<T: DeserializeOwned + Default>(path: &Path) -> Result<T> {
    match fs::File::open(path) {
        Ok(file) => Ok(serde_json::from_reader(file)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn save(path: &Path, value: Option<&impl Serialize>) -> Result<()> {
    let Some(value) = value else {
        return match fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    };
    let folder = path.parent().unwrap();
    fs::create_dir_all(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    serde_json::to_writer(&mut file, value)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
