mod drawings;
mod trash;
mod writes;
pub use trash::TrashItem;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

use anyhow::{Context, Result, anyhow, bail};
use castle_contracts::{
    CONTENT_CONTRACT_VERSION, CreateTaskInput, DeleteTaskInput, DeleteTaskResult, EntityDelta,
    MutateTaskInput, PersonMutationResult, ProtocolHandshake, RestoreTaskInput, Task, TaskCommand,
    TaskFields, TaskMutationResult, TaskRelationKind, UpdatePersonInput,
};
pub use castle_contracts::{
    CompilationDelta, CreateFolderInput, CreateFolderResult, CreateSourceInput, DeleteFolderInput,
    DeleteFolderResult, DeleteSourceInput, DeleteSourceResult, MoveSourceInput, MoveSourceResult,
    RestoreSourceInput, SaveSourceInput, SaveSourceResult, ServiceState, SourceDocument,
};
use chrono::Local;

use crate::canvas::{CanvasDocument, CanvasLibrary, canvas_address, replace_canvas_address};
use crate::compiler::compile_source_override;
use crate::frontmatter::parse_markdown;
use crate::library_creation;
use crate::normalization::first_string;
use crate::source_storage::{
    LibraryFingerprint, assert_contained, assert_revision, atomic_replace, ensure_explicit_note_id,
    open_new_private, prepare_folder_trash_destination as storage_folder_trash_destination,
    prepare_parent, prepare_trash_destination as storage_trash_destination,
    prune_empty_trash_directories, rename_source, replace_note_id, source_document,
    source_revision, source_route, sync_directory, temporary_sibling, validate_markdown,
    validate_new_source_file, validate_note_id, validate_revision, validate_source_directory,
    validate_source_file_metadata, validate_source_identity, validate_trash_id,
    without_markdown_extension,
};
use crate::structured_mutations::{
    ResolvedTaskFields, append_task_checklist, create_task_markdown, read_task_relation,
    remove_task_checklist, task_slug, toggle_task_checklist, update_person_markdown,
    update_task_markdown, update_task_placement_markdown, update_task_status_markdown,
    write_task_relation,
};
use crate::tasks::{BLOCKED_BY_KEY, PARENT_KEY, RELATED_KEY, TaskReferences};
use crate::{
    CalendarEventEdit, CalendarEventFields, CastleCompilation, CompileOptions, IndexProjection,
    SnapshotOptions, build_index_projection, compile_library, write_snapshot,
};

#[derive(Debug, Clone)]
pub struct ServiceOptions {
    pub library_root: PathBuf,
    pub repository_root: PathBuf,
    /// Only the CLI daemon publishes file-based snapshots for other processes.
    pub daemon_cache: Option<PathBuf>,
}

pub struct CastleService {
    pub project_library: castle_project::Library,
    library_root: PathBuf,
    repository_root: PathBuf,
    snapshots: Option<SnapshotOptions>,
    compilation: Arc<CastleCompilation>,
    publication_base: Option<Arc<CastleCompilation>>,
    // The daemon may receive file operations ahead of the next compilation.
    // Share its catalog until one of those operations changes a path.
    source_files_by_note_id: Arc<BTreeMap<String, String>>,
    fingerprint: LibraryFingerprint,
    writes: Option<writes::Writes>,
}

fn count_deferred(library: &castle_project::Library, compilation: &mut CastleCompilation) {
    if library.has_deferred_notes() {
        for folder in &mut compilation.knowledge_base.folders {
            let mut path = library.root().join(&folder.section_id);
            path.extend(&folder.directory);
            folder.entry_count += library.deferred_count(&path);
        }
    }
}

impl CastleService {
    pub fn open(options: ServiceOptions) -> Result<Self> {
        Self::open_mode(options, None)
    }

    pub fn open_app(options: ServiceOptions, cache: &Path) -> Result<Self> {
        anyhow::ensure!(
            options.daemon_cache.is_none(),
            "File clients need a complete working tree"
        );
        Self::open_mode(options, Some(cache))
    }

    fn open_mode(options: ServiceOptions, cache: Option<&Path>) -> Result<Self> {
        let library_root = options.library_root.canonicalize().with_context(|| {
            format!(
                "could not resolve Castle library {}",
                options.library_root.display()
            )
        })?;
        let (project_library, sources, modified) = if cache.is_some() {
            let (library, initial) = castle_project::Library::open_app(&library_root)?;
            (library, initial.sources, initial.modified)
        } else {
            let (library, sources) =
                castle_project::Library::open_live_with_sources(&library_root)?;
            (library, sources, BTreeMap::new())
        };
        let library_root = project_library.root().to_owned();
        let repository_root = options
            .repository_root
            .canonicalize()
            .unwrap_or(options.repository_root);
        let mut compilation = crate::compiler::compile_initial(
            std::borrow::Cow::Owned(CompileOptions {
                source_overrides: sources,
                ..CompileOptions::for_library(&project_library, &repository_root)
            }),
            &modified,
            cache,
        )?;
        count_deferred(&project_library, &mut compilation);
        let snapshots = if let Some(cache) = options.daemon_cache {
            fs::create_dir_all(&cache)?;
            let snapshots = SnapshotOptions {
                generated_path: None,
                public_root: cache.canonicalize()?.join("public"),
            };
            write_snapshot(&compilation, &snapshots)?;
            Some(snapshots)
        } else {
            None
        };
        let fingerprint = LibraryFingerprint::at_open(&project_library);
        let source_files_by_note_id = compilation.source_files_by_note_id.clone();
        Ok(Self {
            project_library,
            library_root,
            repository_root,
            snapshots,
            compilation: Arc::new(compilation),
            publication_base: None,
            source_files_by_note_id,
            fingerprint,
            writes: None,
        })
    }

    pub fn save_project_copy(&mut self, destination: &Path) -> Result<()> {
        self.project_library.save_copy(destination)
    }

    pub fn state(&self) -> Result<ServiceState> {
        Ok(ServiceState {
            protocol: ProtocolHandshake::current([
                "typedContracts",
                "typedMutations",
                "contentDeltas",
            ]),
            generated_at: self.compilation.knowledge_base.generated_at.clone(),
            public_root: self
                .snapshot_options()?
                .public_root
                .to_string_lossy()
                .into_owned(),
        })
    }

    pub fn index_projection(&self) -> IndexProjection {
        build_index_projection(&self.compilation)
    }

    pub fn publication_compilation(&self) -> Arc<CastleCompilation> {
        Arc::clone(&self.compilation)
    }

    pub fn snapshot_options(&self) -> Result<&SnapshotOptions> {
        self.snapshots
            .as_ref()
            .context("This session does not publish snapshots to disk")
    }

    pub fn compile_options(&self) -> CompileOptions {
        CompileOptions::new(&self.library_root, &self.repository_root)
    }

    pub fn adopt_publication(&mut self, compilation: CastleCompilation) -> Result<ServiceState> {
        self.snapshot_options()?;
        let fingerprint = LibraryFingerprint::read(&self.library_root)?;
        self.source_files_by_note_id = compilation.source_files_by_note_id.clone();
        self.compilation = Arc::new(compilation);
        self.fingerprint = fingerprint;
        self.publication_base = None;
        self.state()
    }

    pub fn compilation_delta(&self, next: &CastleCompilation) -> Result<CompilationDelta> {
        let delta_started = Instant::now();
        let current = self
            .publication_base
            .as_deref()
            .unwrap_or(self.compilation.as_ref());
        let notes = diff_entities(
            &current.knowledge_base.notes,
            &next.knowledge_base.notes,
            |note| note.id.as_str(),
        );
        let tasks = diff_entities(
            &current.knowledge_base.tasks,
            &next.knowledge_base.tasks,
            |task| task.id.as_str(),
        );
        let calendar_events = diff_entities(
            &current.knowledge_base.calendar_events,
            &next.knowledge_base.calendar_events,
            |event| event.id.as_str(),
        );
        let mut mutable_resource_paths = Vec::new();
        if current.search_index.entries != next.search_index.entries {
            mutable_resource_paths.push("/generated/search-index.json".to_owned());
        }
        if current.relationship_graph != next.relationship_graph {
            mutable_resource_paths.push("/generated/relationship-graph.json".to_owned());
        }
        let delta = CompilationDelta {
            contract_version: CONTENT_CONTRACT_VERSION,
            generated_at: next.knowledge_base.generated_at.clone(),
            sections: next.knowledge_base.sections.clone(),
            folders: next.knowledge_base.folders.clone(),
            notes,
            tasks,
            calendar_events,
            mutable_resource_paths,
        };
        log_mutation_phase("compilation_delta", delta_started);
        Ok(delta)
    }

    pub fn library_changed_since_publication(&self) -> Result<bool> {
        self.fingerprint.changed(&self.library_root)
    }

    pub fn refresh(&mut self) -> Result<()> {
        self.project_library.materialize_all()?;
        let compilation = compile_library(&CompileOptions::for_library(
            &self.project_library,
            &self.repository_root,
        ))?;
        self.install(compilation)
    }

    pub fn refresh_if_changed(&mut self) -> Result<bool> {
        if !self.library_changed_since_publication()? {
            return Ok(false);
        }
        self.refresh()?;
        Ok(true)
    }

    /// Sync knows which file it installed, even if a replacement has the
    /// same timestamp and length. Reuse the parsed library for an isolated
    /// Markdown insertion just as we do for a locally created record.
    pub fn refresh_after_sync(&mut self, update: castle_project::SyncUpdate) -> Result<bool> {
        use castle_project::SyncUpdate;
        if update == SyncUpdate::Unchanged {
            return Ok(false);
        }
        if let SyncUpdate::AddedPath(file) = &update
            && let Some(section) = file.split('/').next()
            && crate::compiler::is_source_section(section)
            && (!crate::is_custom_collection(section)
                || library_creation::has_collection_marker(&self.library_root.join(section)))
        {
            let path = self.library_root.join(file);
            let fingerprint = LibraryFingerprint::read(&self.library_root)?;
            if fingerprint.only_added_path(&self.fingerprint, &path) {
                if path.is_file() {
                    self.publish(crate::compiler::compile_added_source(
                        &self.compilation,
                        &path,
                    )?)?;
                    self.fingerprint = fingerprint;
                    return Ok(true);
                }
                // A year folder can arrive one page ahead of its event.
                // Empty record folders have no Library browser entry.
                if !crate::is_library_section(section) {
                    self.fingerprint = fingerprint;
                    return Ok(false);
                }
            }
        }
        if let SyncUpdate::ReplacedFile(file) = &update
            && self
                .compilation
                .source_notes
                .iter()
                .any(|note| &note.source_file == file)
        {
            let path = self.library_root.join(file);
            if !self
                .fingerprint
                .changed_except(&self.library_root, Some(&path))?
            {
                let metadata = path.metadata()?;
                let compilation =
                    crate::compile_changed_sources(&self.compilation, std::slice::from_ref(file))?;
                self.publish(compilation)?;
                self.fingerprint.record(path, &metadata);
                return Ok(true);
            }
        }
        self.refresh()?;
        Ok(true)
    }

    pub fn read_source(&self, note_id: &str) -> Result<SourceDocument> {
        validate_note_id(note_id)?;
        let (source_path, source_file) = self.resolve_source(note_id)?;
        let markdown = fs::read_to_string(&source_path)
            .with_context(|| format!("could not read {}", source_path.display()))?;
        Ok(source_document(note_id, source_file, markdown))
    }

    pub fn save_source(&mut self, input: SaveSourceInput) -> Result<SaveSourceResult> {
        let mutation_started = Instant::now();
        validate_note_id(&input.note_id)?;
        validate_source_file_metadata(&input.source_file)?;
        validate_markdown(&input.markdown)?;
        validate_revision(&input.expected_revision)?;
        // An incremental save must include changes to other working files.
        self.preflight_source_edit()?;
        log_mutation_phase("refresh_if_changed", mutation_started);
        let (source_path, source_file) = self.resolve_source(&input.note_id)?;
        if input.source_file != source_file {
            bail!("Castle rejected mismatched source-note metadata.");
        }
        let current = fs::read_to_string(&source_path)?;
        assert_revision(&current, &input.expected_revision)?;
        if current == input.markdown {
            return Ok(SaveSourceResult {
                note_id: input.note_id,
                source_file,
                revision: source_revision(&current),
                generated_at: self.compilation.knowledge_base.generated_at.clone(),
                source_generation: None,
                publication_pending: None,
            });
        }

        validate_source_identity(
            &input.note_id,
            &source_file,
            &input.markdown,
            &self.library_root,
        )?;
        let compilation_started = Instant::now();
        let mut compilation =
            compile_source_override(&self.compilation, &source_path, input.markdown.clone())?;
        log_mutation_phase("compile_source_override", compilation_started);
        assert_revision(&fs::read_to_string(&source_path)?, &input.expected_revision)?;
        let replace_started = Instant::now();
        atomic_replace(&source_path, input.markdown.as_bytes())?;
        let revision = source_revision(&input.markdown);
        self.record_source(source_path.clone(), Some(current), revision.clone());
        log_mutation_phase("atomic_replace", replace_started);
        let install_started = Instant::now();
        let metadata = source_path.metadata()?;
        compilation.record_saved_metadata(&input.note_id, &metadata)?;
        self.publish(compilation)?;
        self.fingerprint.record(source_path, &metadata);
        log_mutation_phase("install", install_started);
        log_mutation_phase("save_source_total", mutation_started);
        Ok(SaveSourceResult {
            note_id: input.note_id,
            source_file,
            revision,
            generated_at: self.compilation.knowledge_base.generated_at.clone(),
            source_generation: None,
            publication_pending: None,
        })
    }

