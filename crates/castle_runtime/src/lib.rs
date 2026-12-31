pub mod ai;
pub mod coding;
mod library_registry;
mod playlist_state;
mod relationship_views;
mod search;
mod task_order;
mod view_preferences;

pub use castle_project::media_mime;

use std::{
    collections::HashMap,
    ops::Deref,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread,
    time::Instant,
};

use anyhow::{Context, Result, anyhow};
use castle_contracts::CreateFolderResult;
pub use castle_contracts::{
    CatalogNote, CreateSourceInput, CreateTaskInput, DeleteFolderInput, DeleteFolderResult,
    DeleteSourceInput, DeleteSourceResult, DeleteTaskInput, DeleteTaskResult, KnowledgeBase,
    LibraryFolder, MoveSourceInput, MoveSourceResult, MutateTaskInput, RestoreSourceInput,
    RestoreTaskInput, SaveSourceInput, SaveSourceResult, SectionSummary, SourceDocument, Task,
    TaskCommand, TaskFields, TaskMutationResult, TaskPerson, TaskRecurrence, TaskRelationKind,
    TaskStatus, TaskSubtask,
};
pub use castle_contracts::{
    PersonFields, PersonMutationResult, PersonRelation, PersonStatus, UpdatePersonInput,
};
use castle_core::{CastleCompilation, CastleService, ServiceOptions};
use serde::Deserialize;

pub use castle_contracts::{
    CalendarEvent, CalendarEventColor, CalendarEventKind, CalendarEventPerson,
    CalendarEventRecurrence,
};
pub use castle_core::{
    ATOM, Alignment, Atom, Block, BlockId, BlockKind, Container, Content, EditorState, Mark,
    MarkKind, Marker, NoteDocument, Position, ResolvedNoteLink, Selection, SourceConflict, Table,
    TableRow, Text, TitleSource, Unit,
};
pub use castle_core::{
    BacklinkGroup, BacklinkOccurrence, Heading, NO_EXCERPT, NoteContent, TrashItem, github_slug,
    parse_markdown_ast, source_revision,
};
pub use castle_core::{
    CalendarEventEdit, CalendarEventFields, CastleCreation, CastleCreationResult,
};
pub use castle_core::{
    CanvasDocument, CanvasEdge, CanvasElement, CanvasMediaKind, CanvasNode, CanvasNodeKind,
    JsonCanvas, ManagedCanvas, canvas_address, canvas_title_file_name, resolve_canvas_media,
};
use castle_core::{CanvasLibrary, SheetLibrary};
pub use castle_core::{DrawingChange, DrawingFile, DrawingPage};
pub use castle_core::{
    MAX_PREVIEW_COLUMNS, MAX_PREVIEW_ROWS, ManagedSheet, SheetCellKind, SpreadsheetDocument,
    SpreadsheetWorkbook, spreadsheet_column_label,
};
pub use castle_core::{NoteForm, Property, PropertyValue};
pub use castle_core::{
    folder_label, is_custom_collection, is_library_section, locale_compare, normalize_search_text,
    read_person_fields,
};
pub use castle_index::{MAXIMUM_SEARCH_RESULTS, SearchRequest, SearchResponse, SearchScope};
pub use library_registry::{LibraryRegistry, RecentLibrary};
pub use playlist_state::{PlaylistFolderState, PlaylistProgress, PlaylistState, PlaylistStore};
pub use relationship_views::{
    RelationshipEdge, RelationshipEdgeKind, RelationshipNode, RelationshipNodeKind,
    RelationshipView, RelationshipViews,
};
pub use task_order::{TaskDropEdge, TaskMoveTarget, compare_task_order};
pub use view_preferences::{
    DrawingEdge, DrawingStyle, LibraryViewMode, SIDEBAR_APPS, SidebarNoteView, TaskViewMode,
    UpdateViewPreference, ViewPreferences,
};

const COMMAND_CAPACITY: usize = 64;
const EVENT_CAPACITY: usize = 64;
static NEXT_SESSION_EPOCH: AtomicU64 = AtomicU64::new(1);
static NEXT_SNAPSHOT_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionEpoch(u64);

impl SessionEpoch {
    pub fn next() -> Self {
        Self(NEXT_SESSION_EPOCH.fetch_add(1, Ordering::Relaxed))
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone)]
pub struct LibrarySessionOptions {
    pub library_root: PathBuf,
    pub repository_root: PathBuf,
    pub cache_root: PathBuf,
}

