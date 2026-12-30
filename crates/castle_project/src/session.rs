//! Only the native app owns a private, partially materialized working tree.
//! File-oriented clients, including the daemon, still get all source files.
use super::*;
use std::sync::{Arc, Mutex, Weak};
use std::time::SystemTime;

#[derive(Default)]
pub struct InitialNotes {
    pub sources: BTreeMap<PathBuf, String>,
    pub modified: BTreeMap<PathBuf, SystemTime>,
    remaining: usize,
}

impl InitialNotes {
    pub(super) fn prepare(&mut self, project: &Project) -> Result<()> {
        let row = project.rt.block_on(async {
            project
                .db
                .query(
                    "SELECT count(*),coalesce(sum(size),0) FROM entry WHERE kind='text'",
                    (),
                )
                .await?
                .next()
                .await?
                .context("Missing text statistics")
        })?;
        // Small libraries stay fully file-backed. Bound the handoff even if a
        // project contains a very large number of multi-megabyte documents.
        if row.get::<i64>(0)? >= 512 || row.get::<i64>(1)? >= 8 * 1024 * 1024 {
            self.remaining = 96 * 1024 * 1024;
        }
        Ok(())
    }

    pub(super) fn can_defer(&self, name: &str, bytes: usize) -> bool {
        self.remaining > 0
            && bytes <= self.remaining
            && matches!(
                name.split_once('/').map(|p| p.0),
                Some("notes" | "wiki" | "personal" | "journal" | "projects" | "playlists")
            )
            && (name.ends_with(".md") || name.ends_with(".mdx"))
            && !name.split('/').any(|p| p.starts_with('.'))
    }

    pub(super) fn insert(&mut self, path: PathBuf, source: String, ns: i64) -> Result<()> {
        let delta = Duration::from_nanos(ns.unsigned_abs());
        let modified = if ns >= 0 {
            UNIX_EPOCH.checked_add(delta)
        } else {
            UNIX_EPOCH.checked_sub(delta)
        };
        self.modified
            .insert(path.clone(), modified.context("Invalid note timestamp")?);
        self.remaining -= source.len();
        self.sources.insert(path, source);
        Ok(())
    }
}

impl Library {
    pub fn open_app(path: &Path) -> Result<(Self, InitialNotes)> {
        let mut initial = InitialNotes::default();
        // Keep the existing bounded handoff for eagerly extracted sources
        // (including small projects and file-backed records).
        let mut eager = BTreeMap::new();
        let library = Self::open_mode(path, true, true, Some(&mut eager), Some(&mut initial))?;
        initial.sources.append(&mut eager);
        Ok((library, initial))
    }

    pub fn deferred_count(&self, parent: &Path) -> usize {
        self.deferred_folders
            .get(parent)
            .copied()
            .unwrap_or_default()
    }

    pub fn has_deferred_notes(&self) -> bool {
        !self.deferred.is_empty()
    }

    pub fn materialize_note(&mut self, relative: &str) -> Result<bool> {
        validate_path(relative)?;
        let path = self.root.join(relative);
        if !self.deferred.contains(&path) {
            return Ok(false);
        }
        let parent = path.parent().context("Missing note parent")?;
        ensure!(
            parent.canonicalize()? == parent,
            "The note directory has changed"
        );
        // Preserve the existing working file on any collision. Failed
        // extraction only affects the staging directory.
        let dir = tempfile::tempdir_in(parent)?;
        self.project.rt.block_on(self.project.extract_entries(
            dir.path(),
            false,
            Selection::One(relative),
            None,
            None,
        ))?;
        let temp = tempfile::TempPath::try_from_path(dir.path().join(relative))?;
        temp.persist_noclobber(&path)?;
        self.record_materialized(relative)?;
        Ok(true)
    }

    pub(super) fn record_materialized(&mut self, relative: &str) -> Result<()> {
        let path = self.root.join(relative);
        self.known.insert(relative.to_owned(), Stamp::read(&path)?);
        if self.deferred.remove(&path)
            && let Some(count) = self.deferred_folders.get_mut(path.parent().unwrap())
        {
            *count -= 1;
        }
        Ok(())
    }