    pub fn commit_save_source(&mut self, input: SaveSourceInput) -> Result<SaveSourceResult> {
        validate_note_id(&input.note_id)?;
        validate_source_file_metadata(&input.source_file)?;
        validate_markdown(&input.markdown)?;
        validate_revision(&input.expected_revision)?;
        let (source_path, source_file) = self.resolve_source(&input.note_id)?;
        if input.source_file != source_file {
            bail!("Castle rejected mismatched source-note metadata.");
        }
        let current = fs::read_to_string(&source_path)?;
        assert_revision(&current, &input.expected_revision)?;
        if current == input.markdown {
            return Ok(SaveSourceResult {
                note_id: input.note_id,
                source_file,
                revision: source_revision(&current),
                generated_at: self.compilation.knowledge_base.generated_at.clone(),
                source_generation: None,
                publication_pending: None,
            });
        }
        validate_source_identity(
            &input.note_id,
            &source_file,
            &input.markdown,
            &self.library_root,
        )?;
        assert_revision(&fs::read_to_string(&source_path)?, &input.expected_revision)?;
        atomic_replace(&source_path, input.markdown.as_bytes())?;
        let revision = source_revision(&input.markdown);
        self.record_source(source_path, Some(current), revision.clone());
        Ok(SaveSourceResult {
            note_id: input.note_id,
            source_file,
            revision,
            generated_at: self.compilation.knowledge_base.generated_at.clone(),
            source_generation: None,
            publication_pending: None,
        })
    }

    pub fn commit_move_source(&mut self, input: MoveSourceInput) -> Result<MoveSourceResult> {
        self.move_source_impl(input, None, false)
    }

    pub fn move_source(&mut self, input: MoveSourceInput) -> Result<MoveSourceResult> {
        self.refresh_if_changed()?;
        self.move_source_impl(input, None, true)
    }

    fn move_source_impl(
        &mut self,
        input: MoveSourceInput,
        replacement: Option<String>,
        publish: bool,
    ) -> Result<MoveSourceResult> {
        validate_note_id(&input.note_id)?;
        validate_source_file_metadata(&input.source_file)?;
        validate_new_source_file(&input.destination_source_file)?;
        validate_revision(&input.expected_revision)?;
        let (source_path, source_file) = self.resolve_source(&input.note_id)?;
        if input.source_file != source_file {
            bail!("Castle rejected mismatched source-note metadata.");
        }
        let original_markdown = fs::read_to_string(&source_path)?;
        assert_revision(&original_markdown, &input.expected_revision)?;
        let (destination_path, destination_source_file) =
            self.resolve_new_source(&input.destination_source_file)?;
        let moved_markdown = match replacement {
            Some(markdown) => {
                validate_markdown(&markdown)?;
                markdown
            }
            None => ensure_explicit_note_id(&original_markdown, &input.note_id)?,
        };
        validate_source_identity(
            &input.note_id,
            &destination_source_file,
            &moved_markdown,
            &self.library_root,
        )?;

        assert_revision(&fs::read_to_string(&source_path)?, &input.expected_revision)?;
        let markdown_changed = moved_markdown != original_markdown;
        if markdown_changed {
            atomic_replace(&source_path, moved_markdown.as_bytes())?;
        }
        let revision = source_revision(&moved_markdown);
        if let Err(error) = rename_source(&source_path, &destination_path) {
            if markdown_changed {
                assert_revision(&fs::read_to_string(&source_path)?, &revision)?;
                atomic_replace(&source_path, original_markdown.as_bytes()).with_context(|| {
                    format!("Could not restore the source after a failed move: {error:#}")
                })?;
            }
            return Err(error).with_context(|| {
                format!("Could not move {source_file} to {destination_source_file}")
            });
        }

        if publish {
            let result = (|| {
                let compilation = compile_library(&CompileOptions::for_library(
                    &self.project_library,
                    &self.repository_root,
                ))?;
                if compilation.source_files_by_note_id.get(&input.note_id)
                    != Some(&destination_source_file)
                {
                    bail!("The destination does not appear in the library.");
                }
                self.install(compilation)
            })();
            if let Err(error) = result {
                (|| {
                    assert_revision(&fs::read_to_string(&destination_path)?, &revision)?;
                    rename_source(&destination_path, &source_path)?;
                    if markdown_changed {
                        assert_revision(&fs::read_to_string(&source_path)?, &revision)?;
                        atomic_replace(&source_path, original_markdown.as_bytes())?;
                    }
                    Ok::<_, anyhow::Error>(())
                })()
                .with_context(|| format!("Could not roll back failed note move: {error:#}"))?;
                return Err(error).context("could not publish the note move");
            }
        } else {
            Arc::make_mut(&mut self.source_files_by_note_id)
                .insert(input.note_id.clone(), destination_source_file.clone());
        }
        if markdown_changed {
            self.record_source(
                source_path.clone(),
                Some(original_markdown),
                revision.clone(),
            );
        }
        self.record_rename(&source_path, &destination_path);
        let base = source_route(&destination_source_file);
        let route = if base.ends_with('/')
            || self
                .source_files_by_note_id
                .values()
                .any(|file| file != &destination_source_file && source_route(file) == base)
        {
            crate::source_storage::distinct_route(&base, &destination_source_file)
        } else {
            base
        };
        Ok(MoveSourceResult {
            note_id: input.note_id,
            previous_source_file: source_file,
            source_file: destination_source_file,
            route,
            revision,
            generated_at: self.compilation.knowledge_base.generated_at.clone(),
            source_generation: None,
            publication_pending: None,
        })
    }

    /// Renames a canvas within its folder. Links carry the path of the canvas
    /// they open, so the notes and boards that link to it are updated too.
    pub fn rename_canvas(&mut self, relative: &str, title: &str) -> Result<CanvasDocument> {
        self.refresh_if_changed()?;
        let library_root = self.library_root.clone();
        let library = CanvasLibrary::new(&library_root);
        let (from, to, renamed) = library.rename_paths(relative, title)?;
        if renamed == relative {
            return library.read(relative);
        }
        if let Err(error) = rename_source(&from, &to) {
            let taken = error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|error| error.kind() == std::io::ErrorKind::AlreadyExists);
            if taken {
                bail!("A canvas with this title already exists.");
            }
            return Err(error).context("Could not rename the canvas.");
        }
        self.record_rename(&from, &to);