impl LibrarySessionOptions {
    pub fn new(
        library_root: impl Into<PathBuf>,
        repository_root: impl Into<PathBuf>,
        cache_root: impl Into<PathBuf>,
    ) -> Self {
        Self {
            library_root: library_root.into(),
            repository_root: repository_root.into(),
            cache_root: cache_root.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct DirectoryKey {
    section: String,
    directory: Vec<String>,
}

#[derive(Debug)]
pub struct AppSnapshot {
    pub project_path: PathBuf,
    pub media_base: Option<String>,
    pub images: castle_project::ImageResolver,
    epoch: SessionEpoch,
    sequence: u64,
    compilation: Arc<CastleCompilation>,
    relationship_views: Arc<OnceLock<Option<RelationshipViews>>>,
    normalized_search_entries: OnceLock<Vec<String>>,
    recent_note_indexes: OnceLock<Vec<usize>>,
    task_indexes_by_id: OnceLock<HashMap<String, usize>>,
    indexes: Arc<SnapshotIndexes>,
}

#[derive(Debug, Default)]
struct DirectoryNotes {
    in_catalog_order: Vec<usize>,
    by_title: OnceLock<Vec<usize>>,
}

/// Positions into a compilation. Body edits usually leave every key and
/// position unchanged, even though note content and links must be refreshed.
#[derive(Debug)]
struct SnapshotIndexes {
    note_indexes_by_id: HashMap<String, usize>,
    note_indexes_by_route: HashMap<String, usize>,
    note_indexes_by_source: HashMap<String, usize>,
    note_resource_indexes_by_id: HashMap<String, usize>,
    note_indexes_by_directory: HashMap<DirectoryKey, DirectoryNotes>,
    folder_indexes_by_directory: HashMap<DirectoryKey, Vec<usize>>,
}

impl SnapshotIndexes {
    fn same_positions(before: &CastleCompilation, after: &CastleCompilation) -> bool {
        let old = &before.knowledge_base;
        let new = &after.knowledge_base;
        old.folders == new.folders
            && old.notes.len() == new.notes.len()
            && old.notes.iter().zip(&new.notes).all(|(a, b)| {
                a.id == b.id
                    && a.title == b.title
                    && a.route == b.route
                    && a.source_file == b.source_file
                    && a.section == b.section
                    && a.relative_path == b.relative_path
            })
            && before
                .note_resources
                .iter()
                .map(|r| &r.content.id)
                .eq(after.note_resources.iter().map(|r| &r.content.id))
    }

    fn new(compilation: &CastleCompilation) -> Self {
        let note_indexes_by_id = compilation
            .knowledge_base
            .notes
            .iter()
            .enumerate()
            .map(|(index, note)| (note.id.clone(), index))
            .collect();
        let note_indexes_by_route = compilation
            .knowledge_base
            .notes
            .iter()
            .enumerate()
            .map(|(index, note)| (note.route.clone(), index))
            .collect();
        let note_indexes_by_source = compilation
            .knowledge_base
            .notes
            .iter()
            .enumerate()
            .map(|(index, note)| (note.source_file.clone(), index))
            .collect();
        let note_resource_indexes_by_id = compilation
            .note_resources
            .iter()
            .enumerate()
            .map(|(index, resource)| (resource.content.id.clone(), index))
            .collect();

        let mut note_indexes_by_directory = HashMap::<DirectoryKey, DirectoryNotes>::new();
        for (index, note) in compilation.knowledge_base.notes.iter().enumerate() {
            if !is_library_section(&note.section) {
                continue;
            }
            note_indexes_by_directory
                .entry(DirectoryKey {
                    section: note.section.clone(),
                    directory: note_directory(note),
                })
                .or_default()
                .in_catalog_order
                .push(index);
        }

        let mut folder_indexes_by_directory = HashMap::<DirectoryKey, Vec<usize>>::new();
        for (index, folder) in compilation.knowledge_base.folders.iter().enumerate() {
            let parent = folder
                .directory
                .get(..folder.directory.len().saturating_sub(1))
                .unwrap_or_default()
                .to_vec();
            folder_indexes_by_directory
                .entry(DirectoryKey {
                    section: folder.section_id.clone(),
                    directory: parent,
                })
                .or_default()
                .push(index);
        }

        Self {
            note_indexes_by_id,
            note_indexes_by_route,
            note_indexes_by_source,
            note_resource_indexes_by_id,
            note_indexes_by_directory,
            folder_indexes_by_directory,
        }
    }
}

impl AppSnapshot {
    fn from_service(epoch: SessionEpoch, service: &CastleService, previous: Option<&Self>) -> Self {
        let mut snapshot = Self::new(
            epoch,
            service.publication_compilation(),
            service.project_library.identity().to_owned(),
            service.project_library.media_base().map(str::to_owned),
            previous,
        );
        snapshot.images = service.project_library.image_resolver();
        snapshot
    }

    fn new(
        epoch: SessionEpoch,
        compilation: Arc<CastleCompilation>,
        project_path: PathBuf,
        media_base: Option<String>,
        previous: Option<&Self>,
    ) -> Self {
        let indexes = previous
            .filter(|old| {
                old.epoch == epoch
                    && SnapshotIndexes::same_positions(&old.compilation, &compilation)
            })
            .map(|old| Arc::clone(&old.indexes))
            .unwrap_or_else(|| Arc::new(SnapshotIndexes::new(&compilation)));
        let relationship_views = previous
            .filter(|old| {
                Arc::ptr_eq(
                    &old.compilation.relationship_graph,
                    &compilation.relationship_graph,
                )
            })
            .map(|old| Arc::clone(&old.relationship_views))
            .unwrap_or_default();
        Self {
            project_path,
            media_base,
            images: Default::default(),
            epoch,
            sequence: NEXT_SNAPSHOT_SEQUENCE.fetch_add(1, Ordering::Relaxed),
            compilation,
            relationship_views,
            normalized_search_entries: OnceLock::new(),
            recent_note_indexes: OnceLock::new(),
            task_indexes_by_id: OnceLock::new(),
            indexes,
        }
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn relationship_views(&self) -> Option<&RelationshipViews> {
        self.relationship_views
            .get_or_init(|| {
                RelationshipViews::deserialize(self.compilation.relationship_graph.as_ref()).ok()
            })
            .as_ref()
    }

    /// What a `[[link]]` in `source_file` leads to. `target` can end in a
    /// `#heading`.
    pub fn resolve_note_link(
        &self,
        target: &str,
        embed: bool,
        source_file: &str,
    ) -> Option<ResolvedNoteLink> {
        self.compilation
            .note_links()
            .resolve(target, embed, source_file)
    }

    pub fn is_linked_by_title(&self, note_id: &str) -> bool {
        // Avoid building the library-wide link index for an unreferenced note.
        if self
            .note_content(note_id)
            .is_none_or(|note| note.backlink_note_ids.is_empty())
        {
            return false;
        }
        self.compilation
            .note_links()
            .is_linked_by_title(&self.compilation, note_id)
    }

    pub fn library_root(&self) -> &Path {
        &self.compilation.library_root
    }

    pub fn repository_root(&self) -> &Path {
        &self.compilation.repository_root
    }

    pub fn note_by_id(&self, note_id: &str) -> Option<&CatalogNote> {
        self.indexes
            .note_indexes_by_id
            .get(note_id)
            .and_then(|index| self.notes.get(*index))
    }

    pub fn note_index_by_id(&self, note_id: &str) -> Option<usize> {
        self.indexes.note_indexes_by_id.get(note_id).copied()
    }

    pub fn note_by_route(&self, route: &str) -> Option<&CatalogNote> {
        self.indexes
            .note_indexes_by_route
            .get(route)
            .and_then(|index| self.notes.get(*index))
    }

    pub fn note_by_source(&self, source: &str) -> Option<&CatalogNote> {
        self.indexes
            .note_indexes_by_source
            .get(source)
            .and_then(|index| self.notes.get(*index))
    }

    /// Task order can change independently of the catalog, so this lookup
    /// belongs to the individual snapshot rather than the shared note indexes.
    pub fn task_index_by_id(&self, id: &str) -> Option<usize> {
        self.task_indexes_by_id
            .get_or_init(|| {
                self.tasks
                    .iter()
                    .enumerate()
                    .map(|(index, task)| (task.id.clone(), index))
                    .collect()
            })
            .get(id)
            .copied()
    }

    pub fn task_source_revision(&self, note_id: &str) -> Option<&str> {
        self.compilation.task_source_revision(note_id)
    }

    pub fn note_content(&self, note_id: &str) -> Option<&NoteContent> {
        let resource_index = self.indexes.note_resource_indexes_by_id.get(note_id)?;
        self.compilation
            .note_resources
            .get(*resource_index)
            .map(|resource| &resource.content)
    }

    pub fn asset_path(&self, source: &str) -> Option<PathBuf> {
        let relative = source
            .strip_prefix("/content-assets/")
            .or_else(|| source.strip_prefix('/'))?;
        let relative = decode_asset_path(relative)?;
        let root = self.library_root();
        let path = root.join(&relative);
        if self.compilation.asset_files.binary_search(&path).is_err() {
            return None;
        }
        let canonical = path.canonicalize().ok()?;
        let expected = root.canonicalize().ok()?.join(relative);
        if canonical != expected || !canonical.is_file() {
            return None;
        }
        self.images.resolve(canonical).ok()
    }

    pub fn notes_in_section(&self, section: Option<&str>) -> Vec<usize> {
        self.notes
            .iter()
            .enumerate()
            .filter(|(_, note)| section.is_none_or(|section| note.section == section))
            .map(|(index, _)| index)
            .collect()
    }

    pub fn notes_in_directory(&self, section: &str, directory: &[String]) -> Vec<usize> {
        self.indexes
            .note_indexes_by_directory
            .get(&DirectoryKey {
                section: section.to_owned(),
                directory: directory.to_vec(),
            })
            .map(|notes| notes.in_catalog_order.clone())
            .unwrap_or_default()
    }

    pub fn recent_notes(&self, limit: usize) -> Vec<&CatalogNote> {
        // Modification times can change even when two snapshots share directory indexes.
        let recent = self.recent_note_indexes.get_or_init(|| {
            let mut indices = self
                .notes
                .iter()
                .enumerate()
                .filter_map(|(i, note)| is_library_section(&note.section).then_some(i))
                .collect::<Vec<_>>();
            indices.sort_by(|&a, &b| self.notes[b].modified_at.cmp(&self.notes[a].modified_at));
            indices
        });
        recent.iter().take(limit).map(|&i| &self.notes[i]).collect()
    }

    pub fn adjacent_notes(&self, note_id: &str) -> (Option<&CatalogNote>, Option<&CatalogNote>) {
        let Some(current) = self.note_index_by_id(note_id) else {
            return (None, None);
        };
        let note = &self.notes[current];
        let Some(directory) = self.indexes.note_indexes_by_directory.get(&DirectoryKey {
            section: note.section.clone(),
            directory: note_directory(note),
        }) else {
            return (None, None);
        };
        // Preserve catalog order for equal titles, including equivalent Unicode spellings.
        let compare = |&a: &usize, &b: &usize| {
            locale_compare(&self.notes[a].title, &self.notes[b].title).then(a.cmp(&b))
        };
        let folder_notes = directory.by_title.get_or_init(|| {
            let mut sorted = directory.in_catalog_order.clone();
            sorted.sort_unstable_by(compare);
            sorted
        });
        let Ok(index) = folder_notes.binary_search_by(|i| compare(i, &current)) else {
            return (None, None);
        };
        let previous = index
            .checked_sub(1)
            .map(|previous| &self.notes[folder_notes[previous]]);
        let next = folder_notes.get(index + 1).map(|&next| &self.notes[next]);
        (previous, next)
    }

    pub fn folders_in_directory(&self, section: &str, directory: &[String]) -> Vec<usize> {
        self.indexes
            .folder_indexes_by_directory
            .get(&DirectoryKey {
                section: section.to_owned(),
                directory: directory.to_vec(),
            })
            .cloned()
            .unwrap_or_default()
    }

    pub fn section(&self, id: &str) -> Option<&SectionSummary> {
        self.sections.iter().find(|section| section.id == id)
    }
}

impl Deref for AppSnapshot {
    type Target = KnowledgeBase;

    fn deref(&self) -> &Self::Target {
        &self.compilation.knowledge_base
    }
}

fn note_directory(note: &CatalogNote) -> Vec<String> {
    let mut parts = note
        .relative_path
        .split('/')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    parts.pop();
    parts
}

fn decode_asset_path(value: &str) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for component in value.split('/') {
        if component.is_empty() || matches!(component, "." | "..") {
            return None;
        }
        let bytes = component.as_bytes();
        let mut decoded = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%' {
                let high = *bytes.get(index + 1)?;
                let low = *bytes.get(index + 2)?;
                decoded.push(hex_value(high)? * 16 + hex_value(low)?);
                index += 3;
            } else {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
        let decoded = String::from_utf8(decoded).ok()?;
        if decoded.is_empty()
            || matches!(decoded.as_str(), "." | "..")
            || decoded.contains(['/', '\\', ':', '\0'])
        {
            return None;
        }
        path.push(decoded);
    }
    Some(path)
}

fn hex_value(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceStatusKind {
    Opening,
    Ready,
    Unavailable,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeServiceStatus {
    pub kind: ServiceStatusKind,
    pub message: String,
}

impl RuntimeServiceStatus {
    fn opening() -> Self {
        Self {
            kind: ServiceStatusKind::Opening,
            message: "Castle is opening the library.".into(),
        }
    }

    fn ready() -> Self {
        Self {
            kind: ServiceStatusKind::Ready,
            message: "Castle's native library session is ready.".into(),
        }
    }

    fn unavailable(reason: &anyhow::Error) -> Self {
        Self {
            kind: ServiceStatusKind::Unavailable,
            message: format!("{reason:#}"),
        }
    }
}

#[derive(Debug, Clone)]
pub enum RuntimeEvent {
    CloudStatusChanged {
        epoch: SessionEpoch,
        status: serde_json::Value,
    },
    CheckpointChanged {
        epoch: SessionEpoch,
        pending: bool,
    },
    ServiceStatus {
        epoch: SessionEpoch,
        status: RuntimeServiceStatus,
    },
    LibraryReady {
        epoch: SessionEpoch,
        snapshot: Arc<AppSnapshot>,
        preferences: RuntimeResult<ViewPreferences>,
    },
    ViewPreferencesChanged {
        epoch: SessionEpoch,
        preferences: RuntimeResult<ViewPreferences>,
    },
    ContentChanged {
        epoch: SessionEpoch,
        snapshot: Arc<AppSnapshot>,
    },
    /// Project files edited outside the Markdown catalog. A tree swap can
    /// affect several files, including new, removed and renamed boards.
    FilesSynced {
        epoch: SessionEpoch,
        path: Option<String>,
    },
}

impl RuntimeEvent {
    pub fn epoch(&self) -> SessionEpoch {
        match self {
            Self::CheckpointChanged { epoch, .. }
            | Self::CloudStatusChanged { epoch, .. }
            | Self::ServiceStatus { epoch, .. }
            | Self::LibraryReady { epoch, .. }
            | Self::ViewPreferencesChanged { epoch, .. }
            | Self::FilesSynced { epoch, .. }
            | Self::ContentChanged { epoch, .. } => *epoch,
        }
    }
}

type RuntimeResult<T> = std::result::Result<T, String>;
// Request replies stay in-process. Preserve the error type and its context
// so clients can distinguish a stale revision from a failed write.
type Reply<T> = mpsc::Sender<Result<T>>;

enum LibraryCommand {
    RecoverCloud {
        destination: PathBuf,
        reply: Reply<usize>,
    },
    CloudAttachments {
        reply: Reply<Vec<String>>,
    },
    PinCloud {
        path: String,
        reply: Reply<()>,
    },
    CloudStatus {
        reply: Reply<serde_json::Value>,
    },
    EnableCloud {
        endpoint: String,
        reply: Reply<()>,
    },
    AddMedia {
        source: PathBuf,
        reply: Reply<String>,
    },
    SaveProjectCopy {
        destination: PathBuf,
        reply: Reply<()>,
    },
    SaveSheet {
        path: String,
        revision: String,
        workbook: SpreadsheetWorkbook,
        reply: Reply<SpreadsheetDocument>,
    },
    ListSheets {
        reply: Reply<Vec<ManagedSheet>>,
    },
    OpenSheet {
        path: String,
        reply: Reply<SpreadsheetDocument>,
    },
    ImportCanvasMedia {
        path: PathBuf,
        reply: Reply<String>,
    },
    ListCanvases {
        reply: Reply<Vec<ManagedCanvas>>,
    },
    OpenCanvas {
        path: String,
        reply: Reply<CanvasDocument>,
    },
    CreateCanvas {
        name: String,
        reply: Reply<CanvasDocument>,
    },
    SaveCanvas {
        path: String,
        revision: String,
        data: JsonCanvas,
        reply: Reply<CanvasDocument>,
    },
    RenameCanvas {
        path: String,
        title: String,
        reply: Reply<CanvasDocument>,
    },
    ReadDrawings {
        page: DrawingPage,
        reply: Reply<DrawingFile>,
    },
    EditDrawings {
        page: DrawingPage,
        change: DrawingChange,
        reply: Reply<DrawingFile>,
    },
    SaveNote {
        input: SaveSourceInput,
        change: DrawingChange,
        reply: Reply<SaveSourceResult>,
    },

    RunCreationAction {
        action: CastleCreation,
        reply: Reply<CastleCreationResult>,
    },
    UpdateViewPreference(UpdateViewPreference),
    CreateTitledNote {
        directory: String,
        title: String,
        reply: Reply<SaveSourceResult>,
    },
    CreateNamedFolder {
        directory: String,
        name: String,
        reply: Reply<CreateFolderResult>,
    },
    ReadSource {
        note_id: String,
        reply: Reply<SourceDocument>,
    },
    ReadCalendarEvent {
        note_id: String,
        reply: Reply<(CalendarEvent, SourceDocument)>,
    },
    SaveCalendarEvent {
        fields: CalendarEventFields,
        edit: Option<CalendarEventEdit>,
        reply: Reply<SaveSourceResult>,
    },
    SaveSource {
        input: SaveSourceInput,
        reply: Reply<SaveSourceResult>,
    },
    CreateSource {
        input: CreateSourceInput,
        reply: Reply<SaveSourceResult>,
    },
    SaveCopy {
        source_file: String,
        markdown: String,
        reply: Reply<SaveSourceResult>,
    },
    MoveSource {
        input: MoveSourceInput,
        reply: Reply<MoveSourceResult>,
    },
    DeleteSource {
        input: DeleteSourceInput,
        reply: Reply<DeleteSourceResult>,
    },
    DeleteFolder {
        input: DeleteFolderInput,
        reply: Reply<DeleteFolderResult>,
    },
    ListTrash {
        reply: Reply<Vec<TrashItem>>,
    },
    RestoreTrash {
        id: String,
        reply: Reply<()>,
    },
    RestoreSource {
        input: RestoreSourceInput,
        reply: Reply<SaveSourceResult>,
    },
    MutateTask {
        input: MutateTaskInput,
        expected_revision: Option<String>,
        reply: Reply<TaskMutationResult>,
    },
    ChangeTaskRelation {
        task_id: String,
        target_task_id: String,
        from: TaskRelationKind,
        to: TaskRelationKind,
        reply: Reply<TaskMutationResult>,
    },
    MoveTask {
        task_id: String,
        target: TaskMoveTarget,
        expected_revision: String,
        reply: Reply<Option<TaskMutationResult>>,
    },
    CreateTask {
        input: CreateTaskInput,
        reply: Reply<TaskMutationResult>,
    },
    DeleteTask {
        input: DeleteTaskInput,
        reply: Reply<DeleteTaskResult>,
    },
    RestoreTask {
        input: RestoreTaskInput,
        reply: Reply<TaskMutationResult>,
    },
    UpdatePerson {
        input: UpdatePersonInput,
        expected_revision: String,
        reply: Reply<PersonMutationResult>,
    },
    CloudWake,
    CloudReconnect,
    Shutdown,
}

pub struct LibrarySession {
    epoch: SessionEpoch,
    cloud_paused: Arc<AtomicBool>,
    search: Arc<search::LibrarySearch>,
    commands: Arc<SyncSender<LibraryCommand>>,
    worker: Option<thread::JoinHandle<()>>,
}

#[derive(Clone)]
pub struct LibraryClient {
    epoch: SessionEpoch,
    search: Arc<search::LibrarySearch>,
    commands: SyncSender<LibraryCommand>,
}

pub use castle_core::import_project;
pub use castle_project::{
    CloudClient, CloudConflict, CloudContent, CloudDevice, CloudEntry, CloudHistory, CloudMember,
    CloudProjectInfo, CloudRequest, InkKind, LivePeer, LiveStroke, LiveView, NoteCaret,
    PAIRING_SECONDS, PairingDevice, PairingLink, PairingStatus, PresencePage, agents,
    cloud_response_status, merge_canvas, merge_markdown,
};
pub use castle_project::{RecoverySummary, import_recovery, is_project};
pub fn install_sample_project(source: &Path, destination: &Path) -> Result<()> {
    open_project_on_thread(|| castle_project::Project::install_sample(source, destination))
}
pub fn open_cloud_replica(endpoint: &str, id: &str) -> Result<PathBuf> {
    open_project_on_thread(|| {
        let client = CloudClient::saved(endpoint)?;
        castle_project::Project::prepare_replica(&client, id, &client.replica_path(id)?)
    })
}

fn open_project_on_thread<T: Send>(open: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    // Apple's dispatch workers have a smaller stack than a Rust thread. Initial
    // Turso schema compilation needs additional stack space in debug builds.
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("castle-project-open".into())
            .stack_size(8 * 1024 * 1024)
            .spawn_scoped(scope, open)?
            .join()
            .map_err(|_| anyhow!("Project opener stopped"))?
    })
}

impl LibraryClient {
    pub fn export_pending(&self, destination: PathBuf) -> Result<usize> {
        self.request(|reply| LibraryCommand::RecoverCloud { destination, reply })
    }
    pub fn cloud_attachments(&self) -> Result<Vec<String>> {
        self.request(|reply| LibraryCommand::CloudAttachments { reply })
    }
    pub fn pin_attachment(&self, path: String) -> Result<()> {
        self.request(|reply| LibraryCommand::PinCloud { path, reply })
    }

    pub fn reconnect_cloud(&self) -> Result<()> {
        self.commands
            .try_send(LibraryCommand::CloudReconnect)
            .map_err(|error| anyhow!("Could not queue sync: {error}"))
    }

    pub fn cloud_status(&self) -> Result<serde_json::Value> {
        self.request(|reply| LibraryCommand::CloudStatus { reply })
    }
    pub fn enable_cloud(&self, endpoint: String) -> Result<()> {
        self.request(|reply| LibraryCommand::EnableCloud { endpoint, reply })
    }

    pub fn save_sheet(
        &self,
        path: String,
        revision: String,
        workbook: SpreadsheetWorkbook,
    ) -> Result<SpreadsheetDocument> {
        self.request(|reply| LibraryCommand::SaveSheet {
            path,
            revision,
            workbook,
            reply,
        })
    }

    pub fn list_sheets(&self) -> Result<Vec<ManagedSheet>> {
        self.request(|reply| LibraryCommand::ListSheets { reply })
    }

    pub fn open_sheet(&self, path: String) -> Result<SpreadsheetDocument> {
        self.request(|reply| LibraryCommand::OpenSheet { path, reply })
    }

    pub fn import_canvas_media(&self, path: PathBuf) -> Result<String> {
        self.request(|reply| LibraryCommand::ImportCanvasMedia { path, reply })
    }

    pub fn list_canvases(&self) -> Result<Vec<ManagedCanvas>> {
        self.request(|reply| LibraryCommand::ListCanvases { reply })
    }

    pub fn open_canvas(&self, path: String) -> Result<CanvasDocument> {
        self.request(|reply| LibraryCommand::OpenCanvas { path, reply })
    }

    pub fn create_canvas(&self, name: String) -> Result<CanvasDocument> {
        self.request(|reply| LibraryCommand::CreateCanvas { name, reply })
    }

    pub fn save_canvas(
        &self,
        path: String,
        revision: String,
        data: JsonCanvas,
    ) -> Result<CanvasDocument> {
        self.request(|reply| LibraryCommand::SaveCanvas {
            path,
            revision,
            data,
            reply,
        })
    }

    /// Renames a canvas within its folder and updates the links to it.
    pub fn rename_canvas(&self, path: String, title: String) -> Result<CanvasDocument> {
        self.request(|reply| LibraryCommand::RenameCanvas { path, title, reply })
    }

    pub fn drawings(&self, page: DrawingPage) -> Result<DrawingFile> {
        self.request(|reply| LibraryCommand::ReadDrawings { page, reply })
    }

    /// Adds, replaces and removes strokes. What else is on the page stays.
    pub fn edit_drawings(&self, page: DrawingPage, change: DrawingChange) -> Result<DrawingFile> {
        self.request(|reply| LibraryCommand::EditDrawings {
            page,
            change,
            reply,
        })
    }

    /// Saves a note together with the ink that its edits have moved.
    pub fn save_note(
        &self,
        input: SaveSourceInput,
        change: DrawingChange,
    ) -> Result<SaveSourceResult> {
        self.request(|reply| LibraryCommand::SaveNote {
            input,
            change,
            reply,
        })
    }

    pub fn add_media(&self, source: PathBuf) -> Result<String> {
        self.request(|reply| LibraryCommand::AddMedia { source, reply })
    }
    pub fn save_project_copy(&self, destination: PathBuf) -> Result<()> {
        self.request(|reply| LibraryCommand::SaveProjectCopy { destination, reply })
    }

    pub fn run_creation_action(&self, action: CastleCreation) -> Result<CastleCreationResult> {
        self.request(|reply| LibraryCommand::RunCreationAction { action, reply })
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    pub fn search(&self, snapshot: &AppSnapshot, request: SearchRequest) -> Result<SearchResponse> {
        self.search.with_index(snapshot, |index| {
            index.search_in(request, SearchScope::AllNotes)
        })
    }

    pub fn search_library_notes(
        &self,
        snapshot: &AppSnapshot,
        request: SearchRequest,
    ) -> Result<SearchResponse> {
        self.search.with_index(snapshot, |index| {
            index.search_in(request, SearchScope::LibraryNotes)
        })
    }

    /// Returns None when the UI should search the snapshot directly while
    /// the background publisher catches up. Never builds an index on demand.
    pub fn search_if_ready(
        &self,
        snapshot: &AppSnapshot,
        request: SearchRequest,
        scope: SearchScope,
    ) -> Result<Option<SearchResponse>> {
        self.search
            .with_ready_index(snapshot, |index| index.search_in(request, scope))
    }

    pub fn prepare_search_index(&self, snapshot: &AppSnapshot) -> Result<()> {
        self.search.with_index(snapshot, |_| Ok(()))
    }

    pub fn update_view_preference(&self, update: UpdateViewPreference) -> Result<()> {
        self.commands
            .try_send(LibraryCommand::UpdateViewPreference(update))
            .map_err(|error| anyhow!("Could not queue Castle settings update: {error}"))
    }

    pub fn create_titled_note(&self, directory: String, title: String) -> Result<SaveSourceResult> {
        self.request(|reply| LibraryCommand::CreateTitledNote {
            directory,
            title,
            reply,
        })
    }

    pub fn create_source(&self, input: CreateSourceInput) -> Result<SaveSourceResult> {
        self.request(|reply| LibraryCommand::CreateSource { input, reply })
    }

    /// Saves another version of a note as a note of its own.
    pub fn save_copy(&self, source_file: String, markdown: String) -> Result<SaveSourceResult> {
        self.request(|reply| LibraryCommand::SaveCopy {
            source_file,
            markdown,
            reply,
        })
    }

    pub fn create_named_folder(
        &self,
        directory: String,
        name: String,
    ) -> Result<CreateFolderResult> {
        self.request(|reply| LibraryCommand::CreateNamedFolder {
            directory,
            name,
            reply,
        })
    }

    pub fn delete_folder(&self, input: DeleteFolderInput) -> Result<DeleteFolderResult> {
        self.request(|reply| LibraryCommand::DeleteFolder { input, reply })
    }

    pub fn move_source(&self, input: MoveSourceInput) -> Result<MoveSourceResult> {
        self.request(|reply| LibraryCommand::MoveSource { input, reply })
    }

    pub fn delete_source(&self, input: DeleteSourceInput) -> Result<DeleteSourceResult> {
        self.request(|reply| LibraryCommand::DeleteSource { input, reply })
    }

    pub fn trash_items(&self) -> Result<Vec<TrashItem>> {
        self.request(|reply| LibraryCommand::ListTrash { reply })
    }

    pub fn restore_trash_item(&self, id: String) -> Result<()> {
        self.request(|reply| LibraryCommand::RestoreTrash { id, reply })
    }

    pub fn restore_source(&self, input: RestoreSourceInput) -> Result<SaveSourceResult> {
        self.request(|reply| LibraryCommand::RestoreSource { input, reply })
    }

    pub fn update_person_at_revision(
        &self,
        input: UpdatePersonInput,
        revision: String,
    ) -> Result<PersonMutationResult> {
        self.request(|reply| LibraryCommand::UpdatePerson {
            input,
            expected_revision: revision,
            reply,
        })
    }

    pub fn read_source(&self, note_id: impl Into<String>) -> Result<SourceDocument> {
        self.request(|reply| LibraryCommand::ReadSource {
            note_id: note_id.into(),
            reply,
        })
    }

    pub fn read_calendar_event(&self, note_id: String) -> Result<(CalendarEvent, SourceDocument)> {
        self.request(|reply| LibraryCommand::ReadCalendarEvent { note_id, reply })
    }

    pub fn save_calendar_event(
        &self,
        fields: CalendarEventFields,
        edit: Option<CalendarEventEdit>,
    ) -> Result<SaveSourceResult> {
        self.request(|reply| LibraryCommand::SaveCalendarEvent {
            fields,
            edit,
            reply,
        })
    }

    pub fn save_source(&self, input: SaveSourceInput) -> Result<SaveSourceResult> {
        self.request(|reply| LibraryCommand::SaveSource { input, reply })
    }

    pub fn mutate_task(&self, input: MutateTaskInput) -> Result<TaskMutationResult> {
        self.mutate_task_at_revision(input, None)
    }

    pub fn mutate_task_at_revision(
        &self,
        input: MutateTaskInput,
        expected_revision: Option<String>,
    ) -> Result<TaskMutationResult> {
        self.request(|reply| LibraryCommand::MutateTask {
            input,
            expected_revision,
            reply,
        })
    }

    /// Replaces how `target_task_id` relates to `task_id` in one write. If the
    /// library refuses the new relation, the old one stays.
    pub fn change_task_relation(
        &self,
        task_id: String,
        target_task_id: String,
        from: TaskRelationKind,
        to: TaskRelationKind,
    ) -> Result<TaskMutationResult> {
        self.request(|reply| LibraryCommand::ChangeTaskRelation {
            task_id,
            target_task_id,
            from,
            to,
            reply,
        })
    }

    pub fn create_task(&self, input: CreateTaskInput) -> Result<TaskMutationResult> {
        self.request(|reply| LibraryCommand::CreateTask { input, reply })
    }

    pub fn move_task(
        &self,
        task_id: String,
        target: TaskMoveTarget,
        expected_revision: String,
    ) -> Result<Option<TaskMutationResult>> {
        self.request(|reply| LibraryCommand::MoveTask {
            task_id,
            target,
            expected_revision,
            reply,
        })
    }

    pub fn delete_task(&self, input: DeleteTaskInput) -> Result<DeleteTaskResult> {
        self.request(|reply| LibraryCommand::DeleteTask { input, reply })
    }

    pub fn restore_task(&self, input: RestoreTaskInput) -> Result<TaskMutationResult> {
        self.request(|reply| LibraryCommand::RestoreTask { input, reply })
    }

    fn request<T>(&self, command: impl FnOnce(Reply<T>) -> LibraryCommand) -> Result<T> {
        let (reply_sender, reply_receiver) = mpsc::channel();
        self.commands
            .send(command(reply_sender))
            .map_err(|_| anyhow!("Castle's library session is not running."))?;
        reply_receiver
            .recv()
            .map_err(|_| anyhow!("Castle's library session stopped before replying."))?
    }
}

impl LibrarySession {
    pub fn spawn(options: LibrarySessionOptions) -> (Self, Receiver<RuntimeEvent>) {
        let epoch = SessionEpoch::next();
        let search = Arc::new(search::LibrarySearch::new(
            epoch,
            options.cache_root.clone(),
        ));
        let (command_sender, command_receiver) = mpsc::sync_channel(COMMAND_CAPACITY);
        let (event_sender, event_receiver) = mpsc::sync_channel(EVENT_CAPACITY);
        let command_sender = Arc::new(command_sender);
        let cloud_paused = Arc::new(AtomicBool::new(false));
        let paused = cloud_paused.clone();
        let wake = Arc::downgrade(&command_sender);
        let cloud = castle_project::CloudPoller::new(move || {
            if let Some(commands) = wake.upgrade() {
                let _ = commands.try_send(LibraryCommand::CloudWake);
            }
        });
        let worker = thread::Builder::new()
            .name(format!("castle-library-{}", epoch.get()))
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                run_library_session(
                    epoch,
                    options,
                    command_receiver,
                    event_sender,
                    cloud,
                    paused,
                )
            })
            .expect("Castle could not start its library worker thread");
        (
            Self {
                epoch,
                search,
                commands: command_sender,
                cloud_paused,
                worker: Some(worker),
            },
            event_receiver,
        )
    }

    pub fn epoch(&self) -> SessionEpoch {
        self.epoch
    }

    pub fn client(&self) -> LibraryClient {
        LibraryClient {
            epoch: self.epoch,
            search: Arc::clone(&self.search),
            commands: self.commands.as_ref().clone(),
        }
    }

    /// Keep processing local edits and checkpoints when a mobile scene is
    /// hidden. Never block its main thread on a full command queue.
    pub fn set_cloud_paused(&self, paused: bool) {
        if self.cloud_paused.swap(paused, Ordering::Release) != paused {
            // If full, the owner will read the flag after the next command.
            let _ = self.commands.try_send(LibraryCommand::CloudWake);
        }
    }

    pub fn shutdown(mut self) {
        self.search.retire();
        let _ = self.commands.send(LibraryCommand::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        self.search.finish_pending();
    }
}

impl Drop for LibrarySession {
    fn drop(&mut self) {
        self.search.retire();
        if self.worker.is_some() {
            let _ = self.commands.try_send(LibraryCommand::Shutdown);
        }
    }
}

fn run_library_session(
    epoch: SessionEpoch,
    options: LibrarySessionOptions,
    commands: Receiver<LibraryCommand>,
    events: SyncSender<RuntimeEvent>,
    mut cloud: castle_project::CloudPoller,
    cloud_paused: Arc<AtomicBool>,
) {
    if send_status(&events, epoch, RuntimeServiceStatus::opening()).is_err() {
        return;
    }
    let cache = search::derived_path(&options.cache_root, &options.library_root);
    let mut service = match CastleService::open_app(
        ServiceOptions {
            library_root: options.library_root,
            repository_root: options.repository_root,
            daemon_cache: None,
        },
        &cache,
    ) {
        Ok(service) => service,
        Err(reason) => {
            let _ = send_status(&events, epoch, RuntimeServiceStatus::unavailable(&reason));
            return;
        }
    };
    let snapshot = Arc::new(AppSnapshot::from_service(epoch, &service, None));
    let previous = Arc::downgrade(&snapshot);
    let library_root = snapshot.library_root().to_owned();
    let preferences = view_preferences::read(&library_root).map_err(|error| format!("{error:#}"));
    if events
        .send(RuntimeEvent::LibraryReady {
            epoch,
            snapshot,
            preferences,
        })
        .is_err()
    {
        return;
    }
    if send_status(&events, epoch, RuntimeServiceStatus::ready()).is_err() {
        return;
    }

    let mut updates = SessionUpdates {
        epoch,
        events: &events,
        previous,
        checkpoint_pending: false,
    };
    let mut previous_status = None;
    let mut was_paused = false;
    loop {
        service.project_library.retry_checkpoint();
        let paused = cloud_paused.load(Ordering::Acquire);
        let linked = service.project_library.sync_revision().is_some();
        if was_paused && !paused && linked {
            cloud.reconnect();
        }
        was_paused = paused;
        if !paused
            && linked
            && let Err(error) = cloud
                .tick_update(&mut service.project_library)
                .and_then(|update| {
                    use castle_project::SyncUpdate;
                    let notify_files = |path| {
                        events
                            .send(RuntimeEvent::FilesSynced { epoch, path })
                            .map_err(|_| anyhow!("Castle's runtime event receiver was closed."))
                    };
                    match &update {
                        SyncUpdate::ReplacedFile(path)
                            if path.starts_with("canvas/") || path.starts_with("sheets/") =>
                        {
                            // Drawing a stroke does not change the Markdown catalog.
                            return notify_files(Some(path.clone()));
                        }
                        SyncUpdate::Rebuilt => notify_files(None)?,
                        _ => {}
                    }
                    if service.refresh_after_sync(update)? {
                        updates.publish_current(&service)?;
                    }
                    Ok(())
                })
        {
            cloud.failed(&error, Instant::now());
        }
        let library = &service.project_library;
        updates.checkpoint_changed(library.checkpoint_warning().is_some());
        let mut deadline = library.checkpoint_deadline();
        if !paused && let Some(revision) = library.sync_revision() {
            deadline = deadline.into_iter().chain(cloud.deadline(library)).min();
            let key = (revision, cloud.error.clone(), cloud.sign_in_required);
            if previous_status.as_ref() != Some(&key)
                && let Ok(status) = cloud.status(library)
            {
                if events
                    .send(RuntimeEvent::CloudStatusChanged { epoch, status })
                    .is_err()
                {
                    break;
                }
                previous_status = Some(key);
            }
        }
        let command = if let Some(deadline) = deadline {
            match commands.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(command) => command,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            let Ok(command) = commands.recv() else { break };
            command
        };
        match command {
            LibraryCommand::RecoverCloud { destination, reply } => {
                send_reply(reply, service.project_library.export_pending(&destination))
            }
            LibraryCommand::CloudAttachments { reply } => {
                send_reply(reply, service.project_library.attachment_paths())
            }
            LibraryCommand::PinCloud { path, reply } => send_reply(
                reply,
                service.project_library.keep_attachment_offline(&path),
            ),
            LibraryCommand::CloudStatus { reply } => {
                send_reply(reply, cloud.status(&service.project_library));
            }
            LibraryCommand::EnableCloud { endpoint, reply } => {
                send_reply(reply, service.project_library.enable_cloud(&endpoint))
            }
            LibraryCommand::AddMedia { source, reply } => {
                let result = service.project_library.add_media(&source).inspect(|_| {
                    if let Err(error) = service
                        .refresh()
                        .and_then(|()| updates.publish_current(&service))
                    {
                        let _ =
                            send_status(&events, epoch, RuntimeServiceStatus::unavailable(&error));
                    }
                });
                send_reply(reply, result);
            }
            LibraryCommand::SaveProjectCopy { destination, reply } => {
                send_reply(reply, service.save_project_copy(&destination))
            }
            LibraryCommand::UpdateViewPreference(update) => {
                let preferences = service
                    .project_library
                    .commit_replacement(".castle/settings.toml", || {
                        view_preferences::update(&library_root, update)
                    })
                    .map_err(|error| format!("{error:#}"));
                if events
                    .send(RuntimeEvent::ViewPreferencesChanged { epoch, preferences })
                    .is_err()
                {
                    break;
                }
            }
            LibraryCommand::ReadSource { note_id, reply } => {
                send_reply(
                    reply,
                    service
                        .prepare_editor(&note_id)
                        .and_then(|()| service.read_source(&note_id)),
                );
            }
            LibraryCommand::RunCreationAction { action, reply } => {
                let result = service.commit_write(|service| service.run_creation_action(action));
                if result.as_ref().is_ok_and(|result| result.created) {
                    updates.finish_mutation(&service, reply, result);
                } else {
                    send_reply(reply, result);
                }
            }
            LibraryCommand::CreateTitledNote {
                directory,
                title,
                reply,
            } => {
                let result =
                    service.commit_write(|service| service.create_titled_note(&directory, &title));
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::CreateNamedFolder {
                directory,
                name,
                reply,
            } => {
                let result =
                    service.commit_write(|service| service.create_named_folder(&directory, &name));
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::SaveSheet {
                path,
                revision,
                workbook,
                reply,
            } => {
                let result = service
                    .project_library
                    .commit_replacement(&format!("sheets/{path}"), || {
                        SheetLibrary::new(&library_root).save(&path, &revision, &workbook)
                    });
                send_reply(reply, result);
            }
            LibraryCommand::ListSheets { reply } => {
                let root = &service.publication_compilation().library_root;
                send_reply(reply, SheetLibrary::new(root).list());
            }
            LibraryCommand::OpenSheet { path, reply } => {
                let root = &service.publication_compilation().library_root;
                send_reply(reply, SheetLibrary::new(root).read(&path));
            }
            LibraryCommand::ImportCanvasMedia { path, reply } => {
                let result =
                    castle_core::import_canvas_media(&library_root, &path).and_then(|relative| {
                        service.project_library.commit_created_file(&relative)?;
                        Ok(relative)
                    });
                send_reply(reply, result);
            }
            LibraryCommand::ListCanvases { reply } => {
                send_reply(
                    reply,
                    CanvasLibrary::new(&service.publication_compilation().library_root).list(),
                );
            }
            LibraryCommand::OpenCanvas { path, reply } => {
                send_reply(
                    reply,
                    CanvasLibrary::new(&service.publication_compilation().library_root).read(&path),
                );
            }
            LibraryCommand::CreateCanvas { name, reply } => {
                let result = CanvasLibrary::new(&library_root)
                    .create(&name)
                    .and_then(|value| {
                        service
                            .project_library
                            .commit_created_file(&format!("canvas/{}", value.file.relative_path))?;
                        Ok(value)
                    });
                send_reply(reply, result);
            }
            LibraryCommand::SaveCanvas {
                path,
                revision,
                data,
                reply,
            } => {
                let result = service
                    .project_library
                    .commit_replacement(&format!("canvas/{path}"), || {
                        CanvasLibrary::new(&library_root).save(&path, &revision, data)
                    });
                send_reply(reply, result);
            }
            LibraryCommand::RenameCanvas { path, title, reply } => {
                let result = service.commit_write(|service| service.rename_canvas(&path, &title));
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::ReadDrawings { page, reply } => {
                send_reply(reply, service.drawings(&page));
            }
            LibraryCommand::EditDrawings {
                page,
                change,
                reply,
            } => {
                let result = service.commit_drawings(&page, change);
                send_reply(reply, result);
            }
            LibraryCommand::SaveNote {
                input,
                change,
                reply,
            } => {
                let result = service.commit_note_write(&input.note_id.clone(), |service| {
                    service.save_note(input, change)
                });
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::ReadCalendarEvent { note_id, reply } => {
                send_reply(reply, service.read_calendar_event(&note_id));
            }
            LibraryCommand::SaveCalendarEvent {
                fields,
                edit,
                reply,
            } => {
                let result =
                    service.commit_write(|service| service.save_calendar_event(fields, edit));
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::SaveSource { input, reply } => {
                let result = service.commit_note_write(&input.note_id.clone(), |service| {
                    service.save_source(input)
                });
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::CreateSource { input, reply } => {
                let result = service.commit_write(|service| service.create_source(input));
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::SaveCopy {
                source_file,
                markdown,
                reply,
            } => {
                let result =
                    service.commit_write(|service| service.save_copy(&source_file, &markdown));
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::MoveSource { input, reply } => {
                let result = service.commit_write(|service| service.move_source(input));
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::DeleteSource { input, reply } => {
                let result = service.commit_write(|service| service.delete_source(input));
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::DeleteFolder { input, reply } => {
                let result = service.commit_write(|service| service.delete_folder(input));
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::ListTrash { reply } => {
                send_reply(reply, service.trash_items());
            }
            LibraryCommand::RestoreTrash { id, reply } => {
                let result = service.commit_write(|service| service.restore_trash_item(&id));
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::RestoreSource { input, reply } => {
                let result = service.commit_write(|service| service.restore_source(input));
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::MutateTask {
                input,
                expected_revision,
                reply,
            } => {
                let result = service.commit_write(|service| {
                    service.mutate_task_at_revision(input, expected_revision.as_deref())
                });
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::ChangeTaskRelation {
                task_id,
                target_task_id,
                from,
                to,
                reply,
            } => {
                let result = service.commit_write(|service| {
                    service.mutate_task(MutateTaskInput {
                        task_id: task_id.clone(),
                        command: TaskCommand::RemoveRelation {
                            relation: from,
                            target_task_id: target_task_id.clone(),
                        },
                    })?;
                    service.mutate_task(MutateTaskInput {
                        task_id,
                        command: TaskCommand::AddRelation {
                            relation: to,
                            target_task_id,
                        },
                    })
                });
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::MoveTask {
                task_id,
                target,
                expected_revision,
                reply,
            } => {
                let result = (|| {
                    if service.refresh_if_changed()? {
                        updates.publish_current(&service)?;
                    }
                    let compilation = service.publication_compilation();
                    let Some((status, sort_order)) = task_order::resolve_move(
                        &compilation.knowledge_base.tasks,
                        &task_id,
                        &target,
                    )?
                    else {
                        return Ok(None);
                    };
                    service
                        .commit_write(|service| {
                            service.mutate_task_at_revision(
                                MutateTaskInput {
                                    task_id,
                                    command: TaskCommand::Move { status, sort_order },
                                },
                                Some(&expected_revision),
                            )
                        })
                        .map(Some)
                })();
                if matches!(result, Ok(None)) {
                    send_reply(reply, result);
                } else {
                    updates.finish_mutation(&service, reply, result);
                }
            }
            LibraryCommand::CreateTask { input, reply } => {
                let result = service.commit_write(|service| service.create_task(input));
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::DeleteTask { input, reply } => {
                let result = service.commit_write(|service| service.delete_task(input));
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::RestoreTask { input, reply } => {
                let result = service.commit_write(|service| service.restore_task(input));
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::UpdatePerson {
                input,
                expected_revision,
                reply,
            } => {
                let result = service.commit_write(|service| {
                    service.update_person_at_revision(input, Some(&expected_revision))
                });
                updates.finish_mutation(&service, reply, result);
            }
            LibraryCommand::CloudReconnect => cloud.reconnect(),
            LibraryCommand::CloudWake => {}
            LibraryCommand::Shutdown => break,
        }
    }
    let _ = send_status(
        &events,
        epoch,
        RuntimeServiceStatus {
            kind: ServiceStatusKind::Stopped,
            message: "Castle's native library session stopped.".into(),
        },
    );
}

struct SessionUpdates<'a> {
    epoch: SessionEpoch,
    events: &'a SyncSender<RuntimeEvent>,
    previous: Weak<AppSnapshot>,
    checkpoint_pending: bool,
}

impl SessionUpdates<'_> {
    fn finish_mutation<T>(&mut self, service: &CastleService, reply: Reply<T>, result: Result<T>) {
        if result.is_ok() {
            let _ = self.publish_current(service);
        }
        send_reply(reply, result);
    }

    fn checkpoint_changed(&mut self, pending: bool) {
        if self.checkpoint_pending != pending {
            self.checkpoint_pending = pending;
            let _ = self.events.send(RuntimeEvent::CheckpointChanged {
                epoch: self.epoch,
                pending,
            });
        }
    }

    fn publish_current(&mut self, service: &CastleService) -> Result<()> {
        let snapshot = Arc::new(AppSnapshot::from_service(
            self.epoch,
            service,
            self.previous.upgrade().as_deref(),
        ));
        self.previous = Arc::downgrade(&snapshot);
        self.events
            .send(RuntimeEvent::ContentChanged {
                epoch: self.epoch,
                snapshot,
            })
            .map_err(|_| anyhow!("Castle's runtime event receiver was closed."))
    }
}

fn send_status(
    events: &SyncSender<RuntimeEvent>,
    epoch: SessionEpoch,
    status: RuntimeServiceStatus,
) -> std::result::Result<(), ()> {
    events
        .send(RuntimeEvent::ServiceStatus { epoch, status })
        .map_err(|_| ())
}

fn send_reply<T>(reply: Reply<T>, result: Result<T>) {
    let _ = reply.send(result);
}

pub fn create_project_file(path: &Path) -> Result<()> {
    castle_project::Project::create(path)
}

pub fn configured_session_options(
    application_repository_root: &Path,
    library_override: Option<&Path>,
    cache_root: impl Into<PathBuf>,
) -> Result<LibrarySessionOptions> {
    let configuration = castle_core::load_castle_configuration(application_repository_root)
        .context("Castle could not load its application configuration")?;
    Ok(LibrarySessionOptions::new(
        library_override
            .map(Path::to_path_buf)
            .unwrap_or(configuration.library_path),
        configuration.repository_path,
        cache_root,
    ))
}

#[cfg(test)]
mod tests {
    use std::{fs, time::Duration};

    use castle_core::{CompileOptions, compile_library};

    use super::*;

    fn repository_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap()
    }

    fn copy_tree(source: &Path, destination: &Path) {
        fs::create_dir_all(destination).unwrap();
        for entry in fs::read_dir(source).unwrap() {
            let entry = entry.unwrap();
            let target = destination.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_tree(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    fn import_fixture(folder: &Path) -> PathBuf {
        let project = folder.with_extension("castle");
        castle_project::Project::import(folder, &project).unwrap();
        project
    }

    fn receive_ready(events: &Receiver<RuntimeEvent>) -> Arc<AppSnapshot> {
        loop {
            match events.recv_timeout(Duration::from_secs(30)).unwrap() {
                RuntimeEvent::LibraryReady { snapshot, .. } => return snapshot,
                RuntimeEvent::ServiceStatus { .. }
                | RuntimeEvent::FilesSynced { .. }
                | RuntimeEvent::CloudStatusChanged { .. }
                | RuntimeEvent::CheckpointChanged { .. }
                | RuntimeEvent::ViewPreferencesChanged { .. } => {}
                RuntimeEvent::ContentChanged { .. } => {
                    panic!("content changed before the library became ready")
                }
            }
        }
    }

    fn receive_change(
        session: &LibrarySession,
        events: &Receiver<RuntimeEvent>,
    ) -> Arc<AppSnapshot> {
        loop {
            match events.recv_timeout(Duration::from_secs(30)).unwrap() {
                RuntimeEvent::ContentChanged { epoch, snapshot } => {
                    assert_eq!(epoch, session.epoch());
                    assert_eq!(snapshot.epoch(), epoch);
                    return snapshot;
                }
                RuntimeEvent::ServiceStatus { .. }
                | RuntimeEvent::FilesSynced { .. }
                | RuntimeEvent::CloudStatusChanged { .. }
                | RuntimeEvent::CheckpointChanged { .. }
                | RuntimeEvent::ViewPreferencesChanged { .. } => {}
                RuntimeEvent::LibraryReady { .. } => panic!("received two ready snapshots"),
            }
        }
    }

    #[test]
    fn project_session_saves_markdown_and_streams_added_media_in_a_portable_copy() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("input");
        fs::create_dir_all(source.join("notes"))?;
        fs::write(
            source.join("notes/hello.md"),
            "---\nid: hello\ntitle: Hello\n---\nBefore\n",
        )?;
        let file = temp.path().join("example.castle");
        castle_project::Project::import(&source, &file)?;
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            &file,
            repository_root(),
            temp.path().join("cache"),
        ));
        let snapshot = receive_ready(&events);
        assert_eq!(snapshot.project_path, file.canonicalize()?);
        // A scene going into the background must still accept its final edits.
        session.set_cloud_paused(true);
        let client = session.client();
        let read = client.read_source("hello")?;
        client.save_source(SaveSourceInput {
            note_id: read.note_id,
            source_file: read.source_file,
            expected_revision: read.revision,
            markdown: read.markdown.replace("Before", "After"),
        })?;
        let saved = receive_change(&session, &events);
        session.set_cloud_paused(false);
        assert!(Arc::ptr_eq(&snapshot.indexes, &saved.indexes));
        assert!(
            snapshot
                .note_content("hello")
                .unwrap()
                .content
                .contains("Before")
        );
        assert!(
            saved
                .note_content("hello")
                .unwrap()
                .content
                .contains("After")
        );
        let movie = temp.path().join("clip.mp4");
        fs::write(&movie, vec![42; 1_050_000])?;
        assert_eq!(client.add_media(movie)?, "assets/clip.mp4");
        assert!(fs::metadata(snapshot.library_root().join("assets/clip.mp4"))?.len() < 256);
        let copy = temp.path().join("copy.castle");
        client.save_project_copy(copy.clone())?;
        session.shutdown();
        let exported = temp.path().join("restored");
        castle_project::Project::open(&copy)?.export(&exported)?;
        assert!(fs::read_to_string(exported.join("notes/hello.md"))?.ends_with("After\n"));
        assert_eq!(
            fs::read(exported.join("assets/clip.mp4"))?,
            vec![42; 1_050_000]
        );
        Ok(())
    }

    #[test]
    fn asset_paths_reject_encoded_traversal() {
        assert_eq!(
            decode_asset_path("notes/My%20Image.png"),
            Some(PathBuf::from("notes/My Image.png"))
        );
        assert!(decode_asset_path("%2E%2E/secret.png").is_none());
        assert!(decode_asset_path("notes%2F..%2Fsecret.png").is_none());
        assert!(decode_asset_path("notes/%ZZ.png").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn asset_open_rechecks_paths_after_the_library_snapshot_was_created() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().join("library");
        let assets = root.join("assets");
        fs::create_dir_all(&assets).unwrap();
        let media = assets.join("Interview clip.mp4");
        fs::write(&media, b"example video").unwrap();
        let external = temporary.path().join("outside.mp4");
        fs::write(&external, b"outside").unwrap();
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            import_fixture(&root),
            repository_root(),
            temporary.path().join("cache"),
        ));
        let snapshot = receive_ready(&events);
        let root = snapshot.library_root();
        let media = root.join("assets/Interview clip.mp4");
        assert!(
            snapshot
                .asset_path("/assets/Interview%20clip.mp4")
                .is_some()
        );
        assert!(snapshot.asset_path("/assets/Missing.mp4").is_none());
        fs::remove_file(&media).unwrap();
        std::os::unix::fs::symlink(&external, &media).unwrap();
        assert!(
            snapshot
                .asset_path("/assets/Interview%20clip.mp4")
                .is_none()
        );
        drop(session);
    }

    #[test]
    fn imports_media_into_a_managed_canvas_and_reopens_the_reference() {
        let temporary = tempfile::tempdir().unwrap();
        let repository = repository_root();
        let library = temporary.path().join("library");
        fs::create_dir(&library).unwrap();
        let selected = temporary.path().join("Design brief.pdf");
        fs::write(&selected, b"%PDF-1.7").unwrap();
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            import_fixture(&library),
            repository,
            temporary.path().join("cache"),
        ));
        let snapshot = receive_ready(&events);
        let client = session.client();

        let file = client.import_canvas_media(selected.clone()).unwrap();
        assert!(file.starts_with("assets/canvas/"));
        fs::remove_file(selected).unwrap();
        let mut canvas = client.create_canvas("Design review".into()).unwrap();
        let mut node = CanvasNode {
            id: "document".into(),
            kind: CanvasNodeKind::File,
            x: 10,
            y: 20,
            width: 360,
            height: 260,
            properties: Default::default(),
        };
        node.set_text("file", file.clone());
        canvas.data.nodes.push(node);
        let path = canvas.file.relative_path;
        client
            .save_canvas(path.clone(), canvas.revision, canvas.data)
            .unwrap();

        let reopened = client.open_canvas(path).unwrap();
        assert_eq!(reopened.data.nodes[0].text("file"), Some(file.as_str()));
        let resolved = resolve_canvas_media(snapshot.library_root(), &file).unwrap();
        assert_eq!(fs::read(resolved).unwrap(), b"%PDF-1.7");
    }

    #[test]
    fn empty_collections_survive_reopening_and_support_folder_and_note_edits() -> Result<()> {
        let temporary = tempfile::tempdir()?;
        let project = temporary.path().join("Library.castle");
        create_project_file(&project)?;
        let open = || {
            LibrarySession::spawn(LibrarySessionOptions::new(
                &project,
                repository_root(),
                temporary.path().join("cache"),
            ))
        };
        let (session, events) = open();
        receive_ready(&events);
        let folder = session
            .client()
            .create_named_folder(String::new(), "field_work".into())?;
        assert_eq!(folder.source_directory, "field_work");
        let snapshot = receive_change(&session, &events);
        let section = snapshot.section("field_work").unwrap();
        assert_eq!(section.label, "Field work");
        assert_eq!(section.count, 0);
        session.shutdown();

        let (session, events) = open();
        assert_eq!(
            receive_ready(&events).section("field_work").unwrap().count,
            0
        );
        let client = session.client();
        let folder = client.create_named_folder("field_work".into(), "summer".into())?;
        let snapshot = receive_change(&session, &events);
        assert_eq!(snapshot.folders_in_directory("field_work", &[]).len(), 1);
        assert!(snapshot.section("summer").is_none());
        let note = client.create_titled_note(folder.source_directory, "Trip".into())?;
        let snapshot = receive_change(&session, &events);
        assert_eq!(snapshot.section("field_work").unwrap().count, 1);
        assert_eq!(
            snapshot
                .notes_in_directory("field_work", &["summer".into()])
                .len(),
            1
        );
        client.save_source(SaveSourceInput {
            note_id: note.note_id.clone(),
            source_file: note.source_file,
            expected_revision: note.revision,
            markdown: "# Trip\n\nUpdated.\n".into(),
        })?;
        let snapshot = receive_change(&session, &events);
        assert_eq!(
            snapshot.note_content(&note.note_id).unwrap().content,
            "Updated."
        );
        let removed = client.delete_folder(DeleteFolderInput {
            source_directory: "field_work".into(),
            recursive: true,
        })?;
        assert!(
            receive_change(&session, &events)
                .section("field_work")
                .is_none()
        );
        client.restore_trash_item(removed.trash_id.unwrap())?;
        let snapshot = receive_change(&session, &events);
        assert_eq!(
            snapshot.note_content(&note.note_id).unwrap().content,
            "Updated."
        );
        session.shutdown();
        Ok(())
    }

    #[test]
    fn creates_library_entries_and_moves_a_confirmed_folder_to_trash() {
        let temporary = tempfile::tempdir().unwrap();
        let repository = repository_root();
        let library = temporary.path().join("library");
        copy_tree(&repository.join("examples/library"), &library);
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            import_fixture(&library),
            repository,
            temporary.path().join("cache"),
        ));
        let snapshot = receive_ready(&events);
        let library = snapshot.library_root().to_owned();
        let client = session.client();
        assert!(
            client
                .create_named_folder("notes".into(), "Wrong Name".into())
                .is_err()
        );
        let folder = client
            .create_named_folder("notes".into(), "meeting_notes".into())
            .unwrap();
        assert_eq!(folder.source_directory, "notes/meeting_notes");
        assert!(library.join(&folder.source_directory).is_dir());
        let first = client
            .create_titled_note(folder.source_directory.clone(), "Zażółć   gęślą".into())
            .unwrap();
        let second = client
            .create_titled_note(folder.source_directory.clone(), "Zażółć gęślą".into())
            .unwrap();
        assert_eq!(first.source_file, "notes/meeting_notes/zażółć_gęślą.md");
        assert_eq!(second.source_file, "notes/meeting_notes/zażółć_gęślą_2.md");
        assert_eq!(
            fs::read_to_string(library.join(&first.source_file)).unwrap(),
            "# Zażółć gęślą\n"
        );
        loop {
            if let RuntimeEvent::ContentChanged { snapshot, .. } =
                events.recv_timeout(Duration::from_secs(30)).unwrap()
                && snapshot.note_by_id(&second.note_id).is_some()
            {
                let notes = snapshot.notes_in_directory("notes", &["meeting_notes".into()]);
                assert_eq!(notes.len(), 2);
                assert!(
                    snapshot
                        .folders_in_directory("notes", &[])
                        .iter()
                        .any(|&index| { snapshot.folders[index].directory == ["meeting_notes"] })
                );
                break;
            }
        }
        let removal = DeleteFolderInput {
            source_directory: folder.source_directory,
            recursive: false,
        };
        assert!(client.delete_folder(removal.clone()).is_err());
        assert!(library.join(&first.source_file).is_file());
        let removed = client
            .delete_folder(DeleteFolderInput {
                recursive: true,
                ..removal
            })
            .unwrap();
        assert_eq!(removed.entry_count, 2);
        assert!(!library.join(&removed.source_directory).exists());
        let trash = library
            .join(".castle/trash")
            .join(removed.trash_id.unwrap());
        assert_eq!(
            fs::read_to_string(trash.join("zażółć_gęślą.md")).unwrap(),
            "# Zażółć gęślą\n"
        );
        let snapshot = receive_change(&session, &events);
        assert!(snapshot.note_by_id(&first.note_id).is_none());
        assert!(snapshot.note_by_id(&second.note_id).is_none());
        let items = client.trash_items().unwrap();
        let item = items
            .iter()
            .find(|item| item.original_path == removed.source_directory)
            .unwrap();
        assert!(item.folder);
        client.restore_trash_item(item.id.clone()).unwrap();
        assert!(library.join(&first.source_file).is_file());
        assert!(library.join(&second.source_file).is_file());
        assert!(!trash.exists());
        session.shutdown();
    }

    #[test]
    fn publishes_note_moves_and_preserves_a_note_on_conflict_or_invalid_destination() {
        let temporary = tempfile::tempdir().unwrap();
        let repository = repository_root();
        let library = temporary.path().join("library");
        copy_tree(&repository.join("examples/library"), &library);
        fs::create_dir(library.join("unindexed")).unwrap();
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            import_fixture(&library),
            repository,
            temporary.path().join("cache"),
        ));
        let snapshot = receive_ready(&events);
        let library = snapshot.library_root().to_owned();
        let client = session.client();
        let created = client
            .create_titled_note("notes".into(), "Move me".into())
            .unwrap();
        let before_move = receive_change(&session, &events);
        assert_eq!(
            before_move
                .note_by_id(&created.note_id)
                .unwrap()
                .source_file,
            created.source_file
        );
        let original_file = library.join(&created.source_file);
        let original = fs::read_to_string(&original_file).unwrap();
        let mut input = MoveSourceInput {
            note_id: created.note_id,
            source_file: created.source_file,
            destination_source_file: "notes/welcome.md".into(),
            expected_revision: created.revision,
        };
        assert!(client.move_source(input.clone()).is_err());
        assert_eq!(fs::read_to_string(&original_file).unwrap(), original);

        let updated = format!("{original}\nExternal edit.\n");
        fs::write(&original_file, &updated).unwrap();
        input.destination_source_file = "notes/research/renamed.md".into();
        assert!(client.move_source(input.clone()).is_err());
        assert_eq!(fs::read_to_string(&original_file).unwrap(), updated);
        assert!(!library.join(&input.destination_source_file).exists());

        input.expected_revision = client.read_source(input.note_id.clone()).unwrap().revision;
        input.destination_source_file = "unindexed/renamed.md".into();
        assert!(client.move_source(input.clone()).is_err());
        assert_eq!(fs::read_to_string(&original_file).unwrap(), updated);
        assert!(!library.join(&input.destination_source_file).exists());

        input.destination_source_file = "notes/research/renamed.md".into();
        let moved = client.move_source(input.clone()).unwrap();
        assert_eq!(moved.note_id, input.note_id);
        assert!(!original_file.exists());
        assert!(
            fs::read_to_string(library.join(&moved.source_file))
                .unwrap()
                .ends_with(&updated)
        );
        let snapshot = receive_change(&session, &events);
        let note = snapshot.note_by_id(&moved.note_id).unwrap();
        assert_eq!(note.source_file, "notes/research/renamed.md");
        assert_eq!(note.route, moved.route);
        session.shutdown();
    }

    #[test]
    fn runs_creation_actions_through_the_library_client_and_reuses_todays_journal() {
        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        let repository = repository_root();
        copy_tree(&repository.join("examples/library"), &library);
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            import_fixture(&library),
            repository,
            temporary.path().join("cache"),
        ));
        let initial = receive_ready(&events);
        let client = session.client();
        let task = client
            .run_creation_action(CastleCreation::CreateTask("Palette task".into()))
            .unwrap();
        let event = client
            .run_creation_action(CastleCreation::CreateEvent("Palette event".into()))
            .unwrap();
        let person = client
            .run_creation_action(CastleCreation::CreatePerson("Łucja Palette".into()))
            .unwrap();
        let journal = client
            .run_creation_action(CastleCreation::OpenTodayJournal)
            .unwrap();
        let second = client
            .run_creation_action(CastleCreation::OpenTodayJournal)
            .unwrap();
        assert_eq!(
            journal.created,
            initial.note_by_id(&journal.note_id).is_none()
        );
        assert!(!second.created);
        assert_eq!(second.note_id, journal.note_id);
        loop {
            if let RuntimeEvent::ContentChanged { snapshot, .. } =
                events.recv_timeout(Duration::from_secs(30)).unwrap()
                && snapshot.note_by_id(&journal.note_id).is_some()
            {
                assert!(
                    snapshot
                        .tasks
                        .iter()
                        .any(|entry| entry.note_id == task.note_id
                            && entry.status == TaskStatus::Todo)
                );
                assert!(
                    snapshot
                        .calendar_events
                        .iter()
                        .any(|entry| entry.note_id == event.note_id
                            && entry.title == "Palette event")
                );
                assert_eq!(
                    snapshot.note_by_id(&person.note_id).unwrap().section,
                    "people"
                );
                break;
            }
        }
        session.shutdown();
    }

    #[test]
    fn searches_the_current_library_generation_and_reuses_it_until_contents_change() {
        let temporary = tempfile::tempdir().unwrap();
        let repository = repository_root();
        let library = temporary.path().join("library");
        copy_tree(&repository.join("examples/library"), &library);
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            import_fixture(&library),
            repository,
            temporary.path().join("cache"),
        ));
        let initial = receive_ready(&events);
        let client = session.client();
        let request = SearchRequest {
            query: "cobalt chevron".into(),
            limit: Some(12),
            ..Default::default()
        };
        let ready =
            |snapshot| client.search_if_ready(snapshot, request.clone(), SearchScope::AllNotes);
        assert!(ready(&initial).unwrap().is_none());
        let first = client.search(&initial, request.clone()).unwrap();
        assert!(first.results.is_empty());
        assert_eq!(
            client.search(&initial, request.clone()).unwrap().generation,
            first.generation
        );

        let created = client
            .create_titled_note("notes".into(), "Cobalt chevron".into())
            .unwrap();
        let updated = receive_change(&session, &events);
        assert_eq!(updated.notes.len(), initial.notes.len() + 1);
        assert!(ready(&updated).unwrap().is_none());
        assert_eq!(
            ready(&initial).unwrap().unwrap().generation,
            first.generation
        );
        client.prepare_search_index(&updated).unwrap();
        let response = ready(&updated).unwrap().unwrap();
        assert!(ready(&initial).is_err());
        assert_ne!(response.generation, first.generation);
        assert_eq!(response.results[0].note_id, created.note_id);
        assert_eq!(response.results[0].route, "/note/notes/cobalt_chevron");
        assert_eq!(
            updated.fallback_search("cobalt chevron", 1)[0].id,
            created.note_id
        );
        assert!(client.search(&initial, request.clone()).is_err());
        let from_another_session = AppSnapshot::new(
            SessionEpoch::next(),
            Arc::clone(&updated.compilation),
            updated.project_path.clone(),
            updated.media_base.clone(),
            None,
        );
        assert!(
            client
                .search(&from_another_session, request.clone())
                .is_err()
        );
        session.shutdown();
        assert!(client.search(&updated, request).is_err());
    }

    #[test]
    fn resolves_links_like_the_reader() {
        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        fs::create_dir_all(library.join("notes/plans")).unwrap();
        fs::write(
            library.join("notes/plans/garden.md"),
            "# Garden Plan\n\n## First Steps\n\nDig.\n",
        )
        .unwrap();
        fs::write(
            library.join("notes/today.md"),
            "# Today\n\nWater [[Garden Plan]].\n",
        )
        .unwrap();
        let options = CompileOptions::new(&library, temporary.path());
        let snapshot = AppSnapshot::new(
            SessionEpoch::next(),
            Arc::new(compile_library(&options).unwrap()),
            library.clone(),
            None,
            None,
        );
        let route = &snapshot.note_by_id("notes/plans/garden").unwrap().route;
        assert!(snapshot.is_linked_by_title("notes/plans/garden"));
        assert!(!snapshot.is_linked_by_title("notes/today"));
        assert!(!snapshot.is_linked_by_title("notes/missing"));
        let resolve = |target| snapshot.resolve_note_link(target, false, "notes/today.md");
        let garden = |heading: Option<&str>| {
            Some(ResolvedNoteLink::Note {
                route: route.clone(),
                title: "Garden Plan".into(),
                heading: heading.map(Into::into),
            })
        };
        assert_eq!(resolve("Garden Plan"), garden(None));
        assert_eq!(resolve("garden"), garden(None));
        assert_eq!(
            resolve("notes/plans/garden#First Steps"),
            garden(Some("first-steps"))
        );
        assert_eq!(resolve("missing"), None);
    }

    #[test]
    fn opens_a_library_off_thread_and_indexes_its_snapshot() {
        let cache = tempfile::tempdir().unwrap();
        let repository = repository_root();
        let project = cache.path().join("runtime-fixture.castle");
        // The example project can be open in a running editor. Build an isolated
        // project from the same fixtures without claiming its writer lock.
        castle_project::Project::import(&repository.join("examples/library"), &project).unwrap();
        let options =
            configured_session_options(&repository, Some(&project), cache.path()).unwrap();
        let (session, events) = LibrarySession::spawn(options);

        let opening = events.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(opening.epoch(), session.epoch());
        assert!(matches!(
            opening,
            RuntimeEvent::ServiceStatus {
                status: RuntimeServiceStatus {
                    kind: ServiceStatusKind::Opening,
                    ..
                },
                ..
            }
        ));

        let ready = events.recv_timeout(Duration::from_secs(30)).unwrap();
        let RuntimeEvent::LibraryReady {
            epoch, snapshot, ..
        } = ready
        else {
            panic!("expected a ready snapshot, got {ready:?}");
        };
        assert_eq!(epoch, session.epoch());
        let relationship_views = &snapshot
            .relationship_views()
            .expect("compiled People views")
            .views;
        for grouping in ["known_from", "relation"] {
            let view = &relationship_views[grouping];
            assert!(
                view.nodes
                    .iter()
                    .any(|node| node.kind == RelationshipNodeKind::Root)
            );
            assert!(view.nodes.iter().any(|node| {
                node.kind == RelationshipNodeKind::Person
                    && snapshot.note_by_id(&node.note_id).is_some()
                    && !node.category_ids.is_empty()
            }));
            assert!(
                view.edges
                    .iter()
                    .any(|edge| edge.kind == RelationshipEdgeKind::Person)
            );
        }
        let people = &relationship_views["known_from"].nodes;
        let jamie = people
            .iter()
            .find(|node| node.note_id == "person_jamie_chen")
            .unwrap();
        assert!(
            jamie
                .locations
                .iter()
                .any(|location| location.latitude.is_some() && location.longitude.is_some())
        );
        let welcome = snapshot
            .notes
            .iter()
            .find(|note| note.source_file == "notes/welcome.md")
            .unwrap();
        assert_eq!(snapshot.note_by_id(&welcome.id), Some(welcome));
        assert_eq!(snapshot.note_by_route(&welcome.route), Some(welcome));
        assert_eq!(snapshot.note_by_source(&welcome.source_file), Some(welcome));
        assert!(
            snapshot
                .note_content(&welcome.id)
                .unwrap()
                .content
                .contains("fictional group building a living guide")
        );
        assert!(!snapshot.sections.is_empty());

        let client = session.client();
        assert_eq!(client.epoch(), session.epoch());
        let source = client.read_source(welcome.id.clone()).unwrap();
        assert!(
            source
                .markdown
                .contains("Welcome to the Neighborhood Atlas")
        );
        session.shutdown();
    }

    #[test]
    fn a_live_save_updates_recents_and_respects_explicit_dates() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let notes = root.join("source/notes");
        fs::create_dir_all(&notes)?;
        fs::write(notes.join("old.md"), "# Old\n\nOriginal.")?;
        fs::File::open(notes.join("old.md"))?
            .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(946_684_800))?;
        fs::write(
            notes.join("new.md"),
            "---\nupdated: '2001-01-01'\n---\n# New",
        )?;
        let project = import_fixture(&root.join("source"));
        let start = || {
            LibrarySession::spawn(LibrarySessionOptions::new(
                &project,
                root,
                root.join("cache"),
            ))
        };
        let (session, events) = start();
        let initial = receive_ready(&events);
        assert_eq!(initial.recent_notes(1)[0].id, "notes/new");
        let client = session.client();
        let edit = |id: &str| -> Result<_> {
            let note = client.read_source(id)?;
            client.save_source(SaveSourceInput {
                note_id: note.note_id,
                source_file: note.source_file,
                expected_revision: note.revision,
                markdown: format!("{}\n\nRevised.", note.markdown),
            })
        };
        edit("notes/old")?;
        let saved = receive_change(&session, &events);
        assert_eq!(saved.recent_notes(1)[0].id, "notes/old");
        edit("notes/new")?;
        let dated = receive_change(&session, &events);
        assert_eq!(dated.recent_notes(1)[0].id, "notes/old");
        assert_eq!(initial.recent_notes(1)[0].id, "notes/new");
        session.shutdown();
        let (reopened, events) = start();
        let fresh = receive_ready(&events);
        assert_eq!(dated.notes, fresh.notes);
        reopened.shutdown();
        Ok(())
    }

    #[test]
    fn title_order_tracks_renames_and_recents_track_edits_with_shared_indexes() -> Result<()> {
        let root = tempfile::tempdir()?;
        let notes = root.path().join("notes");
        fs::create_dir(&notes)?;
        for (file, title) in [("a", "Same"), ("b", "Same"), ("c", "Alpha")] {
            fs::write(
                notes.join(format!("{file}.md")),
                format!("---\nupdated: '2026-01-01'\n---\n# {title}"),
            )?;
        }
        let epoch = SessionEpoch::next();
        let snapshot = |old: Option<&AppSnapshot>| -> Result<AppSnapshot> {
            let compilation = compile_library(&CompileOptions::new(root.path(), root.path()))?;
            Ok(AppSnapshot::new(
                epoch,
                Arc::new(compilation),
                root.path().to_owned(),
                None,
                old,
            ))
        };
        let before = snapshot(None)?;
        let (left, right) = before.adjacent_notes("notes/a");
        assert_eq!(left.unwrap().id, "notes/c");
        assert_eq!(right.unwrap().id, "notes/b");
        assert_eq!(before.recent_notes(1)[0].id, "notes/a");
        fs::write(
            notes.join("b.md"),
            "---\nupdated: '2026-01-02'\n---\n# Same\n\nEdited.",
        )?;
        let edited = snapshot(Some(&before))?;
        assert!(Arc::ptr_eq(&before.indexes, &edited.indexes));
        assert_eq!(edited.recent_notes(1)[0].id, "notes/b");
        assert_eq!(before.recent_notes(1)[0].id, "notes/a");
        fs::write(notes.join("c.md"), "# Zulu")?;
        let renamed = snapshot(Some(&edited))?;
        let (left, right) = renamed.adjacent_notes("notes/a");
        assert!(left.is_none());
        assert_eq!(right.unwrap().id, "notes/b");
        assert_eq!(edited.adjacent_notes("notes/a").0.unwrap().id, "notes/c");
        Ok(())
    }

    #[test]
    fn directory_queries_return_only_direct_children() {
        let cache = tempfile::tempdir().unwrap();
        let repository = repository_root();
        let configuration = castle_core::load_castle_configuration(&repository).unwrap();
        let project_path = cache.path().join("directory-query.castle");
        fs::copy(&configuration.library_path, &project_path).unwrap();
        let service = CastleService::open(ServiceOptions {
            library_root: project_path,
            repository_root: configuration.repository_path,
            daemon_cache: None,
        })
        .unwrap();
        let snapshot = AppSnapshot::from_service(SessionEpoch::next(), &service, None);

        let direct_note_indexes = snapshot.notes_in_directory("notes", &[]);
        assert!(
            direct_note_indexes
                .iter()
                .all(|index| note_directory(&snapshot.notes[*index]).is_empty())
        );
        assert!(
            snapshot
                .folders_in_directory("notes", &[])
                .iter()
                .all(|index| snapshot.folders[*index].directory.len() == 1)
        );
        let welcome = snapshot.note_by_route("/note/notes/welcome").unwrap();
        let (previous, next) = snapshot.adjacent_notes(&welcome.id);
        assert_eq!(
            previous.map(|note| note.source_file.as_str()),
            Some("notes/wayfinding_reference.md")
        );
        assert!(next.is_none());
    }

    #[test]
    fn queues_preference_updates_in_order_and_reloads_the_library_settings() {
        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        fs::create_dir(&library).unwrap();
        let options = LibrarySessionOptions::new(
            import_fixture(&library),
            repository_root(),
            temporary.path().join("cache"),
        );
        let (session, events) = LibrarySession::spawn(options.clone());
        receive_ready(&events);
        let client = session.client();
        client
            .update_view_preference(UpdateViewPreference::ToggleAppSidebar("library".into()))
            .unwrap();
        client
            .update_view_preference(UpdateViewPreference::LibraryMode(LibraryViewMode::Grid))
            .unwrap();
        let mut updates = Vec::new();
        while updates.len() < 2 {
            if let RuntimeEvent::ViewPreferencesChanged { epoch, preferences } =
                events.recv_timeout(Duration::from_secs(30)).unwrap()
            {
                assert_eq!(epoch, session.epoch());
                updates.push(preferences.unwrap());
            }
        }
        assert_eq!(updates[0].sidebar_hidden_apps, ["library"]);
        assert_eq!(updates[0].library_view_mode, LibraryViewMode::List);
        assert_eq!(updates[1].library_view_mode, LibraryViewMode::Grid);
        session.shutdown();

        let (reopened, events) = LibrarySession::spawn(options);
        loop {
            if let RuntimeEvent::LibraryReady { preferences, .. } =
                events.recv_timeout(Duration::from_secs(30)).unwrap()
            {
                assert_eq!(preferences.unwrap(), updates[1]);
                break;
            }
        }
        reopened.shutdown();
    }

    #[test]
    fn edits_publish_new_snapshots_in_memory_without_exporting_the_library() {
        let temporary = tempfile::tempdir().unwrap();
        let library_root = temporary.path().join("library");
        copy_tree(&repository_root().join("examples/library"), &library_root);
        let cache_root = temporary.path().join("cache");
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            import_fixture(&library_root),
            temporary.path(),
            &cache_root,
        ));
        let before = receive_ready(&events);
        assert!(!cache_root.join("public").exists());
        assert!(before.note_by_id("notes/runtime_created").is_none());

        session
            .client()
            .create_source(CreateSourceInput {
                note_id: "notes/runtime_created".into(),
                source_file: "notes/runtime_created.md".into(),
                markdown: "# Runtime Created\n\nWritten through the session actor.\n".into(),
            })
            .unwrap();

        let snapshot = receive_change(&session, &events);
        assert!(snapshot.sequence() > before.sequence());
        assert!(!Arc::ptr_eq(&before.indexes, &snapshot.indexes));
        assert!(before.note_by_id("notes/runtime_created").is_none());
        assert!(snapshot.note_by_id("notes/runtime_created").is_some());
        assert!(!cache_root.join("public").exists());
        session.shutdown();
    }

    #[test]
    fn person_editor_publishes_notes_and_rejects_an_external_revision_change() {
        let temporary = tempfile::tempdir().unwrap();
        let repository = repository_root();
        let library = temporary.path().join("library");
        copy_tree(&repository.join("examples/library"), &library);
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            import_fixture(&library),
            repository,
            temporary.path().join("cache"),
        ));
        let snapshot = receive_ready(&events);
        let library = snapshot.library_root().to_owned();
        let id = snapshot
            .note_by_source("people/jamie_chen.md")
            .unwrap()
            .id
            .clone();
        let client = session.client();
        let source = client.read_source(id.clone()).unwrap();
        let mut fields = read_person_fields(&source.markdown).unwrap();
        fields.name = "Jamie Chen, PhD".into();
        fields.body = "# Jamie Chen\n\nUpdated profile text.\n".into();
        let saved = client
            .update_person_at_revision(
                UpdatePersonInput {
                    note_id: id.clone(),
                    fields: fields.clone(),
                },
                source.revision,
            )
            .unwrap();
        assert_eq!(saved.note.title, fields.name);
        let snapshot = receive_change(&session, &events);
        assert!(
            snapshot
                .note_content(&id)
                .unwrap()
                .content
                .contains("Updated profile text.")
        );
        let view = &snapshot.relationship_views().unwrap().views["known_from"];
        assert!(
            view.nodes
                .iter()
                .any(|node| node.note_id == id && node.label == fields.name)
        );

        let saved_source = client.read_source(id.clone()).unwrap();
        assert!(
            saved_source
                .markdown
                .contains("profession: Service designer")
        );
        assert!(saved_source.markdown.contains("relation_to:"));
        assert!(saved_source.markdown.contains("latitude:"));
        let external = format!("{}\nAn external edit.\n", saved_source.markdown);
        let path = library.join(&saved_source.source_file);
        fs::write(&path, &external).unwrap();
        assert!(
            client
                .update_person_at_revision(
                    UpdatePersonInput {
                        note_id: id,
                        fields
                    },
                    saved_source.revision,
                )
                .is_err()
        );
        assert_eq!(fs::read_to_string(path).unwrap(), external);
        session.shutdown();
    }

    #[test]
    fn public_client_task_mutations_publish_the_updated_snapshot() {
        let temporary = tempfile::tempdir().unwrap();
        let library_root = temporary.path().join("library");
        copy_tree(&repository_root().join("examples/library"), &library_root);
        let cache_root = temporary.path().join("cache");
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            import_fixture(&library_root),
            temporary.path(),
            cache_root,
        ));
        let before = receive_ready(&events);
        let task = before.tasks.first().expect("example task").clone();
        let status = if task.status == TaskStatus::InProgress {
            TaskStatus::Todo
        } else {
            TaskStatus::InProgress
        };