    pub fn materialize_all(&mut self) -> Result<()> {
        if self.deferred.is_empty() {
            return Ok(());
        }
        // A structural edit needs all sources. Reuse the ordered cursor and
        // bounded parallel writes instead of opening one query per note.
        let staging = tempfile::tempdir_in(&self.root)?;
        self.project.rt.block_on(self.project.extract_entries(
            staging.path(),
            false,
            Selection::Deferred(self),
            None,
            None,
        ))?;
        while let Some(path) = self.deferred.first() {
            let name = project_path(&self.root, path)?;
            let parent = path.parent().context("Missing note parent")?;
            ensure!(
                parent.canonicalize()? == parent,
                "The note directory has changed"
            );
            let temp = tempfile::TempPath::try_from_path(staging.path().join(&name))?;
            temp.persist_noclobber(path)?;
            self.record_materialized(&name)?;
        }
        Ok(())
    }

    pub fn image_resolver(&self) -> ImageResolver {
        ImageResolver(self.images.as_ref().map(Arc::downgrade))
    }
}

/// A snapshot never keeps the owning database or its session directory alive.
#[derive(Clone, Debug, Default)]
pub struct ImageResolver(Option<Weak<Images>>);

pub(super) struct Images {
    root: PathBuf,
    marker: String,
    database: turso::Database,
    directory: tempfile::TempDir,
    files: Mutex<std::collections::VecDeque<(PathBuf, u64)>>,
}

impl Images {
    pub(super) fn new(project: &Project, root: &Path) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            root: root.into(),
            marker: project.marker.clone().context("Missing image marker")?,
            database: project.database.clone(),
            directory: tempfile::tempdir()?,
            files: Mutex::default(),
        }))
    }
}

impl ImageResolver {
    /// Resolve a validated asset inside the current library. Cache originals
    /// outside the working tree so displaying an image never journals an edit.
    pub fn resolve(&self, path: PathBuf) -> Result<PathBuf> {
        let Some(images) = &self.0 else {
            return Ok(path);
        };
        if !path.to_str().is_some_and(media::is_image) || path.metadata()?.len() >= 256 {
            return Ok(path);
        }
        let images = images.upgrade().context("Image session closed")?;
        ensure!(
            path.starts_with(&images.root) && path.canonicalize()? == path,
            "Invalid image path"
        );
        let Ok(reference) = fs::read_to_string(&path) else {
            return Ok(path);
        };
        let Some((token, rest)) = reference.split_once(' ') else {
            return Ok(path);
        };
        if token != images.marker {
            return Ok(path);
        }
        let (digest, size) = rest.split_once(' ').context("Invalid image reference")?;
        ensure!(castle_sync::valid_id(digest, 64), "Invalid image ID");
        let size = size.parse::<u64>()?;
        let dest = images
            .directory
            .path()
            .join(digest)
            .with_extension(path.extension().unwrap());
        let mut files = images
            .files
            .lock()
            .map_err(|_| anyhow::anyhow!("Image cache unavailable"))?;
        if let Some(i) = files.iter().position(|(file, _)| file == &dest) {
            files.remove(i);
        }
        if !dest.is_file() {
            let mut output = tempfile::NamedTempFile::new_in(images.directory.path())?;
            let mut writer = HashWriter {
                out: output.as_file_mut().try_clone()?,
                hash: Sha256::new(),
            };
            let db = images.database.connect()?;
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(copy_bytes(&db, digest, 0, size, &mut writer))?;
            writer.finish(output.path(), size, digest, 0)?;
            output.persist_noclobber(&dest)?;
        }
        let mut used = files.iter().map(|(_, n)| n).sum::<u64>();
        while !files.is_empty()
            && (files.len() >= 128 || used.saturating_add(size) > 128 * 1024 * 1024)
        {
            let (old, n) = files.pop_front().unwrap();
            let _ = fs::remove_file(old);
            used -= n;
        }
        files.push_back((dest.clone(), size));
        Ok(dest)
    }
}