        let (old, new) = (canvas_address(relative), canvas_address(&renamed));
        let boards = library.list()?.into_iter();
        let boards = boards.map(|file| library_root.join("canvas").join(file.relative_path));
        for path in boards {
            self.replace_canvas_links(path, &old, &new)?;
        }
        let mut notes_changed = false;
        for file in Arc::clone(&self.source_files_by_note_id).values() {
            notes_changed |= self.replace_canvas_links(library_root.join(file), &old, &new)?;
        }
        if notes_changed {
            self.refresh()?;
        }
        library.read(&renamed)
    }

    fn replace_canvas_links(&mut self, path: PathBuf, old: &str, new: &str) -> Result<bool> {
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            // A damaged board has no link to update, and must not block this.
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => return Ok(false),
            Err(error) => {
                return Err(error).with_context(|| format!("could not read {}", path.display()));
            }
        };
        let markdown = matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("md" | "mdx")
        );
        let Some(changed) = replace_canvas_address(&text, old, new, markdown) else {
            return Ok(false);
        };
        atomic_replace(&path, changed.as_bytes())?;
        self.record_source(path, Some(text), source_revision(&changed));
        Ok(true)
    }

    pub fn read_calendar_event(
        &mut self,
        note_id: &str,
    ) -> Result<(castle_contracts::CalendarEvent, SourceDocument)> {
        self.refresh_if_changed()?;
        let source = self.read_source(note_id)?;
        let event = self
            .compilation
            .knowledge_base
            .calendar_events
            .iter()
            .find(|event| event.note_id == note_id)
            .context("Castle could not find that calendar event.")?;
        // Match the source revision to the same compiled version that supplied
        // the structured fields. The file may change after the watcher scan.
        let path = self.resolve_source(note_id)?.0;
        let compilation =
            compile_source_override(&self.compilation, &path, source.markdown.clone())?;
        let event = compilation
            .knowledge_base
            .calendar_events
            .iter()
            .find(|candidate| candidate.id == event.id && candidate.note_id == note_id)
            .context("Castle could not read the current calendar event.")?;
        Ok((event.clone(), source))
    }

    pub fn save_calendar_event(
        &mut self,
        fields: CalendarEventFields,
        edit: Option<CalendarEventEdit>,
    ) -> Result<SaveSourceResult> {
        fields.validate()?;
        self.refresh_if_changed()?;
        let knowledge = &self.compilation.knowledge_base;
        let people = fields
            .people_ids
            .iter()
            .map(|note_id| {
                self.note_wiki_link(note_id)
                    .context("Castle could not resolve an event participant.")
            })
            .collect::<Result<Vec<_>>>()?;
        if let Some(edit) = edit {
            let event = knowledge
                .calendar_events
                .iter()
                .find(|event| event.note_id == edit.note_id)
                .context("Castle could not find that calendar event.")?;
            let source = self.read_source(&edit.note_id)?;
            assert_revision(&source.markdown, &edit.expected_revision)?;
            let markdown = fields.markdown(&event.id, &people, &source.markdown)?;
            let destination = fields.destination(&source.source_file);
            // Imported events can have undated filenames that other notes link to.
            if fields.date == event.date || destination == source.source_file {
                return self.save_source(SaveSourceInput {
                    note_id: source.note_id,
                    source_file: source.source_file,
                    markdown,
                    expected_revision: edit.expected_revision,
                });
            }
            let parents = prepare_parent(&self.library_root, &destination)?;
            let moved = self.move_source_impl(
                MoveSourceInput {
                    note_id: source.note_id,
                    source_file: source.source_file,
                    destination_source_file: destination,
                    expected_revision: edit.expected_revision,
                },
                Some(markdown),
                true,
            )?;
            self.keep_parents(parents);
            return Ok(SaveSourceResult {
                note_id: moved.note_id,
                source_file: moved.source_file,
                revision: moved.revision,
                generated_at: moved.generated_at,
                source_generation: moved.source_generation,
                publication_pending: moved.publication_pending,
            });
        }

        let base = format!("{}_{}", fields.date_slug(), fields.title_slug());
        let (note_id, source_file) = (1..)
            .find_map(|index| {
                let stem = if index == 1 {
                    base.clone()
                } else {
                    format!("{base}_{index}")
                };
                let id = format!("event_{stem}");
                let source = fields.source_file(&stem);
                if self.source_files_by_note_id.contains_key(&id)
                    || knowledge.calendar_events.iter().any(|event| event.id == id)
                {
                    return None;
                }
                match fs::symlink_metadata(self.library_root.join(&source)) {
                    Ok(_) => None,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        Some(Ok((id, source)))
                    }
                    Err(error) => Some(Err(error).context("Could not check the event filename.")),
                }
            })
            .expect("unbounded event filenames")?;
        let markdown = fields.markdown(&note_id, &people, "")?;
        let parents = prepare_parent(&self.library_root, &source_file)?;
        let saved = self.create_source(CreateSourceInput {
            note_id,
            source_file,
            markdown,
        })?;
        self.keep_parents(parents);
        Ok(saved)
    }

    pub fn create_titled_note(&mut self, directory: &str, title: &str) -> Result<SaveSourceResult> {
        self.refresh_if_changed()?;
        let input = library_creation::note_input(directory, title, |id, source| {
            let candidate = self.library_root.join(source);
            let parent = candidate
                .parent()
                .context("Castle rejected an invalid source path.")?
                .canonicalize()?;
            assert_contained(&self.library_root, &parent)?;
            match fs::symlink_metadata(&candidate) {
                Ok(_) => Ok(true),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    Ok(self.compilation.source_files_by_note_id.contains_key(id))
                }
                Err(error) => Err(error).context("could not check the note filename"),
            }
        })?;
        self.create_source(input)
    }

    pub fn create_named_folder(
        &mut self,
        directory: &str,
        name: &str,
    ) -> Result<CreateFolderResult> {
        self.create_folder(library_creation::folder_input(directory, name)?)
    }

    pub fn create_source(&mut self, input: CreateSourceInput) -> Result<SaveSourceResult> {
        validate_note_id(&input.note_id)?;
        validate_markdown(&input.markdown)?;
        let (source_path, source_file) = self.resolve_new_source(&input.source_file)?;
        let mut file = open_new_private(&source_path)?;
        if let Err(reason) = (|| -> Result<()> {
            file.write_all(input.markdown.as_bytes())?;
            file.sync_all()?;
            drop(file);
            sync_directory(source_path.parent().unwrap_or(&self.library_root));
            Ok(())
        })() {
            let _ = fs::remove_file(&source_path);
            return Err(reason);
        }

        let validation = (|| -> Result<()> {
            let mut fingerprint = self.scan_for_source_edit()?;
            let compilation = if source_file.ends_with(".md")
                && fingerprint.only_added_path(&self.fingerprint, &source_path)
            {
                crate::compiler::compile_added_source(&self.compilation, &source_path)?
            } else {
                // A concurrent edit can invalidate a single-file creation.
                // A full file-based compile also needs any unopened notes.
                if self.project_library.has_deferred_notes() {
                    self.project_library.materialize_all()?;
                    fingerprint = self.scan_for_source_edit()?;
                }
                compile_library(&self.compile_options())?
            };
            if compilation.source_files_by_note_id.get(&input.note_id) != Some(&source_file) {
                bail!("Castle could not verify the newly created record.");
            }
            self.publish(compilation)?;
            self.fingerprint = fingerprint;
            Ok(())
        })();
        let revision = source_revision(&input.markdown);
        if let Err(reason) = validation {
            (|| {
                assert_revision(&fs::read_to_string(&source_path)?, &revision)?;
                fs::remove_file(&source_path)?;
                Ok::<_, anyhow::Error>(())
            })()
            .with_context(|| format!("Could not roll back note creation: {reason:#}"))?;
            sync_directory(source_path.parent().unwrap_or(&self.library_root));
            return Err(reason);
        }
        self.record_source(source_path, None, revision.clone());
        Ok(SaveSourceResult {
            note_id: input.note_id,
            source_file,
            revision,
            generated_at: self.compilation.knowledge_base.generated_at.clone(),
            source_generation: None,
            publication_pending: None,
        })
    }

    pub fn create_folder(&mut self, input: CreateFolderInput) -> Result<CreateFolderResult> {
        self.create_folder_impl(input, true)
    }

    pub fn commit_create_folder(&mut self, input: CreateFolderInput) -> Result<CreateFolderResult> {
        self.create_folder_impl(input, false)
    }

    fn create_folder_impl(
        &mut self,
        input: CreateFolderInput,
        publish: bool,
    ) -> Result<CreateFolderResult> {
        self.refresh_if_changed()?;
        let (folder_path, source_directory) = self.resolve_new_folder(&input.source_directory)?;
        fs::create_dir(&folder_path)?;
        sync_directory(folder_path.parent().unwrap_or(&self.library_root));

        let mut marker = None;
        if let Err(reason) = (|| -> Result<()> {
            if crate::is_custom_collection(&source_directory) {
                let path = folder_path.join(library_creation::COLLECTION_MARKER);
                let file = open_new_private(&path)?;
                marker = Some(path);
                file.sync_all()?;
                sync_directory(&folder_path);
            }
            if publish {
                self.refresh()?;
            }
            Ok(())
        })() {
            if let Some(marker) = marker {
                let _ = fs::remove_file(marker);
            }
            let _ = fs::remove_dir(&folder_path);
            sync_directory(folder_path.parent().unwrap_or(&self.library_root));
            return Err(reason);
        }
        self.record_folder(folder_path);
        if let Some(marker) = marker {
            self.record_source(marker, None, source_revision(""));
        }
        Ok(CreateFolderResult {
            source_directory,
            generated_at: self.compilation.knowledge_base.generated_at.clone(),
        })
    }

    /// Saves another version of a note as a note of its own. It takes the
    /// note's name if that is free, and otherwise one like it.
    pub fn save_copy(&mut self, source_file: &str, markdown: &str) -> Result<SaveSourceResult> {
        validate_new_source_file(source_file)?;
        validate_markdown(markdown)?;
        self.refresh_if_changed()?;
        let id = first_string(parse_markdown(markdown)?.frontmatter.get("id"));
        let name = source_file
            .rsplit_once('.')
            .map_or(source_file, |(name, _)| name);
        let is_free = |name: &String| {
            !self.library_root.join(format!("{name}.md")).exists()
                && !self.source_files_by_note_id.contains_key(name)
        };
        let name = std::iter::once(name.to_owned())
            .chain(std::iter::once(format!("{name} (my version)")))
            .chain((2..1_000).map(|number| format!("{name} (my version {number})")))
            .find(is_free)
            .context("There are too many versions of this note already.")?;
        let (note_id, markdown) = if id.is_empty() {
            (name.clone(), markdown.to_owned())
        } else if self.source_files_by_note_id.contains_key(&id) {
            // A record's id must keep its type prefix and snake case.
            let new_id = if crate::records::required_record_type(source_file).is_some() {
                std::iter::once(format!("{id}_my_version"))
                    .chain((2..1_000).map(|n| format!("{id}_my_version_{n}")))
                    .find(|candidate| !self.source_files_by_note_id.contains_key(candidate))
                    .context("There are too many versions of this record already.")?
            } else {
                name.clone()
            };
            let changed = replace_note_id(markdown, &new_id)?;
            (new_id, changed)
        } else {
            (id, markdown.to_owned())
        };
        self.create_source(CreateSourceInput {
            note_id,
            source_file: format!("{name}.md"),
            markdown,
        })
    }

    // The daemon can receive another command before the catalog is recompiled.
    fn check_new_id(&self, id: &str, file: &str) -> Result<()> {
        if let Some(existing) = self.source_files_by_note_id.get(id) {
            bail!("{file}: duplicate note id \"{id}\" already used by {existing}");
        }
        Ok(())
    }

    pub fn commit_create_source(&mut self, input: CreateSourceInput) -> Result<SaveSourceResult> {
        validate_note_id(&input.note_id)?;
        self.check_new_id(&input.note_id, &input.source_file)?;
        validate_markdown(&input.markdown)?;
        let (source_path, source_file) = self.resolve_new_source(&input.source_file)?;
        validate_source_identity(
            &input.note_id,
            &source_file,
            &input.markdown,
            &self.library_root,
        )?;
        let mut file = open_new_private(&source_path)?;
        if let Err(reason) = (|| -> Result<()> {
            file.write_all(input.markdown.as_bytes())?;
            file.sync_all()?;
            drop(file);
            sync_directory(source_path.parent().unwrap_or(&self.library_root));
            Ok(())
        })() {
            let _ = fs::remove_file(&source_path);
            return Err(reason);
        }
        let revision = source_revision(&input.markdown);
        self.record_source(source_path, None, revision.clone());
        Arc::make_mut(&mut self.source_files_by_note_id)
            .insert(input.note_id.clone(), source_file.clone());
        Ok(SaveSourceResult {
            note_id: input.note_id,
            source_file,
            revision,
            generated_at: self.compilation.knowledge_base.generated_at.clone(),
            source_generation: None,
            publication_pending: None,
        })
    }

    pub fn delete_source(&mut self, input: DeleteSourceInput) -> Result<DeleteSourceResult> {
        validate_note_id(&input.note_id)?;
        validate_source_file_metadata(&input.source_file)?;
        validate_revision(&input.expected_revision)?;
        let (source_path, source_file) = self.resolve_source(&input.note_id)?;
        if input.source_file != source_file {
            bail!("Castle rejected mismatched source-note metadata.");
        }
        assert_revision(&fs::read_to_string(&source_path)?, &input.expected_revision)?;
        let removed_path = temporary_sibling(&source_path, "deleted");
        fs::rename(&source_path, &removed_path)?;
        sync_directory(source_path.parent().unwrap_or(&self.library_root));

        let compilation = match compile_library(&self.compile_options()) {
            Ok(compilation) => compilation,
            Err(reason) => {
                fs::rename(&removed_path, &source_path)?;
                sync_directory(source_path.parent().unwrap_or(&self.library_root));
                return Err(reason);
            }
        };
        let (trash_path, trash_id) = match self.prepare_trash_destination(&source_file) {
            Ok(destination) => destination,
            Err(reason) => {
                fs::rename(&removed_path, &source_path)?;
                sync_directory(source_path.parent().unwrap_or(&self.library_root));
                return Err(reason);
            }
        };
        if let Err(reason) = fs::rename(&removed_path, &trash_path) {
            fs::rename(&removed_path, &source_path)?;
            sync_directory(source_path.parent().unwrap_or(&self.library_root));
            return Err(reason.into());
        }
        sync_directory(trash_path.parent().unwrap_or(&self.library_root));
        if let Err(reason) = self.install(compilation) {
            fs::rename(&trash_path, &source_path)?;
            sync_directory(source_path.parent().unwrap_or(&self.library_root));
            let _ = self.refresh();
            return Err(reason);
        }
        self.record_rename(&source_path, &trash_path);
        self.trash_drawings(std::slice::from_ref(&input.note_id), &trash_id)?;
        Ok(DeleteSourceResult {
            note_id: input.note_id,
            source_file,
            generated_at: self.compilation.knowledge_base.generated_at.clone(),
            trash_id,
            source_generation: None,
            publication_pending: None,
        })
    }

    pub fn commit_delete_source(&mut self, input: DeleteSourceInput) -> Result<DeleteSourceResult> {
        validate_note_id(&input.note_id)?;
        validate_source_file_metadata(&input.source_file)?;
        validate_revision(&input.expected_revision)?;
        let (source_path, source_file) = self.resolve_source(&input.note_id)?;
        if input.source_file != source_file {
            bail!("Castle rejected mismatched source-note metadata.");
        }
        assert_revision(&fs::read_to_string(&source_path)?, &input.expected_revision)?;
        let (trash_path, trash_id) = self.prepare_trash_destination(&source_file)?;
        fs::rename(&source_path, &trash_path)?;
        sync_directory(source_path.parent().unwrap_or(&self.library_root));
        sync_directory(trash_path.parent().unwrap_or(&self.library_root));
        Arc::make_mut(&mut self.source_files_by_note_id).remove(&input.note_id);
        self.record_rename(&source_path, &trash_path);
        self.trash_drawings(std::slice::from_ref(&input.note_id), &trash_id)?;
        Ok(DeleteSourceResult {
            note_id: input.note_id,
            source_file,
            generated_at: self.compilation.knowledge_base.generated_at.clone(),
            trash_id,
            source_generation: None,
            publication_pending: None,
        })
    }

    pub fn delete_folder(&mut self, input: DeleteFolderInput) -> Result<DeleteFolderResult> {
        self.trash_folder(input, true)
    }

    pub fn commit_delete_folder(&mut self, input: DeleteFolderInput) -> Result<DeleteFolderResult> {
        self.trash_folder(input, false)
    }

    fn trash_folder(
        &mut self,
        input: DeleteFolderInput,
        refresh: bool,
    ) -> Result<DeleteFolderResult> {
        self.refresh_if_changed()?;
        let (folder_path, source_directory) = self.resolve_folder(&input.source_directory)?;
        let collection = crate::is_custom_collection(&source_directory);
        let entry_count = fs::read_dir(&folder_path)?
            .filter(|entry| {
                !collection
                    || !entry
                        .as_ref()
                        .is_ok_and(|entry| entry.file_name() == library_creation::COLLECTION_MARKER)
            })
            .count();
        if entry_count > 0 && !input.recursive {
            bail!("Castle will not remove a folder containing content without confirmation.");
        }
        let notes = self.notes_within(&source_directory);
        let (trash_path, trash_id) =
            storage_folder_trash_destination(&self.library_root, &source_directory)?;
        rename_source(&folder_path, &trash_path)?;
        if refresh && let Err(reason) = self.refresh() {
            rename_source(&trash_path, &folder_path)?;
            return Err(reason);
        }
        self.record_rename(&folder_path, &trash_path);
        self.trash_drawings(&notes, &trash_id)?;
        Ok(DeleteFolderResult {
            source_directory,
            entry_count,
            trash_id: Some(trash_id),
            generated_at: self.compilation.knowledge_base.generated_at.clone(),
        })
    }

    pub fn restore_source(&mut self, input: RestoreSourceInput) -> Result<SaveSourceResult> {
        validate_note_id(&input.note_id)?;
        validate_source_file_metadata(&input.source_file)?;
        validate_trash_id(&input.trash_id)?;
        let (source_path, source_file) = self.resolve_restore_source(&input.source_file)?;
        let trash_root = self.library_root.join(".castle/trash").canonicalize()?;
        let trash_path = trash_root.join(&input.trash_id).canonicalize()?;
        assert_contained(&trash_root, &trash_path)?;
        if !fs::metadata(&trash_path)?.is_file() {
            bail!("Castle could not find that deleted source document.");
        }
        let markdown = fs::read_to_string(&trash_path)?;
        fs::rename(&trash_path, &source_path)?;
        sync_directory(source_path.parent().unwrap_or(&self.library_root));

        let compilation = match compile_library(&self.compile_options()) {
            Ok(compilation)
                if compilation.source_files_by_note_id.get(&input.note_id)
                    == Some(&source_file) =>
            {
                compilation
            }
            Ok(_) => {
                fs::rename(&source_path, &trash_path)?;
                sync_directory(trash_path.parent().unwrap_or(&self.library_root));
                bail!("Castle could not verify the restored record.");
            }
            Err(reason) => {
                fs::rename(&source_path, &trash_path)?;
                sync_directory(trash_path.parent().unwrap_or(&self.library_root));
                return Err(reason);
            }
        };
        if let Err(reason) = self.install(compilation) {
            fs::rename(&source_path, &trash_path)?;
            sync_directory(trash_path.parent().unwrap_or(&self.library_root));
            let _ = self.refresh();
            return Err(reason);
        }
        self.record_rename(&trash_path, &source_path);
        self.restore_drawings(&input.trash_id)?;
        prune_empty_trash_directories(trash_path.parent().unwrap_or(&trash_root), &trash_root);
        Ok(SaveSourceResult {
            note_id: input.note_id,
            source_file,
            revision: source_revision(&markdown),
            generated_at: self.compilation.knowledge_base.generated_at.clone(),
            source_generation: None,
            publication_pending: None,
        })
    }

    pub fn commit_restore_source(&mut self, input: RestoreSourceInput) -> Result<SaveSourceResult> {
        validate_note_id(&input.note_id)?;
        self.check_new_id(&input.note_id, &input.source_file)?;
        validate_source_file_metadata(&input.source_file)?;
        validate_trash_id(&input.trash_id)?;
        let (source_path, source_file) = self.resolve_restore_source(&input.source_file)?;
        let trash_root = self.library_root.join(".castle/trash").canonicalize()?;
        let trash_path = trash_root.join(&input.trash_id).canonicalize()?;
        assert_contained(&trash_root, &trash_path)?;
        if !fs::metadata(&trash_path)?.is_file() {
            bail!("Castle could not find that deleted source document.");
        }
        let markdown = fs::read_to_string(&trash_path)?;
        validate_source_identity(&input.note_id, &source_file, &markdown, &self.library_root)?;
        fs::rename(&trash_path, &source_path)?;
        sync_directory(source_path.parent().unwrap_or(&self.library_root));
        sync_directory(trash_path.parent().unwrap_or(&trash_root));
        Arc::make_mut(&mut self.source_files_by_note_id)
            .insert(input.note_id.clone(), source_file.clone());
        self.record_rename(&trash_path, &source_path);
        self.restore_drawings(&input.trash_id)?;
        prune_empty_trash_directories(trash_path.parent().unwrap_or(&trash_root), &trash_root);
        Ok(SaveSourceResult {
            note_id: input.note_id,
            source_file,
            revision: source_revision(&markdown),
            generated_at: self.compilation.knowledge_base.generated_at.clone(),
            source_generation: None,
            publication_pending: None,
        })
    }

    pub fn mutate_task(&mut self, input: MutateTaskInput) -> Result<TaskMutationResult> {
        self.mutate_task_at_revision(input, None)
    }

    pub fn mutate_task_at_revision(
        &mut self,
        input: MutateTaskInput,
        expected_revision: Option<&str>,
    ) -> Result<TaskMutationResult> {
        validate_note_id(&input.task_id)?;
        let current = self
            .compilation
            .knowledge_base
            .tasks
            .iter()
            .find(|task| task.id == input.task_id)
            .cloned()
            .ok_or_else(|| anyhow!("Castle could not find that task."))?;
        let source = self.read_source(&current.note_id)?;
        if let Some(expected_revision) = expected_revision {
            assert_revision(&source.markdown, expected_revision)?;
        }
        let today = Local::now().date_naive().format("%Y-%m-%d").to_string();
        let next =
            crate::structured_mutations::reschedule_completion(&current, &input.command, &today)?;
        let markdown = match input.command {
            TaskCommand::Update { mut fields } => {
                // A task without explicit notes displays its Markdown excerpt.
                // Saving another field must not turn that preview into notes.
                if fields.description == current.description
                    && parse_markdown(&source.markdown)?
                        .frontmatter
                        .get("description")
                        .is_none()
                {
                    fields.description.clear();
                }
                let people_links = self.resolve_task_links(&fields)?;
                update_task_markdown(
                    &source.markdown,
                    ResolvedTaskFields {
                        fields: &fields,
                        sort_order: current.sort_order,
                        people_links,
                    },
                    &today,
                )?
            }
            TaskCommand::ChangeStatus { status } => {
                update_task_status_markdown(&source.markdown, status, &today)?
            }
            TaskCommand::Move { status, sort_order } => {
                if !sort_order.is_finite() || sort_order < 0.0 {
                    bail!("Castle rejected an invalid task sort order.");
                }
                update_task_placement_markdown(&source.markdown, status, sort_order, &today)?
            }
            TaskCommand::ToggleSubtask { subtask_id } => {
                let index = current
                    .subtasks
                    .iter()
                    .position(|subtask| subtask.id == subtask_id)
                    .ok_or_else(|| anyhow!("Castle could not find that checklist item."))?;
                toggle_task_checklist(&source.markdown, index)
            }
            TaskCommand::AddSubtask { title } => {
                if title.trim().is_empty() {
                    bail!("A checklist item must have a title.");
                }
                append_task_checklist(&source.markdown, &title)
            }
            TaskCommand::RemoveSubtask { subtask_id } => {
                let index = current
                    .subtasks
                    .iter()
                    .position(|subtask| subtask.id == subtask_id)
                    .ok_or_else(|| anyhow!("Castle could not find that checklist item."))?;
                remove_task_checklist(&source.markdown, index)
            }
            TaskCommand::AddRelation {
                relation,
                target_task_id,
            } => return self.change_task_relation(&current, relation, &target_task_id, true),
            TaskCommand::RemoveRelation {
                relation,
                target_task_id,
            } => return self.change_task_relation(&current, relation, &target_task_id, false),
        };
        let markdown = match next {
            Some(next) => next.apply(&markdown)?,
            None => markdown,
        };
        let result = self.save_source(SaveSourceInput {
            note_id: source.note_id,
            source_file: source.source_file,
            markdown,
            expected_revision: source.revision,
        })?;
        let task = self.current_task(&current.id)?;
        Ok(TaskMutationResult {
            source: result,
            task,
        })
    }

    pub fn create_task(&mut self, input: CreateTaskInput) -> Result<TaskMutationResult> {
        let fields = input.fields;
        if fields.title.trim().is_empty() {
            bail!("A task must have a title.");
        }
        let base = task_slug(&fields.title);
        let used_routes = self
            .compilation
            .knowledge_base
            .tasks
            .iter()
            .map(|task| task.route.as_str())
            .collect::<std::collections::HashSet<_>>();
        let mut slug = base.clone();
        let mut suffix = 2;
        while used_routes.contains(format!("/note/tasks/{slug}").as_str()) {
            slug = format!("{base}_{suffix}");
            suffix += 1;
        }
        let id = format!("task_{slug}");
        let today = Local::now().date_naive().format("%Y-%m-%d").to_string();
        let sort_order = self.next_task_sort_order(&fields);
        let people_links = self.resolve_task_links(&fields)?;
        let markdown = create_task_markdown(&id, &fields, sort_order, &people_links, &today)?;
        let source_file = format!("tasks/{slug}.md");
        let parents = prepare_parent(&self.library_root, &source_file)?;
        let result = self.create_source(CreateSourceInput {
            note_id: id.clone(),
            source_file,
            markdown,
        })?;
        self.keep_parents(parents);
        let task = self.current_task(&id)?;
        Ok(TaskMutationResult {
            source: result,
            task,
        })
    }

    pub fn delete_task(&mut self, input: DeleteTaskInput) -> Result<DeleteTaskResult> {
        validate_note_id(&input.task_id)?;
        let task = self.current_task(&input.task_id)?;
        let source = self.read_source(&task.note_id)?;
        let result = self.delete_source(DeleteSourceInput {
            note_id: source.note_id,
            source_file: source.source_file,
            expected_revision: source.revision,
        })?;
        Ok(DeleteTaskResult {
            source: result,
            task,
        })
    }

    pub fn restore_task(&mut self, input: RestoreTaskInput) -> Result<TaskMutationResult> {
        validate_note_id(&input.task_id)?;
        let result = self.restore_source(RestoreSourceInput {
            note_id: input.note_id,
            source_file: input.source_file,
            trash_id: input.trash_id,
        })?;
        let task = self.current_task(&input.task_id)?;
        Ok(TaskMutationResult {
            source: result,
            task,
        })
    }

    pub fn update_person(&mut self, input: UpdatePersonInput) -> Result<PersonMutationResult> {
        self.update_person_at_revision(input, None)
    }

    pub fn update_person_at_revision(
        &mut self,
        input: UpdatePersonInput,
        expected_revision: Option<&str>,
    ) -> Result<PersonMutationResult> {
        validate_note_id(&input.note_id)?;
        let current = self
            .compilation
            .knowledge_base
            .notes
            .iter()
            .find(|note| note.id == input.note_id && note.section == "people")
            .cloned()
            .ok_or_else(|| anyhow!("Castle could not find that person."))?;
        let source = self.read_source(&current.id)?;
        if let Some(expected_revision) = expected_revision {
            assert_revision(&source.markdown, expected_revision)?;
        }
        let markdown = update_person_markdown(&source.markdown, &input.fields)?;
        let result = self.save_source(SaveSourceInput {
            note_id: source.note_id,
            source_file: source.source_file,
            markdown,
            expected_revision: source.revision,
        })?;
        let note = self
            .compilation
            .knowledge_base
            .notes
            .iter()
            .find(|note| note.id == current.id)
            .cloned()
            .ok_or_else(|| anyhow!("Castle could not reload the updated person."))?;
        Ok(PersonMutationResult {
            source: result,
            note,
        })
    }

    /// Adds or removes a relation between two tasks. Each relation is stored
    /// once, in the frontmatter of the task it describes (a sub-task names its
    /// parent, a blocked task names its blockers), so the change may be
    /// written to the target's file rather than `current`'s.
    fn change_task_relation(
        &mut self,
        current: &Task,
        relation: TaskRelationKind,
        target_id: &str,
        add: bool,
    ) -> Result<TaskMutationResult> {
        validate_note_id(target_id)?;
        let target = self
            .compilation
            .knowledge_base
            .tasks
            .iter()
            .find(|task| task.id == target_id)
            .cloned()
            .ok_or_else(|| anyhow!("Castle could not find the related task."))?;
        if target.id == current.id {
            bail!("A task can't be related to itself.");
        }
        let (writer, other, key) = match relation {
            TaskRelationKind::Parent => (current, &target, PARENT_KEY),
            TaskRelationKind::Child => (&target, current, PARENT_KEY),
            TaskRelationKind::BlockedBy => (current, &target, BLOCKED_BY_KEY),
            TaskRelationKind::Blocking => (&target, current, BLOCKED_BY_KEY),
            TaskRelationKind::Related => (current, &target, RELATED_KEY),
        };
        if add
            && key == PARENT_KEY
            && self.task_reaches(&other.id, &writer.id, |task| {
                vec![task.parent_task_id.as_str()]
            })
        {
            bail!("A task can't be placed under one of its own sub-tasks.");
        }
        if add
            && key == BLOCKED_BY_KEY
            && self.task_reaches(&other.id, &writer.id, |task| {
                task.blocked_by_task_ids
                    .iter()
                    .map(String::as_str)
                    .collect()
            })
        {
            bail!("These tasks would wait on each other.");
        }
        let mut writes = vec![(writer.clone(), other.id.clone())];
        if !add && relation == TaskRelationKind::Related {
            writes.push((other.clone(), writer.id.clone()));
        }
        let mut saved = None;
        for (writer, other_id) in writes {
            let source = self.read_source(&writer.note_id)?;
            let written = read_task_relation(&source.markdown, key)?;
            let task_notes = self
                .compilation
                .source_notes
                .iter()
                .filter(|note| note.section == "tasks")
                .map(AsRef::as_ref)
                .collect::<Vec<_>>();
            let references = TaskReferences::new(&task_notes);
            let names_other = |reference: &String| references.resolve(reference) == Some(&other_id);
            let present = written.iter().any(names_other);
            let next = match (add, present) {
                (true, true) | (false, false) => continue,
                (true, false) if key == PARENT_KEY => vec![self.note_wiki_link(&other_id)?],
                (true, false) => {
                    let mut next = written;
                    next.push(self.note_wiki_link(&other_id)?);
                    next
                }
                (false, true) => written.into_iter().filter(|r| !names_other(r)).collect(),
            };
            let markdown = write_task_relation(&source.markdown, key, &next)?;
            saved = Some(self.save_source(SaveSourceInput {
                note_id: source.note_id,
                source_file: source.source_file,
                markdown,
                expected_revision: source.revision,
            })?);
        }
        let source = match saved {
            Some(saved) => saved,
            None => {
                let source = self.read_source(&current.note_id)?;
                SaveSourceResult {
                    note_id: source.note_id,
                    source_file: source.source_file,
                    revision: source.revision,
                    generated_at: self.compilation.knowledge_base.generated_at.clone(),
                    source_generation: None,
                    publication_pending: None,
                }
            }
        };
        Ok(TaskMutationResult {
            source,
            task: self.current_task(&current.id)?,
        })
    }

    /// Whether following `next` from `start` reaches `goal`.
    fn task_reaches(&self, start: &str, goal: &str, next: impl Fn(&Task) -> Vec<&str>) -> bool {
        let tasks = self
            .compilation
            .knowledge_base
            .tasks
            .iter()
            .map(|task| (task.id.as_str(), task))
            .collect::<HashMap<_, _>>();
        let mut pending = vec![start];
        let mut visited = HashSet::new();
        while let Some(id) = pending.pop() {
            if id == goal {
                return true;
            }
            if visited.insert(id)
                && let Some(task) = tasks.get(id)
            {
                pending.extend(next(task).into_iter().filter(|id| !id.is_empty()));
            }
        }
        false
    }

    fn current_task(&self, task_id: &str) -> Result<Task> {
        self.compilation
            .knowledge_base
            .tasks
            .iter()
            .find(|task| task.id == task_id)
            .cloned()
            .ok_or_else(|| anyhow!("Castle could not reload the updated task."))
    }

    fn resolve_task_links(&self, fields: &TaskFields) -> Result<Vec<String>> {
        fields
            .people_ids
            .iter()
            .map(|note_id| self.note_wiki_link(note_id))
            .collect()
    }

    fn note_wiki_link(&self, note_id: &str) -> Result<String> {
        let note = self
            .compilation
            .knowledge_base
            .notes
            .iter()
            .find(|note| note.id == note_id)
            .ok_or_else(|| anyhow!("Castle could not resolve a task note reference."))?;
        let target = without_markdown_extension(&note.source_file);
        Ok(format!("[[{target}|{}]]", note.title))
    }

    fn next_task_sort_order(&self, fields: &TaskFields) -> f64 {
        self.compilation
            .knowledge_base
            .tasks
            .iter()
            .filter(|task| task.status == fields.status)
            .map(|task| task.sort_order)
            .filter(|order| *order > 0.0 && order.is_finite())
            .fold(0.0, f64::max)
            + 1000.0
    }

    fn install(&mut self, compilation: CastleCompilation) -> Result<()> {
        let fingerprint = LibraryFingerprint::read(&self.library_root)?;
        self.publish(compilation)?;
        self.fingerprint = fingerprint;
        Ok(())
    }

    fn publish(&mut self, mut compilation: CastleCompilation) -> Result<()> {
        count_deferred(&self.project_library, &mut compilation);
        if let Some(snapshots) = &self.snapshots {
            write_snapshot(&compilation, snapshots)?;
            self.publication_base
                .get_or_insert_with(|| Arc::clone(&self.compilation));
        }
        self.source_files_by_note_id = compilation.source_files_by_note_id.clone();
        self.compilation = Arc::new(compilation);
        Ok(())
    }

    fn resolve_source(&self, note_id: &str) -> Result<(PathBuf, String)> {
        let source_file = self
            .source_files_by_note_id
            .get(note_id)
            .cloned()
            .ok_or_else(|| anyhow!("Castle could not find that source note."))?;
        validate_source_file_metadata(&source_file)?;
        let candidate = self.library_root.join(&source_file);
        let canonical = candidate.canonicalize()?;
        assert_contained(&self.library_root, &canonical)?;
        if !fs::metadata(&canonical)?.is_file() {
            bail!("Castle source document is not a regular file.");
        }
        Ok((canonical, source_file))
    }

    fn resolve_new_source(&self, source_file: &str) -> Result<(PathBuf, String)> {
        validate_new_source_file(source_file)?;
        let candidate = self.library_root.join(source_file);
        assert_contained(&self.library_root, &candidate)?;
        let parent = candidate
            .parent()
            .ok_or_else(|| anyhow!("Castle rejected an invalid source path."))?
            .canonicalize()?;
        assert_contained(&self.library_root, &parent)?;
        if candidate.exists() {
            bail!("A Markdown file with that name already exists.");
        }
        Ok((candidate, source_file.replace('\\', "/")))
    }

    fn ensure_collection_exists(&self, path: &str) -> Result<()> {
        let section = path.split('/').next().unwrap_or_default();
        if crate::is_custom_collection(section)
            && !library_creation::has_collection_marker(&self.library_root.join(section))
        {
            bail!("The collection “{section}” is missing. Create or restore it first.");
        }
        Ok(())
    }

    fn resolve_new_folder(&self, source_directory: &str) -> Result<(PathBuf, String)> {
        let candidate = self.library_root.join(source_directory);
        assert_contained(&self.library_root, &candidate)?;
        if !crate::is_library_section(source_directory) {
            validate_source_directory(source_directory)?;
            self.ensure_collection_exists(source_directory)?;
            let parent = candidate
                .parent()
                .ok_or_else(|| anyhow!("Castle rejected an invalid folder path."))?
                .canonicalize()?;
            assert_contained(&self.library_root, &parent)?;
        }
        if candidate.exists() {
            bail!("A folder with that name already exists.");
        }
        Ok((candidate, source_directory.to_owned()))
    }

    fn resolve_folder(&self, source_directory: &str) -> Result<(PathBuf, String)> {
        validate_source_directory(source_directory)?;
        self.ensure_collection_exists(source_directory)?;
        let candidate = self.library_root.join(source_directory);
        assert_contained(&self.library_root, &candidate)?;
        if fs::symlink_metadata(&candidate)?.file_type().is_symlink() {
            bail!("Castle will not remove a symbolic-link folder.");
        }
        let canonical = candidate.canonicalize()?;
        assert_contained(&self.library_root, &canonical)?;
        if !fs::metadata(&canonical)?.is_dir() {
            bail!("Castle could not find that folder.");
        }
        Ok((canonical, source_directory.to_owned()))
    }

    fn resolve_restore_source(&self, source_file: &str) -> Result<(PathBuf, String)> {
        validate_source_file_metadata(source_file)?;
        let candidate = self.library_root.join(source_file);
        assert_contained(&self.library_root, &candidate)?;
        let parent = candidate
            .parent()
            .ok_or_else(|| anyhow!("Castle rejected an invalid source path."))?
            .canonicalize()?;
        assert_contained(&self.library_root, &parent)?;
        if candidate.exists() {
            bail!("A Markdown file with that name already exists.");
        }
        Ok((candidate, source_file.replace('\\', "/")))
    }

    fn prepare_trash_destination(&self, source_file: &str) -> Result<(PathBuf, String)> {
        storage_trash_destination(&self.library_root, source_file)
    }
}

