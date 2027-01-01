//! Keep the inverse of each filesystem edit until the project accepts the
//! whole command. A command may touch both ends of a relation or move a
//! rewritten record into a newly created directory.
use super::*;
use crate::drawings::{DrawingChange, DrawingFile, DrawingPage};
use crate::source_storage::CreatedParents;

#[derive(Default)]
pub(super) struct Writes {
    undo: Vec<Undo>,
    parents: Vec<CreatedParents>,
    scan: Option<castle_project::LiveFileScan>,
}

enum Undo {
    Source {
        path: PathBuf,
        original: Option<String>,
        written: String,
    },
    Rename {
        from: PathBuf,
        to: PathBuf,
    },
    /// Ink that followed its note into or out of Trash.
    Drawing {
        from: PathBuf,
        to: PathBuf,
    },
    Folder(PathBuf),
}

impl CastleService {
    /// Roll back the working files only if the edit or its transaction failed.
    /// The project tracks any checkpoint still pending after the commit.
    pub fn commit_write<T>(&mut self, edit: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        // Structural operations can walk or move arbitrary paths. Restore
        // those files before invoking the existing file-based operations.
        if self.project_library.has_deferred_notes() {
            self.project_library.materialize_all()?;
            self.refresh_if_changed()?;
        }
        self.commit_prepared(edit)
    }

    pub fn prepare_editor(&mut self, note_id: &str) -> Result<()> {
        if let Some(relative) = self.source_files_by_note_id.get(note_id)
            && self.project_library.materialize_note(relative)?
        {
            let path = self.library_root.join(relative);
            let metadata = path.metadata()?;
            self.fingerprint.record(path, &metadata);
        }
        Ok(())
    }

    pub fn commit_note_write<T>(
        &mut self,
        note_id: &str,
        edit: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        self.prepare_editor(note_id)?;
        self.commit_prepared(edit)
    }

    /// New tasks resolve links from the catalog and only write a fresh path.
    /// create_source falls back to a full scan if another file also changed.
    pub fn commit_create_task(&mut self, input: CreateTaskInput) -> Result<TaskMutationResult> {
        self.commit_prepared(|service| service.create_task(input))
    }

    pub fn commit_calendar_event(
        &mut self,
        fields: CalendarEventFields,
        edit: Option<CalendarEventEdit>,
    ) -> Result<SaveSourceResult> {
        // Creating a record uses the in-memory catalog and a fresh path in
        // events/. A date move can rewrite links in other working files.
        if edit.is_none() {
            self.commit_prepared(|service| service.save_calendar_event(fields, None))
        } else {
            self.commit_write(|service| service.save_calendar_event(fields, edit))
        }
    }

    /// A standalone ink edit only touches its drawing file. In particular it
    /// never needs to extract the Markdown of other notes, even on Calendar.
    pub fn commit_drawings(
        &mut self,
        page: &DrawingPage,
        change: DrawingChange,
    ) -> Result<DrawingFile> {
        self.commit_prepared(|service| {
            // Reuse the single-file transaction on subsequent strokes. The
            // first stroke may also create directories and needs a fresh scan.
            let scan = service.project_library.unchanged_live_files(|_, _| true);
            service.writes.as_mut().unwrap().scan = scan;
            service.edit_drawings(page, change)
        })
    }

    fn commit_prepared<T>(&mut self, edit: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        assert!(self.writes.is_none());
        self.writes = Some(Writes::default());
        let result = edit(self);
        let mut writes = self.writes.take().unwrap();
        let result = result.and_then(|value| {
            match (writes.undo.as_slice(), writes.scan.take()) {
                ([Undo::Source { path, .. }], Some(scan)) => {
                    self.project_library.commit_live_file(scan, Some(path))?;
                }
                ([], Some(scan)) => self.project_library.commit_live_file(scan, None)?,
                _ => self.project_library.commit_live_edit()?,
            }
            Ok(value)
        });
        match result {
            Ok(value) => {
                for parents in writes.parents {
                    parents.keep();
                }
                Ok(value)
            }
            Err(error) if !writes.undo.is_empty() => {
                self.rollback_writes(writes)
                    .with_context(|| format!("Could not restore the library after {error:#}"))?;
                Err(error)
            }
            Err(error) => Err(error),
        }
    }

