//! Reading and saving ink, and keeping it with its note through Trash.
use super::*;
use crate::drawings::{self, DrawingChange, DrawingFile, DrawingPage};
use crate::source_storage::prepare_validated_parent;

impl CastleService {
    pub fn drawings(&self, page: &DrawingPage) -> Result<DrawingFile> {
        match drawings::read(&self.library_root.join(page.file()?))? {
            Some(source) => drawings::parse(&source),
            None => Ok(page.empty()),
        }
    }

    pub fn edit_drawings(
        &mut self,
        page: &DrawingPage,
        change: DrawingChange,
    ) -> Result<DrawingFile> {
        let relative = page.file()?;
        let path = self.library_root.join(&relative);
        let original = drawings::read(&path)?;
        let mut file = match &original {
            Some(source) => drawings::parse(source)?,
            None => page.empty(),
        };
        file.apply(change)?;
        let source = file.serialize()?;
        if original.as_ref() == Some(&source) {
            return Ok(file);
        }
        if original.is_some() {
            atomic_replace(&path, source.as_bytes())?;
        } else {
            let parents = prepare_validated_parent(&self.library_root, &relative)?;
            drawings::create(&path, &source)?;
            self.keep_parents(parents);
        }
        self.record_source(path, original, source_revision(&source));
        Ok(file)
    }

    /// Saves a note together with the ink that its edits have moved.
    pub fn save_note(
        &mut self,
        input: SaveSourceInput,
        change: DrawingChange,
    ) -> Result<SaveSourceResult> {
        let page = DrawingPage::Note(input.note_id.clone());
        let saved = self.save_source(input)?;
        if !change.is_empty() {
            self.edit_drawings(&page, change)?;
        }
        Ok(saved)
    }

    /// Puts the ink of notes that went to Trash where only restoring them
    /// finds it. A new note with the same ID then starts without any.
    pub(super) fn trash_drawings(&mut self, notes: &[String], trash_id: &str) -> Result<()> {
        let folder = drawings::trash_folder(trash_id);
        for note_id in notes {
            let relative = drawings::note_file(note_id);
            let from = self.library_root.join(&relative);
            if !from.try_exists()? {
                continue;
            }
            let name = relative.rsplit('/').next().unwrap_or(&relative);
            let to = format!("{folder}/{name}");
            let parents = prepare_validated_parent(&self.library_root, &to)?;
            let to = self.library_root.join(to);
            rename_source(&from, &to)?;
            self.keep_parents(parents);
            self.record_drawing_move(from, to);
        }
        Ok(())
    }

