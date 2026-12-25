use super::*;
use crate::source_storage::prepare_validated_parent;
use anyhow::ensure;
use std::io::Read;
use walkdir::WalkDir;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashItem {
    pub id: String,
    pub original_path: String,
    pub title: Option<String>,
    pub deleted_ms: i64,
    pub folder: bool,
}

// A damaged note should still appear in Trash. Read only the beginning of
// each record, and fall back to its filename if no title is available.
fn deleted_title(path: &Path) -> Option<String> {
    let mut buffer = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(8192)
        .read_to_end(&mut buffer)
        .ok()?;
    let note = crate::frontmatter::parse_markdown(&String::from_utf8_lossy(&buffer)).ok()?;
    note.frontmatter
        .get("title")
        .and_then(|value| value.as_str())
        .or_else(|| {
            note.content
                .lines()
                .find_map(|line| line.trim().strip_prefix("# "))
        })
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(|title| title.chars().take(200).collect())
}

impl CastleService {
    pub fn trash_items(&self) -> Result<Vec<TrashItem>> {
        let root = self.library_root.join(".castle/trash");
        if !root.try_exists()? {
            return Ok(Vec::new());
        }
        ensure!(root.canonicalize()? == root, "Invalid Trash location");
        let mut items = Vec::new();
        for group in fs::read_dir(&root)? {
            let group = group?;
            if !group.file_type()?.is_dir() {
                continue;
            }
            let name = group.file_name().to_string_lossy().into_owned();
            let Some(deleted_ms) = name.split('-').next().and_then(|s| s.parse::<i64>().ok())
            else {
                continue;
            };
            let depth = name
                .rsplit_once("-d")
                .and_then(|(_, n)| n.parse::<usize>().ok());
            let base = group.path();
            let mut walk = WalkDir::new(&base).min_depth(1).into_iter();
            while let Some(entry) = walk.next() {
                let entry = entry?;
                let relative = entry
                    .path()
                    .strip_prefix(&base)?
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/");
                let folder = entry.file_type().is_dir();
                let original = if let Some(path) = relative.strip_prefix("folders/") {
                    if !folder || validate_source_directory(path).is_err() {
                        continue;
                    }
                    // Older deletions did not encode the depth. Their first missing
                    // ancestor is the root to restore, with every descendant intact.
                    if let Some(depth) = depth {
                        if entry.depth() != depth.saturating_add(1) {
                            continue;
                        }
                    } else if self.library_root.join(path).is_dir()
                        && fs::read_dir(entry.path())?.all(|child| {
                            child
                                .and_then(|child| child.file_type())
                                .is_ok_and(|ty| ty.is_dir())
                        })
                    {
                        continue;
                    }
                    walk.skip_current_dir();
                    path
                } else {
                    if !entry.file_type().is_file()
                        || validate_source_file_metadata(&relative).is_err()
                    {
                        continue;
                    }
                    &relative
                };
                items.push(TrashItem {
                    id: format!("{name}/{relative}"),
                    original_path: original.to_owned(),
                    title: if folder {
                        None
                    } else {
                        deleted_title(entry.path())
                    },
                    deleted_ms,
                    folder,
                });
            }
        }
        items.sort_by(|a, b| {
            b.deleted_ms
                .cmp(&a.deleted_ms)
                .then_with(|| a.original_path.cmp(&b.original_path))
        });
        Ok(items)
    }

    /// Resolve the destination from the current Trash listing, never from a UI-supplied path.
    pub fn restore_trash_item(&mut self, id: &str) -> Result<()> {
        validate_trash_id(id)?;
        let item = self
            .trash_items()?
            .into_iter()
            .find(|item| item.id == id)
            .context("That item is no longer in Trash. Refresh and try again.")?;
        let trash = self.library_root.join(".castle/trash");
        let source = trash.join(id);
        ensure!(source.canonicalize()? == source, "Invalid Trash location");
        if item.folder {
            for entry in WalkDir::new(&source) {
                let ty = entry?.file_type();
                ensure!(
                    ty.is_dir() || ty.is_file(),
                    "Cannot restore links or special files"
                );
            }
        }
        let path = &item.original_path;
        let parents = if path.contains('/') {
            self.ensure_collection_exists(path)?;
            Some(prepare_validated_parent(&self.library_root, path)?)
        } else {
            None
        };
        let destination = self.library_root.join(path);
        ensure!(
            !destination.try_exists()?,
            "{path} already exists. Move or rename it before restoring."
        );
        rename_source(&source, &destination)?;
        if let Err(error) = self.refresh() {
            rename_source(&destination, &source)?;
            return Err(error);
        }
        self.record_rename(&source, &destination);
        self.restore_drawings(id)?;
        if let Some(parents) = parents {
            self.keep_parents(parents);
        }
        prune_empty_trash_directories(source.parent().unwrap_or(&trash), &trash);
        Ok(())
    }
}