    pub(super) fn preflight_source_edit(&mut self) -> Result<()> {
        let Some(writes) = &mut self.writes else {
            self.refresh_if_changed()?;
            return Ok(());
        };
        if writes.undo.is_empty()
            && let Some(scan) = self.fingerprint.unchanged_for_edit(&self.project_library)
        {
            writes.scan = Some(scan);
        } else if self.scan_for_source_edit()? != self.fingerprint {
            self.refresh()?;
        }
        Ok(())
    }

    /// Share the file metadata walk with the project transaction. A second
    /// source edit, ink, rename or folder change requires a fresh commit scan.
    pub(super) fn scan_for_source_edit(&mut self) -> Result<LibraryFingerprint> {
        if let Some(writes) = &mut self.writes
            && writes.undo.is_empty()
        {
            let (fingerprint, scan) = LibraryFingerprint::scan_for_edit(&self.project_library)?;
            writes.scan = Some(scan);
            return Ok(fingerprint);
        }
        LibraryFingerprint::read(&self.library_root)
    }

    pub(crate) fn keep_parents(&mut self, parents: CreatedParents) {
        if let Some(writes) = &mut self.writes {
            writes.parents.push(parents);
        } else {
            parents.keep();
        }
    }

    pub(super) fn record_source(
        &mut self,
        path: PathBuf,
        original: Option<String>,
        written: String,
    ) {
        if let Some(writes) = &mut self.writes {
            writes.undo.push(Undo::Source {
                path,
                original,
                written,
            });
        }
    }

    pub(super) fn record_folder(&mut self, path: PathBuf) {
        if let Some(writes) = &mut self.writes {
            writes.undo.push(Undo::Folder(path));
        }
    }

    pub(super) fn record_rename(&mut self, from: &Path, to: &Path) {
        self.track_move(from, to);
        if let Some(writes) = &mut self.writes {
            writes.undo.push(Undo::Rename {
                from: from.to_owned(),
                to: to.to_owned(),
            });
        }
    }

    /// Sync tells drawings apart by their path, so it is not told of moves.
    pub(super) fn record_drawing_move(&mut self, from: PathBuf, to: PathBuf) {
        if let Some(writes) = &mut self.writes {
            writes.undo.push(Undo::Drawing { from, to });
        }
    }

    fn track_move(&mut self, from: &Path, to: &Path) {
        let relative = |path: &Path| {
            path.strip_prefix(&self.library_root)
                .unwrap()
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/")
        };
        self.project_library
            .record_move(&relative(from), &relative(to));
    }

    fn rollback_writes(&mut self, writes: Writes) -> Result<()> {
        let trash = self.library_root.join(".castle/trash");
        for undo in writes.undo.into_iter().rev() {
            match undo {
                Undo::Source {
                    path,
                    original,
                    written,
                } => {
                    assert_revision(&fs::read_to_string(&path)?, &written)?;
                    if let Some(text) = original {
                        atomic_replace(&path, text.as_bytes())?;
                    } else {
                        fs::remove_file(&path)?;
                        sync_directory(path.parent().unwrap_or(&self.library_root));
                    }
                }
                Undo::Folder(path) => fs::remove_dir(path)?,
                Undo::Drawing { from, to } => rename_source(&to, &from)?,
                Undo::Rename { from, to } => {
                    if from.starts_with(&trash) {
                        fs::create_dir_all(from.parent().unwrap())?;
                    }
                    rename_source(&to, &from)?;
                    self.track_move(&to, &from);
                    if to.starts_with(&trash) {
                        prune_empty_trash_directories(to.parent().unwrap(), &trash);
                    }
                }
            }
        }
        drop(writes.parents);
        self.refresh()
    }
}