    pub(super) fn restore_drawings(&mut self, trash_id: &str) -> Result<()> {
        let folder = self.library_root.join(drawings::trash_folder(trash_id));
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries.collect::<std::io::Result<Vec<_>>>()?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            let name = entry.file_name();
            let to = format!("{}/notes/{}", drawings::FOLDER, name.to_string_lossy());
            let parents = prepare_validated_parent(&self.library_root, &to)?;
            let to = self.library_root.join(to);
            // Ink drawn since, on a note that took the name, is not replaced.
            if to.try_exists()? {
                continue;
            }
            rename_source(&entry.path(), &to)?;
            self.keep_parents(parents);
            self.record_drawing_move(entry.path(), to);
        }
        Ok(())
    }

    /// The notes in a folder, by ID.
    pub(super) fn notes_within(&self, directory: &str) -> Vec<String> {
        let prefix = format!("{directory}/");
        let notes = self.source_files_by_note_id.iter();
        notes
            .filter(|(_, file)| file.starts_with(&prefix))
            .map(|(id, _)| id.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture() -> (tempfile::TempDir, CastleService) {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("library");
        fs::create_dir_all(library.join("notes/trip")).unwrap();
        fs::write(library.join("notes/hello.md"), "# Hello\n\nOriginal.\n").unwrap();
        fs::write(library.join("notes/trip/plan.md"), "# Plan\n").unwrap();
        let project = root.path().join("Library.castle");
        castle_project::Project::import(&library, &project).unwrap();
        let service = CastleService::open(ServiceOptions {
            library_root: project,
            repository_root: root.path().to_owned(),
            daemon_cache: None,
        })
        .unwrap();
        (root, service)
    }

    fn put(id: &str) -> DrawingChange {
        DrawingChange {
            put: vec![json!({"id": id, "points": "0,0"})],
            remove: vec![],
        }
    }

    fn note(id: &str) -> DrawingPage {
        DrawingPage::Note(id.into())
    }

    fn ids(service: &CastleService, page: &DrawingPage) -> Vec<String> {
        let file = service.drawings(page).unwrap();
        let ids = file.strokes.iter().map(|stroke| stroke["id"].as_str());
        ids.map(|id| id.unwrap().to_owned()).collect()
    }

    fn draw(service: &mut CastleService, page: &DrawingPage, id: &str) {
        service.commit_drawings(page, put(id)).unwrap();
    }

    #[test]
    fn note_and_calendar_ink_leave_unopened_notes_deferred() -> Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("library");
        fs::create_dir_all(source.join("notes"))?;
        for i in 0..512 {
            fs::write(
                source.join(format!("notes/n-{i}.md")),
                format!("# Note {i}\n"),
            )?;
        }
        let project = root.path().join("test.castle");
        castle_project::Project::import(&source, &project)?;
        let open = || {
            CastleService::open_app(
                ServiceOptions {
                    library_root: project.clone(),
                    repository_root: root.path().into(),
                    daemon_cache: None,
                },
                &root.path().join("cache"),
            )
        };
        let mut service = open()?;
        service.prepare_editor("notes/n-0")?;
        let notes = service.library_root.join("notes");
        let pages = [note("notes/n-0"), DrawingPage::Calendar("2026-12".into())];
        for page in &pages {
            for id in ["a", "b"] {
                draw(&mut service, page, id);
                assert_eq!(service.project_library.deferred_count(&notes), 511);
                assert_eq!(fs::read_dir(&notes)?.count(), 1);
            }
        }
        drop(service);
        let reopened = open()?;
        for page in &pages {
            assert_eq!(ids(&reopened, page), ["a", "b"]);
        }
        Ok(())
    }

    fn delete(service: &mut CastleService, id: &str) -> String {
        let source = service.read_source(id).unwrap();
        let input = DeleteSourceInput {
            note_id: source.note_id,
            source_file: source.source_file,
            expected_revision: source.revision,
        };
        service
            .commit_write(|service| service.delete_source(input))
            .unwrap()
            .trash_id
    }

    #[test]
    fn ink_is_there_after_the_project_is_opened_again() {
        let (root, mut service) = fixture();
        let month = DrawingPage::Calendar("2026-12".into());
        assert!(ids(&service, &month).is_empty());
        draw(&mut service, &month, "a");
        draw(&mut service, &note("notes/hello"), "b");
        drop(service);
        let service = CastleService::open(ServiceOptions {
            library_root: root.path().join("Library.castle"),
            repository_root: root.path().to_owned(),
            daemon_cache: None,
        })
        .unwrap();
        assert_eq!(ids(&service, &month), ["a"]);
        assert_eq!(ids(&service, &note("notes/hello")), ["b"]);
        assert!(ids(&service, &note("notes/trip/plan")).is_empty());
    }

    #[test]
    fn a_damaged_drawing_file_is_reported_and_left_alone() {
        let (_root, mut service) = fixture();
        let page = note("notes/hello");
        draw(&mut service, &page, "a");
        let path = service.library_root.join(page.file().unwrap());
        fs::write(&path, "{\"strokes\": [").unwrap();
        assert!(service.drawings(&page).is_err());
        let edit = service.commit_write(|service| service.edit_drawings(&page, put("b")));
        assert!(edit.is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"strokes\": [");
    }

    #[test]
    fn a_note_and_its_moved_ink_are_saved_together_or_not_at_all() {
        let (_root, mut service) = fixture();
        let page = note("notes/hello");
        draw(&mut service, &page, "a");
        let source = service.read_source("notes/hello").unwrap();
        let input = |markdown: &str, revision: &str| SaveSourceInput {
            note_id: "notes/hello".into(),
            source_file: source.source_file.clone(),
            markdown: markdown.into(),
            expected_revision: revision.into(),
        };
        let saved = service
            .commit_write(|service| {
                service.save_note(input("# Hello\n\nNew.\n", &source.revision), put("b"))
            })
            .unwrap();
        assert_eq!(ids(&service, &page), ["a", "b"]);
        let nameless = DrawingChange {
            put: vec![json!({})],
            remove: vec![],
        };
        let failed = service.commit_write(|service| {
            service.save_note(input("# Hello\n\nLost.\n", &saved.revision), nameless)
        });
        assert!(failed.is_err());
        let kept = service.read_source("notes/hello").unwrap();
        assert_eq!(kept.markdown, "# Hello\n\nNew.\n");
        // The other way round, a note that cannot be saved moves no ink.
        let stale = service.commit_write(|service| {
            service.save_note(input("# Hello\n\nStale.\n", &source.revision), put("c"))
        });
        assert!(stale.is_err());
        assert_eq!(ids(&service, &page), ["a", "b"]);
    }

    #[test]
    fn trashing_and_restoring_a_note_or_folder_keeps_its_ink() {
        let (_root, mut service) = fixture();
        let (hello, plan) = (note("notes/hello"), note("notes/trip/plan"));
        draw(&mut service, &hello, "a");
        draw(&mut service, &plan, "b");
        let trashed = delete(&mut service, "notes/hello");
        assert!(ids(&service, &hello).is_empty());
        assert_eq!(ids(&service, &plan), ["b"]);
        service
            .commit_write(|service| service.restore_trash_item(&trashed))
            .unwrap();
        assert_eq!(ids(&service, &hello), ["a"]);

        let folder = service
            .commit_write(|service| {
                service.delete_folder(DeleteFolderInput {
                    source_directory: "notes/trip".into(),
                    recursive: true,
                })
            })
            .unwrap();
        assert!(ids(&service, &plan).is_empty());
        service
            .commit_write(|service| service.restore_trash_item(&folder.trash_id.unwrap()))
            .unwrap();
        assert_eq!(ids(&service, &plan), ["b"]);
        assert_eq!(ids(&service, &hello), ["a"]);
    }

    #[test]
    fn a_note_that_is_moved_keeps_its_ink() {
        let (_root, mut service) = fixture();
        let hello = note("notes/hello");
        draw(&mut service, &hello, "a");
        let source = service.read_source("notes/hello").unwrap();
        let input = MoveSourceInput {
            note_id: source.note_id,
            source_file: source.source_file,
            destination_source_file: "notes/trip/greeting.md".into(),
            expected_revision: source.revision,
        };
        let moved = service
            .commit_write(|service| service.move_source(input))
            .unwrap();
        assert_eq!(moved.source_file, "notes/trip/greeting.md");
        assert_eq!(ids(&service, &note(&moved.note_id)), ["a"]);
    }

    #[test]
    fn undoing_a_deletion_brings_the_ink_back() {
        let (_root, mut service) = fixture();
        let page = note("notes/hello");
        draw(&mut service, &page, "a");
        let trash_id = delete(&mut service, "notes/hello");
        service
            .commit_write(|service| {
                service.restore_source(RestoreSourceInput {
                    note_id: "notes/hello".into(),
                    source_file: "notes/hello.md".into(),
                    trash_id,
                })
            })
            .unwrap();
        assert_eq!(ids(&service, &page), ["a"]);
    }

    #[test]
    fn a_new_note_under_a_trashed_name_has_no_ink() {
        let (_root, mut service) = fixture();
        let page = note("notes/hello");
        draw(&mut service, &page, "a");
        delete(&mut service, "notes/hello");
        service
            .commit_write(|service| {
                service.create_source(CreateSourceInput {
                    note_id: "notes/hello".into(),
                    source_file: "notes/hello.md".into(),
                    markdown: "# Hello again\n".into(),
                })
            })
            .unwrap();
        assert!(ids(&service, &page).is_empty());
    }

    #[test]
    fn drawing_does_not_recompile_the_library() {
        let (_root, mut service) = fixture();
        assert!(!service.library_changed_since_publication().unwrap());
        draw(&mut service, &note("notes/hello"), "a");
        assert!(!service.library_changed_since_publication().unwrap());
    }

    #[test]
    fn the_drawings_folder_is_not_a_collection() {
        let (_root, mut service) = fixture();
        draw(&mut service, &note("notes/hello"), "a");
        service.refresh().unwrap();
        assert!(!crate::is_custom_collection(drawings::FOLDER));
        assert!(service.create_named_folder("", drawings::FOLDER).is_err());
    }
}