        let result = session
            .client()
            .mutate_task(MutateTaskInput {
                task_id: task.id.clone(),
                command: TaskCommand::ChangeStatus { status },
            })
            .unwrap();
        assert_eq!(result.task.status, status);

        let snapshot = receive_change(&session, &events);
        assert_eq!(
            snapshot
                .tasks
                .iter()
                .find(|candidate| candidate.id == task.id)
                .map(|candidate| candidate.status),
            Some(status)
        );
        session.shutdown();
    }

    #[test]
    fn task_reorders_use_latest_neighbors_and_preserve_external_edits() {
        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        fs::create_dir_all(library.join("tasks")).unwrap();
        for (id, status, order) in [
            ("task_first", "todo", 1000),
            ("task_hidden", "todo", 2000),
            ("task_last", "todo", 3000),
            ("task_completed", "done", 1000),
        ] {
            fs::write(library.join(format!("tasks/{id}.md")), format!(
                "---\ntype: task\nschema_version: 1\nid: {id}\ntitle: {id}\nstatus: {status}\nsort_order: {order}\n---\n\n# {id}\n\nA test task.\n"
            )).unwrap();
        }
        fs::create_dir_all(library.join("projects/work")).unwrap();
        fs::write(
            library.join("projects/work/work.md"),
            "---\ntype: project\nschema_version: 1\nid: project_work\ntitle: Work\nstatus: active\n---\n\n# Work\n",
        ).unwrap();
        fs::write(
            library.join("tasks/project_task.md"),
            "---\ntype: task\nschema_version: 1\nid: task_project\ntitle: Project task\nstatus: done\nsort_order: 9000\nproject: \"[[projects/work/work|Work]]\"\n---\n\n# Project task\n",
        ).unwrap();
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            import_fixture(&library),
            temporary.path(),
            temporary.path().join("cache"),
        ));
        let before = loop {
            match events.recv_timeout(Duration::from_secs(10)).unwrap() {
                RuntimeEvent::LibraryReady { snapshot, .. } => break snapshot,
                RuntimeEvent::ServiceStatus { status, .. } => assert_ne!(
                    status.kind,
                    ServiceStatusKind::Unavailable,
                    "{}",
                    status.message
                ),
                _ => {}
            }
        };
        let library = before.library_root().to_owned();
        let revision = |id| before.task_source_revision(id).unwrap().to_owned();
        let client = session.client();
        let relative = |id: &str, edge| TaskMoveTarget::Relative {
            task_id: id.into(),
            edge,
        };
        assert!(
            client
                .move_task(
                    "task_first".into(),
                    relative("task_first", TaskDropEdge::After),
                    revision("task_first")
                )
                .unwrap()
                .is_none()
        );
        let moved = client
            .move_task(
                "task_last".into(),
                relative("task_first", TaskDropEdge::Before),
                revision("task_last"),
            )
            .unwrap()
            .unwrap();
        assert_eq!(moved.task.sort_order, 500.);
        let moved_next = client
            .move_task(
                "task_hidden".into(),
                relative("task_last", TaskDropEdge::After),
                revision("task_hidden"),
            )
            .unwrap()
            .unwrap();
        assert_eq!(moved_next.task.sort_order, 750.);
        let completed = client
            .move_task(
                "task_first".into(),
                TaskMoveTarget::End(TaskStatus::Done),
                revision("task_first"),
            )
            .unwrap()
            .unwrap();
        assert_eq!(completed.task.sort_order, 10000.);
        assert_eq!(completed.task.status, TaskStatus::Done);
        assert!(!completed.task.completed_at.is_empty());
        let path = library.join(&completed.source.source_file);
        let external = format!(
            "{}\nAn external edit.\n",
            fs::read_to_string(&path).unwrap()
        );
        fs::write(&path, &external).unwrap();
        assert!(
            client
                .move_task(
                    "task_first".into(),
                    TaskMoveTarget::Start(TaskStatus::Blocked),
                    completed.source.revision
                )
                .is_err()
        );
        assert_eq!(fs::read_to_string(path).unwrap(), external);
        session.shutdown();
    }

    #[test]
    fn a_changed_relation_replaces_the_old_one_or_leaves_it() {
        use TaskRelationKind::*;
        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        fs::create_dir_all(library.join("tasks")).unwrap();
        for slug in ["design", "build", "launch"] {
            fs::write(
                library.join(format!("tasks/{slug}.md")),
                format!("---\ntype: task\nschema_version: 1\nid: task_{slug}\nstatus: todo\n---\n\n# {slug}\n"),
            )
            .unwrap();
        }
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            import_fixture(&library),
            temporary.path(),
            temporary.path().join("cache"),
        ));
        receive_ready(&events);
        let client = session.client();
        let add = |task: &str, relation, target: &str| {
            client
                .mutate_task(MutateTaskInput {
                    task_id: task.into(),
                    command: TaskCommand::AddRelation {
                        relation,
                        target_task_id: target.into(),
                    },
                })
                .unwrap();
            receive_change(&session, &events)
        };
        let change = |from, to| {
            client.change_task_relation("task_design".into(), "task_build".into(), from, to)
        };
        let task = |snapshot: &AppSnapshot, id: &str| {
            let found = snapshot.tasks.iter().find(|task| task.id == id);
            found.unwrap().clone()
        };
        add("task_design", Blocking, "task_build");

        change(Blocking, Child).unwrap();
        let snapshot = receive_change(&session, &events);
        let build = task(&snapshot, "task_build");
        assert_eq!(build.parent_task_id, "task_design");
        assert!(build.blocked_by_task_ids.is_empty());

        change(Child, BlockedBy).unwrap();
        let snapshot = receive_change(&session, &events);
        assert_eq!(
            task(&snapshot, "task_design").blocked_by_task_ids,
            ["task_build"]
        );
        assert_eq!(task(&snapshot, "task_build").parent_task_id, "");

        // Launch waits on Design, and Build on Launch, so Design can't also
        // wait on Build.
        change(BlockedBy, Related).unwrap();
        receive_change(&session, &events);
        add("task_design", Blocking, "task_launch");
        add("task_launch", Blocking, "task_build");
        let refused = change(Related, BlockedBy).unwrap_err();
        assert!(
            refused.to_string().contains("wait on each other"),
            "{refused}"
        );
        let snapshot = add("task_design", Related, "task_launch");
        let design = task(&snapshot, "task_design");
        assert_eq!(design.related_task_ids, ["task_build", "task_launch"]);
        assert!(design.blocked_by_task_ids.is_empty());
        session.shutdown();
    }

    #[test]
    fn task_form_mutations_preserve_external_edits_and_publish_a_new_revision() {
        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        copy_tree(&repository_root().join("examples/library"), &library);
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            import_fixture(&library),
            temporary.path(),
            temporary.path().join("cache"),
        ));
        let before = receive_ready(&events);
        let library = before.library_root().to_owned();
        let task = before.tasks.first().unwrap();
        let previous_revision = before
            .task_source_revision(&task.note_id)
            .unwrap()
            .to_owned();
        let person_id = before
            .notes
            .iter()
            .find(|note| note.section == "people")
            .unwrap()
            .id
            .clone();
        let client = session.client();
        let input = MutateTaskInput {
            task_id: task.id.clone(),
            command: TaskCommand::Update {
                fields: TaskFields {
                    title: "Revised task".into(),
                    description: "First line.\nSecond line.".into(),
                    status: TaskStatus::Blocked,
                    target_date: "2026-12-10".into(),
                    target_time: "09:30".into(),
                    recurrence: None,
                    reminder_minutes: None,
                    estimate_minutes: 25,
                    people_ids: vec![person_id.clone()],
                    tags: vec!["group:Planning".into(), "deadline:2026-12-12".into()],
                },
            },
        };
        let saved = client
            .mutate_task_at_revision(input.clone(), Some(previous_revision.clone()))
            .unwrap();
        assert_eq!(saved.task.title, "Revised task");
        assert_eq!(saved.task.target_time, "09:30");
        assert_eq!(saved.task.estimate_minutes, 25);
        assert_eq!(saved.task.people[0].note_id, person_id);
        assert_ne!(saved.source.revision, previous_revision);
        let updated = receive_change(&session, &events);
        assert_eq!(
            updated.task_source_revision(&task.note_id),
            Some(saved.source.revision.as_str())
        );
        assert_eq!(
            updated
                .tasks
                .iter()
                .find(|entry| entry.id == task.id)
                .unwrap()
                .subtasks,
            task.subtasks
        );
        let source = client.read_source(&task.note_id).unwrap();
        let path = library.join(&source.source_file);
        let external = format!("{}\nAn external edit.\n", source.markdown);
        fs::write(&path, &external).unwrap();
        assert!(
            client
                .mutate_task_at_revision(input, Some(saved.source.revision))
                .is_err()
        );
        assert_eq!(fs::read_to_string(path).unwrap(), external);
        session.shutdown();
    }

    #[test]
    fn saving_a_note_includes_other_edits_in_the_working_tree() {
        let temporary = tempfile::tempdir().unwrap();
        let library_root = temporary.path().join("library");
        copy_tree(&repository_root().join("examples/library"), &library_root);
        let cache_root = temporary.path().join("cache");
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            import_fixture(&library_root),
            temporary.path(),
            cache_root,
        ));
        let before = receive_ready(&events);
        let library_root = before.library_root().to_owned();
        let welcome = before
            .notes
            .iter()
            .find(|note| note.source_file == "notes/welcome.md")
            .unwrap();
        let welcome_id = welcome.id.clone();
        let source_path = library_root.join(&welcome.source_file);
        let mut edited = fs::read_to_string(&source_path).unwrap();
        edited.push_str("\n\nUpdated in the working tree.\n");
        fs::write(source_path, edited).unwrap();
        let client = session.client();
        let other = client.read_source("notes/field_note_template").unwrap();
        client
            .save_source(SaveSourceInput {
                note_id: other.note_id,
                source_file: other.source_file,
                markdown: format!("{}\nEdited from Castle.\n", other.markdown),
                expected_revision: other.revision,
            })
            .unwrap();

        let snapshot = receive_change(&session, &events);
        assert!(
            snapshot
                .note_content(&welcome_id)
                .unwrap()
                .content
                .contains("Updated in the working tree.")
        );
        session.shutdown();
    }

    /// A symlink in the working tree makes the project refuse to commit.
    #[cfg(unix)]
    fn block_commits(root: &Path) -> PathBuf {
        let blocker = root.join(".unsupported");
        std::os::unix::fs::symlink("missing", &blocker).unwrap();
        blocker
    }

    #[cfg(unix)]
    #[test]
    fn failed_creations_and_moves_leave_the_acknowledged_catalog_and_files() {
        let temporary = tempfile::tempdir().unwrap();
        let project = temporary.path().join("Library.castle");
        castle_project::Project::create(&project).unwrap();
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            &project,
            repository_root(),
            temporary.path().join("cache"),
        ));
        let root = receive_ready(&events).library_root().to_owned();
        let client = session.client();
        let create = || client.create_titled_note("notes".into(), "Plan".into());
        let blocker = block_commits(&root);
        assert!(create().is_err());
        assert!(!root.join("notes/plan.md").exists());
        assert!(
            client
                .create_named_folder("notes".into(), "Folder".into())
                .is_err()
        );
        assert_eq!(fs::read_dir(root.join("notes")).unwrap().count(), 0);
        fs::remove_file(blocker).unwrap();
        let plan = create().unwrap();
        assert_eq!(plan.source_file, "notes/plan.md");
        let original = client.read_source(&plan.note_id).unwrap();
        let blocker = block_commits(&root);
        assert!(
            client
                .move_source(MoveSourceInput {
                    note_id: plan.note_id.clone(),
                    source_file: plan.source_file,
                    destination_source_file: "notes/moved.md".into(),
                    expected_revision: plan.revision,
                })
                .is_err()
        );
        assert_eq!(client.read_source(&plan.note_id).unwrap(), original);
        assert!(!root.join("notes/moved.md").exists());
        fs::remove_file(blocker).unwrap();
        session.shutdown();
        let reopened = castle_project::Library::open(&project).unwrap();
        assert_eq!(
            fs::read_dir(reopened.root().join("notes")).unwrap().count(),
            1
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_note_can_be_saved_again_after_the_project_could_not_commit_it() {
        let temporary = tempfile::tempdir().unwrap();
        let source = temporary.path().join("Library");
        fs::create_dir_all(source.join("notes")).unwrap();
        fs::write(source.join("notes/hello.md"), "# Hello\n\nBefore\n").unwrap();
        let project = import_fixture(&source);
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            &project,
            repository_root(),
            temporary.path().join("cache"),
        ));
        let root = receive_ready(&events).library_root().to_owned();
        let client = session.client();
        let original = client.read_source("notes/hello").unwrap();
        let save = |markdown: &str| {
            client.save_source(SaveSourceInput {
                note_id: original.note_id.clone(),
                source_file: original.source_file.clone(),
                markdown: markdown.into(),
                expected_revision: original.revision.clone(),
            })
        };

        let blocker = block_commits(&root);
        for draft in ["# Hello\n\nFirst try\n", "# Hello\n\nSecond try\n"] {
            let error = save(draft).unwrap_err().to_string();
            assert!(error.contains("Unsupported file type"), "{error}");
            // An editor checking for conflicts must see the acknowledged revision.
            assert_eq!(client.read_source("notes/hello").unwrap(), original);
        }
        fs::remove_file(blocker).unwrap();
        save("# Hello\n\nThird try\n").unwrap();
        // The acknowledged save ends the exception for the old revision.
        let stale = save("# Hello\n\nStale\n").unwrap_err();
        assert!(stale.is::<SourceConflict>(), "{stale:#}");

        session.shutdown();
        let exported = temporary.path().join("exported");
        castle_project::Project::open(&project)
            .unwrap()
            .export(&exported)
            .unwrap();
        assert_eq!(
            fs::read_to_string(exported.join("notes/hello.md")).unwrap(),
            "# Hello\n\nThird try\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn retrying_a_failed_save_preserves_a_later_external_edit() {
        let temporary = tempfile::tempdir().unwrap();
        let source = temporary.path().join("Library");
        fs::create_dir_all(source.join("notes")).unwrap();
        fs::write(source.join("notes/hello.md"), "# Hello\n\nBefore\n").unwrap();
        let project = import_fixture(&source);
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            &project,
            repository_root(),
            temporary.path().join("cache"),
        ));
        let root = receive_ready(&events).library_root().to_owned();
        let client = session.client();
        let original = client.read_source("notes/hello").unwrap();
        let input = SaveSourceInput {
            note_id: original.note_id,
            source_file: original.source_file,
            markdown: "# Hello\n\nDraft\n".into(),
            expected_revision: original.revision,
        };

        let blocker = block_commits(&root);
        client.save_source(input.clone()).unwrap_err();
        fs::remove_file(blocker).unwrap();
        let external = "# Hello\n\nWritten by another program\n";
        fs::write(root.join("notes/hello.md"), external).unwrap();

        assert!(client.save_source(input).is_err());
        assert_eq!(
            fs::read_to_string(root.join("notes/hello.md")).unwrap(),
            external
        );
        session.shutdown();
    }

    #[cfg(unix)]
    #[test]
    fn a_canvas_can_be_saved_again_after_the_project_could_not_commit_it() {
        let temporary = tempfile::tempdir().unwrap();
        let source = temporary.path().join("Library");
        fs::create_dir_all(source.join("notes")).unwrap();
        let project = import_fixture(&source);
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            &project,
            repository_root(),
            temporary.path().join("cache"),
        ));
        let root = receive_ready(&events).library_root().to_owned();
        let client = session.client();
        let canvas = client.create_canvas("Board".into()).unwrap();
        let path = canvas.file.relative_path.clone();
        let save = |text: &str| {
            let mut data = canvas.data.clone();
            let mut node = CanvasNode {
                id: "card".into(),
                kind: CanvasNodeKind::Text,
                x: 0,
                y: 0,
                width: 200,
                height: 100,
                properties: Default::default(),
            };
            node.set_text("text", text);
            data.nodes.push(node);
            client.save_canvas(path.clone(), canvas.revision.clone(), data)
        };

        let blocker = block_commits(&root);
        save("First").unwrap_err();
        assert_eq!(
            client.open_canvas(path.clone()).unwrap().revision,
            canvas.revision
        );
        fs::remove_file(blocker).unwrap();
        save("Second").unwrap();

        let reopened = client.open_canvas(path.clone()).unwrap();
        assert_eq!(reopened.data.nodes[0].text("text"), Some("Second"));
        session.shutdown();
    }

    #[test]
    fn renaming_a_canvas_keeps_its_contents_and_the_links_to_it() {
        let temporary = tempfile::tempdir().unwrap();
        let source = temporary.path().join("Library");
        fs::create_dir_all(source.join("notes")).unwrap();
        fs::create_dir_all(source.join("canvas/plans")).unwrap();
        let link = "/canvas?file=plans%2Froadmap.canvas";
        let note = format!("# Trip\n\nSee [the plan]({link}).\n");
        fs::write(source.join("notes/trip.md"), &note).unwrap();
        fs::write(source.join("notes/other.md"), "# Other\n").unwrap();
        fs::write(
            source.join("canvas/plans/roadmap.canvas"),
            "{\"kept\":true}",
        )
        .unwrap();
        fs::write(source.join("canvas/plans/taken.canvas"), "{}").unwrap();
        let board = format!(
            r#"{{"nodes":[{{"id":"a","type":"link","url":"{link}","x":0,"y":0,"width":9,"height":9}}]}}"#
        );
        fs::write(source.join("canvas/index.canvas"), &board).unwrap();
        let project = import_fixture(&source);
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            &project,
            repository_root(),
            temporary.path().join("cache"),
        ));
        let root = receive_ready(&events).library_root().to_owned();
        let client = session.client();
        let rename = |path: &str, title: &str| client.rename_canvas(path.into(), title.into());
        let paths = || {
            let files = client.list_canvases().unwrap().into_iter();
            files.map(|file| file.relative_path).collect::<Vec<_>>()
        };

        let error = rename("plans/roadmap.canvas", "taken").unwrap_err();
        assert!(error.to_string().contains("already exists"), "{error:#}");
        assert!(rename("plans/roadmap.canvas", "../roadmap").is_err());
        // A commit that fails puts the file and every link back.
        #[cfg(unix)]
        {
            let blocker = block_commits(&root);
            rename("plans/roadmap.canvas", "Q3 OKRs").unwrap_err();
            fs::remove_file(blocker).unwrap();
        }
        assert_eq!(
            paths(),
            ["index.canvas", "plans/roadmap.canvas", "plans/taken.canvas"]
        );
        assert_eq!(
            fs::read_to_string(root.join("notes/trip.md")).unwrap(),
            note
        );
        assert_eq!(
            fs::read_to_string(root.join("canvas/index.canvas")).unwrap(),
            board
        );

        // Changing only the capitals is a rename too.
        let capitals = rename("plans/roadmap.canvas", "Roadmap").unwrap();
        assert_eq!(capitals.file.relative_path, "plans/Roadmap.canvas");
        let renamed = rename("plans/Roadmap.canvas", "Q3 OKRs").unwrap();
        assert_eq!(renamed.file.name, "Q3 OKRs.canvas");
        assert_eq!(renamed.data.extensions["kept"], true);
        assert_eq!(
            paths(),
            ["index.canvas", "plans/Q3 OKRs.canvas", "plans/taken.canvas"]
        );
        let new_link = canvas_address("plans/Q3 OKRs.canvas");
        assert_eq!(
            client.read_source("notes/trip").unwrap().markdown,
            note.replace(link, &new_link)
        );
        assert_eq!(
            client.read_source("notes/other").unwrap().markdown,
            "# Other\n"
        );
        let index = client.open_canvas("index.canvas".into()).unwrap();
        assert_eq!(index.data.nodes[0].text("url"), Some(new_link.as_str()));
        client
            .save_canvas(renamed.file.relative_path, renamed.revision, renamed.data)
            .unwrap();

        session.shutdown();
        let exported = temporary.path().join("exported");
        castle_project::Project::open(&project)
            .unwrap()
            .export(&exported)
            .unwrap();
        assert!(exported.join("canvas/plans/Q3 OKRs.canvas").is_file());
        assert!(!exported.join("canvas/plans/roadmap.canvas").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_sheet_can_be_saved_again_after_the_project_could_not_commit_it() {
        let workbook = |name: &str| SpreadsheetWorkbook {
            sheets: vec![castle_core::Spreadsheet {
                name: name.into(),
                rows: Vec::new(),
                row_count: 0,
                column_count: 0,
                truncated: false,
            }],
        };
        let temporary = tempfile::tempdir().unwrap();
        let source = temporary.path().join("Library");
        fs::create_dir_all(source.join("sheets")).unwrap();
        fs::write(
            source.join("sheets/budget.ods"),
            workbook("Before").to_ods().unwrap(),
        )
        .unwrap();
        let project = import_fixture(&source);
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            &project,
            repository_root(),
            temporary.path().join("cache"),
        ));
        let root = receive_ready(&events).library_root().to_owned();
        let client = session.client();
        let original = client.open_sheet("budget.ods".into()).unwrap();
        let save = |name: &str| {
            client.save_sheet(
                "budget.ods".into(),
                original.revision.clone(),
                workbook(name),
            )
        };

        let blocker = block_commits(&root);
        save("First").unwrap_err();
        assert_eq!(
            client.open_sheet("budget.ods".into()).unwrap().revision,
            original.revision
        );
        fs::remove_file(blocker).unwrap();
        save("Second").unwrap();

        let reopened = client.open_sheet("budget.ods".into()).unwrap();
        assert_eq!(reopened.workbook.sheets[0].name, "Second");
        session.shutdown();
    }

    #[test]
    fn completing_a_recurring_task_advances_its_schedule_once_and_keeps_the_reminder() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("Library");
        fs::create_dir_all(&source).unwrap();
        let project = import_fixture(&source);
        let spawn = || {
            LibrarySession::spawn(LibrarySessionOptions::new(
                &project,
                repository_root(),
                temp.path().join("cache"),
            ))
        };
        let (session, events) = spawn();
        receive_ready(&events);
        let client = session.client();
        let saved = client
            .create_task(CreateTaskInput {
                fields: TaskFields {
                    title: "Weekly check".into(),
                    target_date: "2096-07-12".into(),
                    target_time: "09:30".into(),
                    recurrence: Some(TaskRecurrence::Weekly),
                    reminder_minutes: Some(15),
                    tags: vec!["deadline:2096-07-14".into(), "group:Work".into()],
                    ..Default::default()
                },
            })
            .unwrap();
        let complete = || {
            client.mutate_task_at_revision(
                MutateTaskInput {
                    task_id: saved.task.id.clone(),
                    command: TaskCommand::ChangeStatus {
                        status: TaskStatus::Done,
                    },
                },
                Some(saved.source.revision.clone()),
            )
        };
        let updated = complete().unwrap();
        assert_eq!(updated.task.id, saved.task.id);
        assert!(
            complete().is_err(),
            "a stale command must not skip the next occurrence"
        );
        session.shutdown();
        let (session, events) = spawn();
        let after = receive_ready(&events);
        assert_eq!(after.tasks.len(), 1);
        let next = &after.tasks[0];
        assert_eq!(next.status, TaskStatus::Todo);
        assert_eq!(next.target_date, "2096-07-19");
        assert_eq!(next.target_time, "09:30");
        assert_eq!(next.reminder_minutes, Some(15));
        assert_eq!(next.recurrence, Some(TaskRecurrence::Weekly));
        assert!(next.completed_at.is_empty());
        assert!(next.tags.contains(&"deadline:2096-07-21".into()));
        assert!(next.tags.contains(&"group:Work".into()));
        session.shutdown();
    }

    #[cfg(unix)]
    #[test]
    fn task_retry_after_commit_failure_uses_the_acknowledged_revision() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("Library");
        fs::create_dir_all(source.join("tasks")).unwrap();
        fs::write(
            source.join("tasks/test.md"),
            "---\ntype: task\nschema_version: 1\nid: task_test\nstatus: todo\n---\n\n# Test\n",
        )
        .unwrap();
        let project = import_fixture(&source);
        let spawn = || {
            LibrarySession::spawn(LibrarySessionOptions::new(
                &project,
                repository_root(),
                temp.path().join("cache"),
            ))
        };
        let (session, events) = spawn();
        let before = receive_ready(&events);
        let client = session.client();
        let revision = before
            .task_source_revision("task_test")
            .unwrap()
            .to_string();
        let save = || {
            client.mutate_task_at_revision(
                MutateTaskInput {
                    task_id: "task_test".into(),
                    command: TaskCommand::ChangeStatus {
                        status: TaskStatus::Done,
                    },
                },
                Some(revision.clone()),
            )
        };
        let blocker = block_commits(before.library_root());
        let failed = save().unwrap_err().to_string();
        let draft = client.read_source("task_test").unwrap().markdown;
        fs::remove_file(blocker).unwrap();
        let retry = save().map(|r| r.task.status);
        session.shutdown();
        let (session, events) = spawn();
        let after = receive_ready(&events);
        assert!(draft.contains("status: todo"));
        session.shutdown();
        assert!(failed.contains("Unsupported file type"));
        assert!(
            retry.is_ok(),
            "retry should succeed after clearing a failed commit"
        );
        assert_eq!(after.tasks[0].status, TaskStatus::Done);
    }
    #[cfg(unix)]
    #[test]
    fn task_creation_retry_after_commit_failure_creates_only_one_task() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("Library");
        fs::create_dir_all(&source).unwrap();
        let project = import_fixture(&source);
        let spawn = || {
            LibrarySession::spawn(LibrarySessionOptions::new(
                &project,
                repository_root(),
                temp.path().join("cache"),
            ))
        };
        let (session, events) = spawn();
        let before = receive_ready(&events);
        let client = session.client();
        let save = || {
            client.create_task(CreateTaskInput {
                fields: TaskFields {
                    title: "Ship it".into(),
                    description: String::new(),
                    status: TaskStatus::Todo,
                    target_date: String::new(),
                    target_time: String::new(),
                    recurrence: None,
                    reminder_minutes: None,
                    estimate_minutes: 0,
                    tags: vec![],
                    people_ids: vec![],
                },
            })
        };
        let blocker = block_commits(before.library_root());
        let failed = save().unwrap_err().to_string();
        fs::remove_file(blocker).unwrap();
        let retry = save().map(|r| r.task.id);
        session.shutdown();
        let (session, events) = spawn();
        let after = receive_ready(&events);
        assert!(failed.contains("Unsupported file type"));
        session.shutdown();
        assert!(retry.is_ok());
        assert_eq!(after.tasks.len(), 1);
    }
}