fn log_mutation_phase(phase: &str, started: Instant) {
    if std::env::var_os("CASTLE_PROFILE_MUTATIONS").is_some() {
        eprintln!(
            "[castle:mutation-profile] {phase}={}ms",
            started.elapsed().as_secs_f64() * 1_000.0
        );
    }
}

fn diff_entities<T>(
    previous: &[T],
    next: &[T],
    entity_id: impl for<'a> Fn(&'a T) -> &'a str,
) -> EntityDelta<T>
where
    T: Clone + PartialEq,
{
    let previous_by_id = previous
        .iter()
        .map(|value| (entity_id(value), value))
        .collect::<BTreeMap<_, _>>();
    let next_by_id = next
        .iter()
        .map(|value| (entity_id(value), value))
        .collect::<BTreeMap<_, _>>();
    let upserted = next_by_id
        .iter()
        .filter(|(id, value)| previous_by_id.get(*id).is_none_or(|old| old != *value))
        .map(|(_, value)| (*value).clone())
        .collect();
    let removed_ids = previous_by_id
        .keys()
        .filter(|id| !next_by_id.contains_key(*id))
        .map(|id| (*id).to_owned())
        .collect();
    let next_order = next.iter().map(&entity_id).collect::<Vec<_>>();
    let ordered_ids = (previous.iter().map(&entity_id).collect::<Vec<_>>() != next_order)
        .then(|| next_order.into_iter().map(str::to_owned).collect());
    EntityDelta {
        upserted,
        removed_ids,
        ordered_ids,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service_fixture() -> (tempfile::TempDir, CastleService) {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("library");
        fs::create_dir_all(library.join("notes")).unwrap();
        fs::create_dir_all(library.join("tasks")).unwrap();
        fs::write(library.join("notes/hello.md"), "# Hello\n\nOriginal.\n").unwrap();
        fs::write(
            library.join("tasks/dependent.md"),
            "---\ntype: task\nschema_version: 1\nid: task_dependent\nstatus: todo\ndescription: \"[[notes/hello]]\"\n---\n\n# Dependent\n",
        )
        .unwrap();
        let project = root.path().join("Library.castle");
        castle_project::Project::import(&library, &project).unwrap();
        let service = CastleService::open(ServiceOptions {
            library_root: project,
            repository_root: root.path().to_owned(),
            daemon_cache: Some(root.path().join("cache")),
        })
        .unwrap();
        (root, service)
    }

    #[test]
    fn saves_and_deferred_creations_cannot_change_existing_note_ids() -> Result<()> {
        let (_root, mut service) = service_fixture();
        let note = service.read_source("notes/hello")?;
        let before = service.index_projection().source_fingerprint;
        for id in ["different", "task_dependent"] {
            let input = SaveSourceInput {
                note_id: note.note_id.clone(),
                source_file: note.source_file.clone(),
                markdown: format!("---\nid: {id}\n---\n# Changed"),
                expected_revision: note.revision.clone(),
            };
            assert!(
                service
                    .commit_write(|s| s.save_source(input.clone()))
                    .is_err()
            );
            assert!(
                service
                    .commit_write(|s| s.commit_save_source(input))
                    .is_err()
            );
        }
        let duplicate = CreateSourceInput {
            note_id: note.note_id.clone(),
            source_file: "notes/second.md".into(),
            markdown: "---\nid: notes/hello\n---\n# Other".into(),
        };
        assert!(
            service
                .commit_write(|s| s.commit_create_source(duplicate))
                .is_err()
        );
        assert!(
            !service
                .project_library
                .root()
                .join("notes/second.md")
                .exists()
        );
        assert_eq!(service.read_source("notes/hello")?, note);
        assert_eq!(service.index_projection().source_fingerprint, before);
        Ok(())
    }

    #[test]
    fn moving_imported_notes_keeps_their_header_and_line_endings() -> Result<()> {
        let root = tempfile::tempdir()?;
        let library = root.path().join("input");
        fs::create_dir_all(library.join("notes"))?;
        let project = root.path().join("move.castle");
        let variants = [
            ("", "\n"),
            ("\u{feff}", "\n"),
            ("", "\r\n"),
            ("\u{feff}", "\r\n"),
        ];
        let mut expected = Vec::new();
        for (i, (bom, eol)) in variants.into_iter().enumerate() {
            let body =
                "title: Old title\ntags: [places, travel]\n---\n\nBody.\n".replace('\n', eol);
            fs::write(
                library.join(format!("notes/n{i}.md")),
                format!("{bom}---{eol}{body}"),
            )?;
            expected.push(format!("{bom}---{eol}id: \"notes/n{i}\"{eol}{body}"));
        }
        crate::import_project(&library, &project)?;
        let options = ServiceOptions {
            library_root: project,
            repository_root: root.path().to_owned(),
            daemon_cache: None,
        };
        let mut service = CastleService::open(options.clone())?;
        for i in 0..variants.len() {
            let original = service.read_source(&format!("notes/n{i}"))?;
            service.commit_write(|s| {
                s.move_source(MoveSourceInput {
                    note_id: original.note_id,
                    source_file: original.source_file,
                    expected_revision: original.revision,
                    destination_source_file: format!("notes/moved{i}.md"),
                })
            })?;
        }
        drop(service);
        let reopened = CastleService::open(options)?;
        for (i, markdown) in expected.iter().enumerate() {
            let note = reopened.read_source(&format!("notes/n{i}"))?;
            assert_eq!(note.source_file, format!("notes/moved{i}.md"));
            assert_eq!(&note.markdown, markdown);
            let catalog = &reopened.compilation.knowledge_base.notes[i];
            assert_eq!(catalog.title, "Old title");
            assert_eq!(catalog.tags, ["places", "travel"]);
        }
        Ok(())
    }

    #[test]
    fn committing_saved_sources_includes_external_changes_and_the_whole_command() -> Result<()> {
        let (temp, mut service) = service_fixture();
        let root = service.project_library.root().to_owned();
        fs::write(root.join("notes/added.md"), "# Added elsewhere\n")?;
        let created = service.commit_write(|s| {
            s.create_source(CreateSourceInput {
                note_id: "notes/new".into(),
                source_file: "notes/new.md".into(),
                markdown: "# New\n".into(),
            })
        })?;
        assert_eq!(
            service.read_source("notes/added")?.markdown,
            "# Added elsewhere\n"
        );
        assert!(!service.library_changed_since_publication()?);
        let hello = service.read_source("notes/hello")?;
        service.commit_write(|s| {
            s.save_source(SaveSourceInput {
                note_id: created.note_id,
                source_file: created.source_file,
                expected_revision: created.revision,
                markdown: "# New\n\nFirst edit".into(),
            })?;
            s.save_source(SaveSourceInput {
                note_id: hello.note_id,
                source_file: hello.source_file,
                expected_revision: hello.revision,
                markdown: "# Hello\n\nSecond edit".into(),
            })
        })?;
        assert!(!service.library_changed_since_publication()?);
        drop(service);
        let reopened = castle_project::Library::open(&temp.path().join("Library.castle"))?;
        for (file, expected) in [
            ("added.md", "# Added elsewhere\n"),
            ("new.md", "# New\n\nFirst edit"),
            ("hello.md", "# Hello\n\nSecond edit"),
        ] {
            assert_eq!(
                fs::read_to_string(reopened.root().join("notes").join(file))?,
                expected
            );
        }
        Ok(())
    }

    #[test]
    fn daemon_catalog_tracks_the_open_project_and_synchronous_edits() -> Result<()> {
        let (_root, mut service) = service_fixture();
        let catalog = Path::new(&service.state()?.public_root).join("generated/catalog.json");
        let read_catalog = || -> Result<castle_contracts::KnowledgeBase> {
            Ok(serde_json::from_slice(&fs::read(&catalog)?)?)
        };
        assert_eq!(read_catalog()?, service.compilation.knowledge_base);
        let created = service.create_titled_note("notes", "New entry")?;
        let updated = read_catalog()?;
        assert_eq!(updated, service.compilation.knowledge_base);
        assert!(updated.notes.iter().any(|note| note.id == created.note_id));
        Ok(())
    }

    #[test]
    fn a_copy_gets_a_free_name_and_its_own_id() {
        let (_root, mut service) = service_fixture();
        let plain = "# Hello\n\nMine.\n";
        for (name, id) in [
            ("notes/hello (my version)", "notes/hello (my version)"),
            ("notes/hello (my version 2)", "notes/hello (my version 2)"),
        ] {
            let saved = service.save_copy("notes/hello.md", plain).unwrap();
            assert_eq!(saved.source_file, format!("{name}.md"));
            assert_eq!(saved.note_id, id);
            assert_eq!(service.read_source(id).unwrap().markdown, plain);
        }

        let named = "---\r\ntitle: A # b\r\nid: \"own\" # mine\r\ntags: [x]\r\n---\r\n# Own\r\n";
        let saved = service.save_copy("notes/own.md", named).unwrap();
        assert_eq!(
            (&*saved.note_id, &*saved.source_file),
            ("own", "notes/own.md")
        );
        assert_eq!(service.read_source("own").unwrap().markdown, named);
        let saved = service.save_copy("notes/own.md", named).unwrap();
        assert_eq!(saved.note_id, "notes/own (my version)");
        assert_eq!(
            service.read_source(&saved.note_id).unwrap().markdown,
            named.replace("\"own\"", "\"notes/own (my version)\"")
        );
        assert!(service.save_copy("../own.md", plain).is_err());
    }

    #[test]
    fn keeping_both_versions_of_a_record_preserves_the_original_and_its_comments() {
        let (_root, mut service) = service_fixture();
        let original = service.read_source("task_dependent").unwrap();
        let mine = original
            .markdown
            .replace("id: task_dependent", "'id': task_dependent # mine");
        for suffix in ["my_version", "my_version_2"] {
            let saved = service.save_copy(&original.source_file, &mine).unwrap();
            assert_eq!(saved.note_id, format!("task_dependent_{suffix}"));
            let copy = service.read_source(&saved.note_id).unwrap();
            assert_eq!(
                copy.markdown,
                mine.replace("task_dependent", &saved.note_id)
            );
        }
        assert_eq!(
            service.read_source("task_dependent").unwrap().markdown,
            original.markdown
        );
    }

    #[test]
    fn reads_and_saves_with_optimistic_concurrency() {
        let (_root, mut service) = service_fixture();
        let original = service.read_source("notes/hello").unwrap();
        let saved = service
            .save_source(SaveSourceInput {
                note_id: original.note_id.clone(),
                source_file: original.source_file.clone(),
                markdown: "# Hello\n\nChanged.\n".to_owned(),
                expected_revision: original.revision.clone(),
            })
            .unwrap();
        assert_ne!(saved.revision, original.revision);
        let reason = service
            .save_source(SaveSourceInput {
                note_id: original.note_id,
                source_file: original.source_file,
                markdown: "# Hello\n\nStale.\n".to_owned(),
                expected_revision: original.revision,
            })
            .unwrap_err();
        assert!(reason.downcast_ref::<crate::SourceConflict>().is_some());
    }

    #[test]
    fn calendar_events_keep_their_id_and_metadata_across_date_moves_and_trash() {
        use castle_contracts::{CalendarEventColor, CalendarEventKind, CalendarEventRecurrence};

        let (_root, mut service) = service_fixture();
        let fields = CalendarEventFields {
            title: "Night review".into(),
            description: "Review notes.".into(),
            date: "2026-12-31".into(),
            start_time: "23:45".into(),
            end_time: "00:45".into(),
            end_date: "2027-01-01".into(),
            recurrence: Some(CalendarEventRecurrence::Weekly),
            repeat_until: "2027-01-14".into(),
            kind: CalendarEventKind::Social,
            color: Some(CalendarEventColor::Violet),
            people_ids: Vec::new(),
        };
        service.save_calendar_event(fields.clone(), None).unwrap();
        service.save_calendar_event(fields.clone(), None).unwrap();
        assert!(
            service
                .read_source("event_2026_12_31_night_review_2")
                .is_ok()
        );
        let id = "event_2026_12_31_night_review";
        let (event, source) = service.read_calendar_event(id).unwrap();
        assert_eq!(CalendarEventFields::from(&event), fields);
        assert!(
            parse_markdown(&source.markdown)
                .unwrap()
                .frontmatter
                .get("color")
                .is_none()
        );
        let old_path = service.library_root.join(&source.source_file);
        let original = source.markdown.replace(
            "kind: social\n",
            "kind: social\ntimezone: Europe/Warsaw\ntags:\n  - example\n",
        );
        fs::write(&old_path, &original).unwrap();
        let mut updated = fields;
        updated.title = "Evening review".into();
        updated.date = "2027-01-07".into();
        updated.end_date = "2027-01-08".into();
        let mut edit = CalendarEventEdit {
            note_id: id.into(),
            expected_revision: source.revision,
        };
        assert!(
            service
                .save_calendar_event(updated.clone(), Some(edit.clone()))
                .is_err()
        );
        assert_eq!(fs::read_to_string(&old_path).unwrap(), original);

        let (_, source) = service.read_calendar_event(id).unwrap();
        edit.expected_revision = source.revision;
        let new_file = "events/2027/2027_01_07_night_review.md";
        let new_path = service.library_root.join(new_file);
        fs::create_dir(new_path.parent().unwrap()).unwrap();
        fs::create_dir(&new_path).unwrap();
        assert!(
            service
                .save_calendar_event(updated.clone(), Some(edit.clone()))
                .is_err()
        );
        assert_eq!(fs::read_to_string(&old_path).unwrap(), original);

        fs::remove_dir(&new_path).unwrap();
        let saved = service.save_calendar_event(updated, Some(edit)).unwrap();
        assert!(!old_path.exists());
        let (event, moved) = service.read_calendar_event(id).unwrap();
        assert_eq!(saved.note_id, moved.note_id);
        assert_eq!(saved.source_file, moved.source_file);
        assert_eq!(saved.revision, moved.revision);
        assert_eq!(event.id, id);
        assert_eq!(event.title, "Evening review");
        assert_eq!(event.date, "2027-01-07");
        assert_eq!(event.end_date.as_deref(), Some("2027-01-08"));
        assert_eq!(event.description, "Review notes.");
        assert_eq!(event.color, Some(CalendarEventColor::Violet));
        assert_eq!(moved.source_file, new_file);
        assert!(moved.markdown.contains("timezone: Europe/Warsaw\n"));
        assert!(moved.markdown.contains("tags:\n  - example\n"));

        let deleted = service
            .delete_source(DeleteSourceInput {
                note_id: moved.note_id.clone(),
                source_file: moved.source_file.clone(),
                expected_revision: moved.revision,
            })
            .unwrap();
        assert!(!new_path.exists());
        service
            .restore_source(RestoreSourceInput {
                note_id: moved.note_id,
                source_file: deleted.source_file,
                trash_id: deleted.trash_id,
            })
            .unwrap();
        assert_eq!(fs::read_to_string(new_path).unwrap(), moved.markdown);
    }

    #[test]
    fn task_creation_appends_after_all_tasks_with_the_same_status() {
        let (_root, mut service) = service_fixture();
        let template = service.compilation.knowledge_base.tasks[0].clone();
        Arc::make_mut(&mut service.compilation).knowledge_base.tasks = vec![
            Task {
                id: "task_castle".to_owned(),
                sort_order: 1000.0,
                ..template.clone()
            },
            Task {
                id: "task_voxile".to_owned(),
                sort_order: 9000.0,
                ..template
            },
        ];
        let fields = TaskFields {
            title: "New Castle task".to_owned(),
            description: String::new(),
            status: castle_contracts::TaskStatus::Todo,
            target_date: String::new(),
            target_time: String::new(),
            recurrence: None,
            reminder_minutes: None,
            estimate_minutes: 0,
            people_ids: Vec::new(),
            tags: Vec::new(),
        };

        assert_eq!(service.next_task_sort_order(&fields), 10000.0);
    }

    #[test]
    fn commits_source_changes_without_waiting_for_snapshot_publication() {
        let (_root, mut service) = service_fixture();
        let original_state = service.state().unwrap();
        let original = service.read_source("notes/hello").unwrap();
        let saved = service
            .commit_save_source(SaveSourceInput {
                note_id: original.note_id.clone(),
                source_file: original.source_file.clone(),
                markdown: "# Hello\n\nCommitted quickly.\n".to_owned(),
                expected_revision: original.revision,
            })
            .unwrap();

        assert_ne!(saved.revision, source_revision(&original.markdown));
        assert_eq!(
            service.state().unwrap().generated_at,
            original_state.generated_at
        );
        assert_eq!(
            fs::read_to_string(service.project_library.root().join("notes/hello.md")).unwrap(),
            "# Hello\n\nCommitted quickly.\n"
        );
    }

    #[test]
    fn fast_commits_validate_identity_and_update_the_source_registry() {
        let (_root, mut service) = service_fixture();
        let published = service.publication_compilation();
        assert!(Arc::ptr_eq(
            &published.source_files_by_note_id,
            &service.source_files_by_note_id
        ));
        let original = service.read_source("notes/hello").unwrap();
        assert!(
            service
                .commit_save_source(SaveSourceInput {
                    note_id: original.note_id.clone(),
                    source_file: original.source_file.clone(),
                    markdown: "---\nid: another_note\n---\nChanged.\n".to_owned(),
                    expected_revision: original.revision.clone(),
                })
                .is_err()
        );
        assert_eq!(
            fs::read_to_string(service.project_library.root().join("notes/hello.md")).unwrap(),
            original.markdown
        );

        let created = service
            .commit_create_source(CreateSourceInput {
                note_id: "notes/new_note".to_owned(),
                source_file: "notes/new_note.md".to_owned(),
                markdown: "# New note\n".to_owned(),
            })
            .unwrap();
        assert_eq!(
            service.read_source("notes/new_note").unwrap().markdown,
            "# New note\n"
        );
        let deleted = service
            .commit_delete_source(DeleteSourceInput {
                note_id: created.note_id.clone(),
                source_file: created.source_file.clone(),
                expected_revision: created.revision,
            })
            .unwrap();
        assert!(service.read_source("notes/new_note").is_err());
        service
            .commit_restore_source(RestoreSourceInput {
                note_id: created.note_id,
                source_file: created.source_file,
                trash_id: deleted.trash_id,
            })
            .unwrap();
        assert_eq!(
            service.read_source("notes/new_note").unwrap().markdown,
            "# New note\n"
        );
        let restored = service.read_source("notes/new_note").unwrap();
        let moved = service
            .commit_move_source(MoveSourceInput {
                note_id: restored.note_id,
                source_file: restored.source_file,
                destination_source_file: "notes/renamed_note.md".to_owned(),
                expected_revision: restored.revision,
            })
            .unwrap();
        assert_eq!(moved.previous_source_file, "notes/new_note.md");
        assert_eq!(moved.source_file, "notes/renamed_note.md");
        assert!(
            !service
                .project_library
                .root()
                .join("notes/new_note.md")
                .exists()
        );
        let moved_source = service.read_source("notes/new_note").unwrap();
        assert_eq!(moved_source.source_file, "notes/renamed_note.md");
        assert!(moved_source.markdown.contains("id: \"notes/new_note\""));
        assert!(
            !published
                .source_files_by_note_id
                .contains_key("notes/new_note")
        );
    }

    #[test]
    fn describes_only_changed_catalog_entities_after_publication() {
        let (_root, mut service) = service_fixture();
        let original = service.read_source("task_dependent").unwrap();
        service
            .commit_save_source(SaveSourceInput {
                note_id: original.note_id,
                source_file: original.source_file,
                markdown: original.markdown.replace("status: todo", "status: done"),
                expected_revision: original.revision,
            })
            .unwrap();
        let compile_options = service.compile_options();
        let compilation = compile_library(&compile_options).unwrap();
        let delta = service.compilation_delta(&compilation).unwrap();

        assert_eq!(delta.tasks.upserted.len(), 1);
        assert_eq!(delta.tasks.upserted[0].id, "task_dependent");
        assert_eq!(
            delta.tasks.upserted[0].status,
            castle_contracts::TaskStatus::Done
        );
        assert!(delta.tasks.removed_ids.is_empty());
        assert_eq!(delta.notes.upserted.len(), 1);
        assert_eq!(delta.notes.upserted[0].id, "task_dependent");
        assert!(
            delta
                .mutable_resource_paths
                .contains(&"/generated/search-index.json".to_owned())
        );
    }

    #[test]
    fn synchronous_mutations_keep_the_pre_mutation_publication_base() {
        let (_root, mut service) = service_fixture();
        let original = service.read_source("task_dependent").unwrap();
        service
            .save_source(SaveSourceInput {
                note_id: original.note_id,
                source_file: original.source_file,
                markdown: original.markdown.replace("status: todo", "status: done"),
                expected_revision: original.revision,
            })
            .unwrap();

        let published = service.publication_compilation();
        let delta = service.compilation_delta(&published).unwrap();
        assert_eq!(delta.tasks.upserted.len(), 1);
        assert_eq!(
            delta.tasks.upserted[0].status,
            castle_contracts::TaskStatus::Done
        );

        let published = Arc::unwrap_or_clone(published);
        service.adopt_publication(published).unwrap();
        let adopted = service.publication_compilation();
        assert!(
            service
                .compilation_delta(&adopted)
                .unwrap()
                .tasks
                .upserted
                .is_empty()
        );
    }

    #[test]
    fn rejects_record_moves_to_incompatible_schema_paths_without_mutating_source() {
        let (_root, mut service) = service_fixture();
        let task = service.read_source("task_dependent").unwrap();
        let reason = service
            .commit_move_source(MoveSourceInput {
                note_id: task.note_id,
                source_file: task.source_file,
                destination_source_file: "notes/dependent.md".to_owned(),
                expected_revision: task.revision,
            })
            .unwrap_err();

        assert!(format!("{reason:#}").contains("tasks/"));
        assert!(
            service
                .project_library
                .root()
                .join("tasks/dependent.md")
                .is_file()
        );
        assert!(
            !service
                .project_library
                .root()
                .join("notes/dependent.md")
                .exists()
        );
    }

    #[test]
    fn creates_and_deletes_validated_sources() {
        let (_root, mut service) = service_fixture();
        let created = service
            .create_source(CreateSourceInput {
                note_id: "notes/new_note".to_owned(),
                source_file: "notes/new_note.md".to_owned(),
                markdown: "# New note\n".to_owned(),
            })
            .unwrap();
        assert!(
            service
                .project_library
                .root()
                .join("notes/new_note.md")
                .is_file()
        );
        let deleted = service
            .delete_source(DeleteSourceInput {
                note_id: created.note_id.clone(),
                source_file: created.source_file.clone(),
                expected_revision: created.revision,
            })
            .unwrap();
        assert!(
            !service
                .project_library
                .root()
                .join("notes/new_note.md")
                .exists()
        );
        assert!(
            service
                .project_library
                .root()
                .join(".castle/trash")
                .join(&deleted.trash_id)
                .is_file()
        );

        let restored = service
            .restore_source(RestoreSourceInput {
                note_id: created.note_id,
                source_file: created.source_file,
                trash_id: deleted.trash_id,
            })
            .unwrap();
        assert!(
            service
                .project_library
                .root()
                .join("notes/new_note.md")
                .is_file()
        );
        assert_eq!(restored.revision, source_revision("# New note\n"));
    }

    #[test]
    fn collection_creation_and_removal_protect_reserved_roots() {
        let (_root, mut service) = service_fixture();
        for name in [
            "people",
            "tasks",
            "events",
            "assets",
            "sheets",
            "canvas",
            "shortcuts",
            "folders",
            ".castle",
            "../outside",
            "notes/child",
            "notes",
        ] {
            assert!(service.create_named_folder("", name).is_err(), "{name}");
            assert!(
                service
                    .delete_folder(DeleteFolderInput {
                        source_directory: name.to_owned(),
                        recursive: true,
                    })
                    .is_err(),
                "{name}"
            );
        }
        assert!(service.read_source("notes/hello").is_ok());
        assert!(service.read_source("task_dependent").is_ok());
    }

    #[test]
    fn detects_empty_folders_when_refreshing_a_library() {
        let (_root, mut service) = service_fixture();
        service.create_named_folder("", "field_work").unwrap();
        fs::create_dir(service.library_root.join("field_work/maps")).unwrap();
        assert!(service.refresh_if_changed().unwrap());
        assert!(
            service
                .compilation
                .knowledge_base
                .folders
                .iter()
                .any(|folder| {
                    folder.section_id == "field_work" && folder.directory == ["maps"]
                })
        );
    }

    #[test]
    fn refreshes_for_collection_markers_but_ignores_temporary_files() -> Result<()> {
        let (_root, mut service) = service_fixture();
        service.create_named_folder("", "field_work")?;
        let collection = service.library_root.join("field_work");
        fs::write(collection.join(".save.tmp"), "temporary")?;
        assert!(!service.refresh_if_changed()?);
        let marker = collection.join(library_creation::COLLECTION_MARKER);
        fs::remove_file(&marker)?;
        assert!(service.refresh_if_changed()?);
        fs::write(marker, "")?;
        assert!(service.refresh_if_changed()?);
        assert!(!service.refresh_if_changed()?);
        Ok(())
    }

    #[test]
    fn leaves_unregistered_directories_out_of_the_library_and_trash() -> Result<()> {
        let (_root, mut service) = service_fixture();
        let other = service.library_root.join("other");
        fs::create_dir_all(other.join("nested"))?;
        fs::write(other.join("data.md"), "# Data")?;
        service.refresh()?;
        assert!(service.read_source("other/data").is_err());
        assert!(service.create_named_folder("other", "child").is_err());
        for path in ["other", "other/nested"] {
            assert!(
                service
                    .delete_folder(DeleteFolderInput {
                        source_directory: path.into(),
                        recursive: true,
                    })
                    .is_err()
            );
        }
        assert_eq!(fs::read_to_string(other.join("data.md"))?, "# Data");
        Ok(())
    }

    #[test]
    fn empty_collection_metadata_does_not_prevent_rollback_or_removal() -> Result<()> {
        let (_root, mut service) = service_fixture();
        let aborted: Result<()> = service.commit_write(|service| {
            service.create_named_folder("", "archive")?;
            bail!("cancel this transaction")
        });
        assert!(aborted.is_err());
        assert!(!service.library_root.join("archive").exists());
        let folder = service.create_named_folder("", "archive")?;
        let removed = service.delete_folder(DeleteFolderInput {
            source_directory: folder.source_directory,
            recursive: false,
        })?;
        assert_eq!(removed.entry_count, 0);
        service.restore_trash_item(&removed.trash_id.unwrap())?;
        service.create_named_folder("archive", "child")?;
        Ok(())
    }

    #[test]
    fn creates_empty_folders_and_moves_populated_folders_to_trash() {
        let (_root, mut service) = service_fixture();
        let created = service
            .create_folder(CreateFolderInput {
                source_directory: "notes/reference".to_owned(),
            })
            .unwrap();
        assert_eq!(created.source_directory, "notes/reference");
        assert!(
            service
                .project_library
                .root()
                .join("notes/reference")
                .is_dir()
        );
        assert!(
            service
                .compilation
                .knowledge_base
                .folders
                .iter()
                .any(|folder| folder.section_id == "notes" && folder.directory == ["reference"])
        );

        fs::write(
            service
                .project_library
                .root()
                .join("notes/reference/attachment.txt"),
            "keep this safe",
        )
        .unwrap();
        let reason = service
            .delete_folder(DeleteFolderInput {
                source_directory: "notes/reference".to_owned(),
                recursive: false,
            })
            .unwrap_err();
        assert!(format!("{reason:#}").contains("without confirmation"));
        assert!(
            service
                .project_library
                .root()
                .join("notes/reference/attachment.txt")
                .is_file()
        );

        let deleted = service
            .delete_folder(DeleteFolderInput {
                source_directory: "notes/reference".to_owned(),
                recursive: true,
            })
            .unwrap();
        let trash_id = deleted
            .trash_id
            .expect("populated folder is moved to trash");
        assert!(
            !service
                .project_library
                .root()
                .join("notes/reference")
                .exists()
        );
        assert!(
            service
                .project_library
                .root()
                .join(".castle/trash")
                .join(trash_id)
                .join("attachment.txt")
                .is_file()
        );
    }

    #[test]
    fn trash_survives_reopen_and_never_replaces_a_new_note() -> Result<()> {
        let (temp, mut service) = service_fixture();
        let created = service.create_titled_note("notes", "Recover me")?;
        let doc = service.read_source(&created.note_id)?;
        let deleted = service.delete_source(DeleteSourceInput {
            note_id: doc.note_id,
            source_file: doc.source_file.clone(),
            expected_revision: doc.revision,
        })?;
        service.project_library.commit()?;
        drop(service);
        let mut service = CastleService::open(ServiceOptions {
            library_root: temp.path().join("Library.castle"),
            repository_root: temp.path().into(),
            daemon_cache: Some(temp.path().join("cache")),
        })?;
        let items = service.trash_items()?;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, deleted.trash_id);
        assert_eq!(items[0].original_path, doc.source_file);
        assert_eq!(items[0].title.as_deref(), Some("Recover me"));
        assert!(!items[0].folder);
        assert!(service.restore_trash_item("../notes/hello.md").is_err());
        let target = service.library_root.join(&doc.source_file);
        fs::write(&target, "# Replacement")?;
        assert!(service.restore_trash_item(&deleted.trash_id).is_err());
        assert_eq!(fs::read_to_string(&target)?, "# Replacement");
        fs::remove_file(&target)?;
        service.restore_trash_item(&deleted.trash_id)?;
        assert_eq!(
            service.read_source(&created.note_id)?.markdown,
            doc.markdown
        );
        assert!(service.trash_items()?.is_empty());
        assert!(service.restore_trash_item(&deleted.trash_id).is_err());
        Ok(())
    }

    #[test]
    fn restores_nested_folders_including_empty_children_and_legacy_deletions() -> Result<()> {
        let (_temp, mut service) = service_fixture();
        let path = "notes/parent/inner";
        let folder = service.library_root.join(path);
        fs::create_dir_all(folder.join("empty"))?;
        fs::write(folder.join("child.md"), "# Child")?;
        let id = service
            .delete_folder(DeleteFolderInput {
                source_directory: path.into(),
                recursive: true,
            })?
            .trash_id
            .unwrap();
        assert_eq!(service.trash_items()?[0].original_path, path);
        fs::create_dir(&folder)?;
        assert!(service.restore_trash_item(&id).is_err());
        fs::remove_dir(&folder)?;
        fs::remove_dir(folder.parent().unwrap())?;
        service.restore_trash_item(&id)?;
        assert_eq!(fs::read_to_string(folder.join("child.md"))?, "# Child");
        assert!(folder.join("empty").is_dir());
        let legacy = service
            .library_root
            .join(".castle/trash/123-45-6/folders/notes/parent");
        fs::create_dir_all(&legacy)?;
        fs::rename(&folder, legacy.join("inner"))?;
        let item = service.trash_items()?.pop().unwrap();
        assert_eq!(item.original_path, path);
        service.restore_trash_item(&item.id)?;
        assert!(folder.join("empty").is_dir());
        Ok(())
    }

    #[test]
    fn rolls_back_invalid_saves_creates_and_deletes() {
        let (_root, mut service) = service_fixture();
        let original = service.read_source("notes/hello").unwrap();
        assert!(
            service
                .save_source(SaveSourceInput {
                    note_id: original.note_id.clone(),
                    source_file: original.source_file.clone(),
                    markdown: "---\ninvalid: [\n---\n".to_owned(),
                    expected_revision: original.revision.clone(),
                })
                .is_err()
        );
        assert_eq!(
            fs::read_to_string(service.project_library.root().join("notes/hello.md")).unwrap(),
            original.markdown
        );

        assert!(
            service
                .create_source(CreateSourceInput {
                    note_id: "notes/invalid".to_owned(),
                    source_file: "notes/invalid.md".to_owned(),
                    markdown: "---\ntype: unsupported\n---\n".to_owned(),
                })
                .is_err()
        );
        assert!(
            !service
                .project_library
                .root()
                .join("notes/invalid.md")
                .exists()
        );

        assert!(
            service
                .delete_source(DeleteSourceInput {
                    note_id: original.note_id,
                    source_file: original.source_file,
                    expected_revision: original.revision,
                })
                .is_err()
        );
        assert_eq!(
            fs::read_to_string(service.project_library.root().join("notes/hello.md")).unwrap(),
            original.markdown
        );
    }

    #[test]
    fn saving_refreshes_folder_membership_and_counts_hidden_entries() -> Result<()> {
        let (_root, mut service) = service_fixture();
        let nested = service.project_library.root().join("notes/group/empty");
        fs::create_dir_all(&nested)?;
        fs::write(nested.parent().unwrap().join("other.md"), "# Other\n")?;
        for i in 0..3 {
            if i == 1 {
                fs::write(nested.join(".hidden"), "hidden")?;
                assert!(!service.library_changed_since_publication()?);
            } else if i == 2 {
                fs::remove_dir_all(&nested)?;
            }
            let original = service.read_source("notes/hello")?;
            service.save_source(SaveSourceInput {
                note_id: original.note_id,
                source_file: original.source_file,
                markdown: format!("# Hello\n\nEdit {i}.\n"),
                expected_revision: original.revision,
            })?;
            let full = compile_library(&CompileOptions::for_library(
                &service.project_library,
                &service.repository_root,
            ))?;
            assert_eq!(
                service.compilation.knowledge_base.folders,
                full.knowledge_base.folders
            );
            assert_eq!(
                service.compilation.knowledge_base.sections,
                full.knowledge_base.sections
            );
        }
        Ok(())
    }

    #[test]
    fn saving_one_note_keeps_external_creation_and_deletion_detectable() -> Result<()> {
        let (_root, mut service) = service_fixture();
        let original = service.read_source("notes/hello")?;
        service.save_source(SaveSourceInput {
            note_id: original.note_id,
            source_file: original.source_file,
            markdown: "# Hello\n\nChanged here.\n".into(),
            expected_revision: original.revision,
        })?;
        assert!(!service.refresh_if_changed()?);
        let path = service.project_library.root().join("notes/extra.md");
        fs::write(&path, "# Extra\n")?;
        assert!(service.refresh_if_changed()?);
        fs::remove_file(path)?;
        assert!(service.refresh_if_changed()?);
        assert!(!service.refresh_if_changed()?);
        Ok(())
    }

    #[test]
    fn sync_recompiles_the_replaced_note_and_detects_other_working_tree_changes() -> Result<()> {
        use castle_project::SyncUpdate;
        let (_root, mut service) = service_fixture();
        let before = service.publication_compilation();
        let root = service.project_library.root().to_owned();
        let file = "notes/hello.md";
        let path = root.join(file);
        let original_time = path.metadata()?.modified()?;
        fs::write(&path, "# Hello\n\nReplaced.\n")?;
        fs::File::open(&path)?.set_modified(original_time)?;
        assert!(!service.library_changed_since_publication()?);
        assert!(service.refresh_after_sync(SyncUpdate::ReplacedFile(file.into()))?);
        assert!(Arc::ptr_eq(
            &before.relationship_graph,
            &service.compilation.relationship_graph
        ));
        assert!(
            service
                .compilation
                .note_resources
                .iter()
                .any(|note| note.content.content.contains("Replaced."))
        );
        assert!(!service.refresh_after_sync(SyncUpdate::Unchanged)?);
        fs::write(root.join("notes/added.md"), "# Added\n")?;
        fs::write(&path, "# Hello\n\nAnother edit.\n")?;
        service.refresh_after_sync(SyncUpdate::ReplacedFile(file.into()))?;
        assert_eq!(service.read_source("notes/added")?.markdown, "# Added\n");
        assert!(!service.library_changed_since_publication()?);
        Ok(())
    }

    #[test]
    fn refreshes_after_external_changes() {
        let (_root, mut service) = service_fixture();
        assert!(!service.refresh_if_changed().unwrap());
        fs::write(
            service.project_library.root().join("notes/hello.md"),
            "# Hello\n\nExternally changed.\n",
        )
        .unwrap();
        assert!(service.refresh_if_changed().unwrap());
        assert!(
            service
                .read_source("notes/hello")
                .unwrap()
                .markdown
                .contains("Externally changed")
        );
    }

    #[test]
    fn preserves_external_changes_that_arrive_just_before_a_save() {
        let (_root, mut service) = service_fixture();
        let original = service.read_source("notes/hello").unwrap();
        let dependent_path = service.project_library.root().join("tasks/dependent.md");
        let dependent = fs::read_to_string(&dependent_path).unwrap();
        fs::write(
            &dependent_path,
            dependent.replace("# Dependent", "# Externally changed task"),
        )
        .unwrap();

        service
            .save_source(SaveSourceInput {
                note_id: original.note_id,
                source_file: original.source_file,
                markdown: "# Hello\n\nSaved in Castle.\n".to_owned(),
                expected_revision: original.revision,
            })
            .unwrap();

        assert_eq!(
            service.compilation.knowledge_base.tasks[0].title,
            "Externally changed task"
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinks_when_importing_a_project() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("library");
        fs::create_dir_all(library.join("notes")).unwrap();
        let outside = root.path().join("private.md");
        fs::write(&outside, "Private\n").unwrap();
        symlink(&outside, library.join("notes/linked.md")).unwrap();
        let error = castle_project::Project::import(&library, &root.path().join("Library.castle"))
            .unwrap_err();
        assert!(format!("{error:#}").contains("Unsupported file type"));
    }

    fn relation_fixture(tasks: &[(&str, &str, &str)]) -> (tempfile::TempDir, CastleService) {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("library");
        fs::create_dir_all(library.join("tasks")).unwrap();
        for (slug, status, extra) in tasks {
            let title = slug[..1].to_uppercase() + &slug[1..];
            fs::write(
                library.join(format!("tasks/{slug}.md")),
                format!(
                    "---\ntype: task\nschema_version: 1\nid: task_{slug}\nstatus: {status}\n{extra}---\n\n# {title}\n\n- [ ] Small step\n"
                ),
            )
            .unwrap();
        }
        let project = root.path().join("Library.castle");
        castle_project::Project::import(&library, &project).unwrap();
        let service = CastleService::open(ServiceOptions {
            library_root: project,
            repository_root: root.path().to_owned(),
            daemon_cache: Some(root.path().join("cache")),
        })
        .unwrap();
        (root, service)
    }

    fn task(service: &CastleService, id: &str) -> Task {
        service.current_task(&format!("task_{id}")).unwrap()
    }

    fn relate(
        service: &mut CastleService,
        id: &str,
        relation: TaskRelationKind,
        target: &str,
        add: bool,
    ) -> Result<TaskMutationResult> {
        let target_task_id = format!("task_{target}");
        service.mutate_task(MutateTaskInput {
            task_id: format!("task_{id}"),
            command: if add {
                TaskCommand::AddRelation {
                    relation,
                    target_task_id,
                }
            } else {
                TaskCommand::RemoveRelation {
                    relation,
                    target_task_id,
                }
            },
        })
    }

    #[test]
    fn task_relations_are_read_from_one_side_and_derived_for_the_other() {
        let (_root, service) = relation_fixture(&[
            ("launch", "todo", ""),
            ("design", "todo", "parent: \"[[tasks/launch]]\"\n"),
            (
                "build",
                "todo",
                "parent: \"[[tasks/launch]]\"\nblocked_by: [\"[[tasks/design|Design]]\", \"[[tasks/missing]]\"]\nrelated: [\"[[tasks/launch]]\"]\n",
            ),
            (
                "ship",
                "todo",
                "blocked_by: [\"[[tasks/build]]\", \"[[tasks/ship]]\"]\n",
            ),
        ]);
        let launch = task(&service, "launch");
        assert_eq!(launch.child_task_ids, ["task_build", "task_design"]);
        assert_eq!(launch.related_task_ids, ["task_build"]);
        let build = task(&service, "build");
        assert_eq!(build.parent_task_id, "task_launch");
        assert_eq!(build.blocked_by_task_ids, ["task_design"]);
        assert_eq!(build.blocking_task_ids, ["task_ship"]);
        assert_eq!(
            build.subtasks.len(),
            1,
            "checklist items stay checklist items"
        );
        assert!(build.waiting);
        let ship = task(&service, "ship");
        assert_eq!(
            ship.blocked_by_task_ids,
            ["task_build"],
            "self references are dropped"
        );
        assert!(!task(&service, "design").waiting);
    }

    #[test]
    fn task_status_changes_preserve_the_schedule_and_require_done_to_unblock_work() {
        use castle_contracts::TaskStatus;

        let (_root, mut service) = relation_fixture(&[
            (
                "design",
                "done",
                "completed_at: \"2026-01-01\"\ndue_date: \"2026-01-01\"\nrecurrence: weekly\nreminder_minutes: 15\n",
            ),
            ("build", "todo", "blocked_by: [\"[[tasks/design]]\"]\n"),
        ]);
        assert!(!task(&service, "build").waiting);
        for (status, value) in [
            (TaskStatus::InReview, "in_review"),
            (TaskStatus::Failed, "failed"),
            (TaskStatus::Cancelled, "cancelled"),
        ] {
            let result = service
                .mutate_task(MutateTaskInput {
                    task_id: "task_design".into(),
                    command: TaskCommand::ChangeStatus { status },
                })
                .unwrap();
            let markdown = service
                .read_source(&result.source.note_id)
                .unwrap()
                .markdown;
            assert!(markdown.contains(&format!("status: {value}\n")));
            assert!(!markdown.contains("completed_at"));
            let saved = task(&service, "design");
            assert_eq!(saved.status, status);
            assert_eq!(saved.target_date, "2026-01-01");
            assert_eq!(saved.reminder_minutes, Some(15));
            assert!(task(&service, "build").waiting);
        }
    }

    #[test]
    fn a_task_is_not_waiting_once_its_blockers_are_done_or_it_is_done_itself() {
        let (_root, service) = relation_fixture(&[
            ("design", "done", ""),
            ("build", "todo", "blocked_by: [\"[[tasks/design]]\"]\n"),
            ("ship", "done", "blocked_by: [\"[[tasks/build]]\"]\n"),
        ]);
        assert!(!task(&service, "build").waiting);
        assert!(!task(&service, "ship").waiting);
    }

    #[test]
    fn a_parent_loop_written_by_hand_is_broken_instead_of_failing_the_library() {
        let (_root, service) = relation_fixture(&[
            ("alpha", "todo", "parent: \"[[tasks/beta]]\"\n"),
            ("beta", "todo", "parent: \"[[tasks/alpha]]\"\n"),
        ]);
        assert_eq!(task(&service, "alpha").parent_task_id, "");
        assert_eq!(task(&service, "beta").parent_task_id, "task_alpha");
        assert_eq!(task(&service, "alpha").child_task_ids, ["task_beta"]);
    }

    #[test]
    fn relation_commands_write_the_task_the_relation_describes() {
        let (_root, mut service) = relation_fixture(&[
            ("launch", "todo", ""),
            ("design", "todo", ""),
            ("build", "todo", ""),
        ]);
        let result = relate(
            &mut service,
            "design",
            TaskRelationKind::Blocking,
            "build",
            true,
        )
        .unwrap();
        assert_eq!(result.task.blocking_task_ids, ["task_build"]);
        assert_eq!(result.source.note_id, "task_build");
        let build = service.read_source("task_build").unwrap().markdown;
        assert!(
            build.contains("blocked_by: [\"[[tasks/design|Design]]\"]"),
            "{build}"
        );
        assert!(build.contains("- [ ] Small step"));
        assert!(
            !service
                .read_source("task_design")
                .unwrap()
                .markdown
                .contains("blocked_by")
        );
        assert!(task(&service, "build").waiting);

        relate(
            &mut service,
            "launch",
            TaskRelationKind::Child,
            "design",
            true,
        )
        .unwrap();
        relate(
            &mut service,
            "build",
            TaskRelationKind::Parent,
            "launch",
            true,
        )
        .unwrap();
        assert_eq!(
            task(&service, "launch").child_task_ids,
            ["task_build", "task_design"]
        );
        assert!(
            service
                .read_source("task_design")
                .unwrap()
                .markdown
                .contains("parent: \"[[tasks/launch|Launch]]\"")
        );

        relate(
            &mut service,
            "build",
            TaskRelationKind::BlockedBy,
            "design",
            false,
        )
        .unwrap();
        assert!(
            !service
                .read_source("task_build")
                .unwrap()
                .markdown
                .contains("blocked_by")
        );
        assert!(!task(&service, "build").waiting);
        relate(
            &mut service,
            "launch",
            TaskRelationKind::Child,
            "build",
            false,
        )
        .unwrap();
        assert_eq!(task(&service, "launch").child_task_ids, ["task_design"]);
    }

    #[test]
    fn relation_commands_reject_loops_and_self_relations() {
        let (_root, mut service) = relation_fixture(&[
            ("launch", "todo", ""),
            ("design", "todo", "parent: \"[[tasks/launch]]\"\n"),
            ("build", "todo", "blocked_by: [\"[[tasks/design]]\"]\n"),
            ("ship", "todo", "blocked_by: [\"[[tasks/build]]\"]\n"),
        ]);
        for (id, relation, target) in [
            ("launch", TaskRelationKind::Parent, "design"),
            ("design", TaskRelationKind::Child, "launch"),
            ("design", TaskRelationKind::BlockedBy, "ship"),
            ("ship", TaskRelationKind::Blocking, "design"),
            ("ship", TaskRelationKind::Related, "ship"),
        ] {
            assert!(
                relate(&mut service, id, relation, target, true).is_err(),
                "{id} {relation:?} {target}"
            );
        }
        assert!(
            !service
                .read_source("task_launch")
                .unwrap()
                .markdown
                .contains("parent")
        );
    }

    #[test]
    fn related_tasks_are_symmetric_and_removing_clears_both_sides() {
        let (_root, mut service) = relation_fixture(&[
            ("design", "todo", "related: [\"[[tasks/build]]\"]\n"),
            (
                "build",
                "todo",
                "related: [\"[[tasks/design]]\", \"[[notes/elsewhere]]\"]\n",
            ),
        ]);
        assert_eq!(task(&service, "build").related_task_ids, ["task_design"]);
        relate(
            &mut service,
            "build",
            TaskRelationKind::Related,
            "design",
            false,
        )
        .unwrap();
        assert!(task(&service, "design").related_task_ids.is_empty());
        assert!(
            !service
                .read_source("task_design")
                .unwrap()
                .markdown
                .contains("related")
        );
        let build = service.read_source("task_build").unwrap().markdown;
        assert!(
            build.contains("related: [\"[[notes/elsewhere]]\"]"),
            "unresolved entries are kept: {build}"
        );
    }

    #[test]
    fn deleting_a_blocker_keeps_the_library_valid_and_restoring_brings_the_relation_back() {
        let (_root, mut service) = relation_fixture(&[
            ("design", "todo", ""),
            ("build", "todo", "blocked_by: [\"[[tasks/design]]\"]\n"),
        ]);
        let deleted = service
            .delete_task(DeleteTaskInput {
                task_id: "task_design".into(),
            })
            .unwrap();
        let build = task(&service, "build");
        assert!(build.blocked_by_task_ids.is_empty());
        assert!(!build.waiting);
        assert!(
            service
                .compilation
                .diagnostics
                .record_warnings
                .iter()
                .any(|warning| warning.contains("blocked_by names missing task \"tasks/design\""))
        );
        service
            .restore_task(RestoreTaskInput {
                task_id: "task_design".into(),
                note_id: deleted.source.note_id,
                source_file: deleted.source.source_file,
                trash_id: deleted.source.trash_id,
            })
            .unwrap();
        assert_eq!(task(&service, "build").blocked_by_task_ids, ["task_design"]);
        assert!(task(&service, "build").waiting);
    }
}
