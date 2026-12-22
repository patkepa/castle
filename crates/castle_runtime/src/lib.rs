mod chat;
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
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow};
pub use castle_contracts::{
    CatalogNote, CreateSourceInput, CreateTaskInput, DeleteFolderInput, DeleteFolderResult,
    DeleteSourceInput, DeleteSourceResult, DeleteTaskInput, DeleteTaskResult, KnowledgeBase,
    LibraryFolder, MoveSourceInput, MoveSourceResult, MutateTaskInput, RestoreSourceInput,
    RestoreTaskInput, SaveSourceInput, SaveSourceResult, SectionSummary, Shortcut, SourceDocument,
    Task, TaskCommand, TaskFields, TaskMutationResult, TaskPerson, TaskRelationKind, TaskStatus,
    TaskSubtask,
};
use castle_contracts::{CompilationDelta, CreateFolderInput, CreateFolderResult, ServiceState};
pub use castle_contracts::{
    PersonFields, PersonMutationResult, PersonRelation, PersonStatus, UpdatePersonInput,
};
use castle_core::{CastleCompilation, CastleService, ServiceOptions};
use notify::{Event, EventKind, RecursiveMode, Watcher};
use serde::Deserialize;

pub use castle_contracts::{CalendarEvent, CalendarEventKind, CalendarEventRecurrence};
pub use castle_core::{
    BacklinkGroup, BacklinkOccurrence, Heading, NoteContent, TrashItem, github_slug,
};
pub use castle_core::{
    CalendarEventEdit, CalendarEventFields, CastleCreation, CastleCreationResult,
};
pub use castle_core::{
    CanvasDocument, CanvasEdge, CanvasMediaKind, CanvasNode, CanvasNodeKind, JsonCanvas,
    ManagedCanvas, canvas_file_name, resolve_canvas_media,
};
use castle_core::{CanvasLibrary, SheetLibrary};
pub use castle_core::{
    MAX_PREVIEW_COLUMNS, MAX_PREVIEW_ROWS, ManagedSheet, SheetCellKind, SpreadsheetDocument,
    SpreadsheetWorkbook, spreadsheet_column_label,
};
pub use castle_core::{locale_compare, normalize_search_text, read_person_fields};
pub use castle_index::{EmbeddingRuntimeState, SearchRequest, SearchResponse};
pub use chat::{
    CHAT_AUDIT_RETENTION, ChatAnswer, ChatAudit, ChatAuditEntry, ChatCitation, ChatOutcome,
    ChatProviderKind, ChatRequest, ChatRun, CodexProvider, ExternalConsent, MAX_CHAT_CONTEXT_BYTES,
    MAX_CHAT_SOURCES,
};
pub use library_registry::{LibraryRegistry, RecentLibrary};
pub use playlist_state::{PlaylistFolderState, PlaylistProgress, PlaylistState, PlaylistStore};
pub use relationship_views::{
    RelationshipEdge, RelationshipEdgeKind, RelationshipNode, RelationshipNodeKind,
    RelationshipView, RelationshipViews,
};
pub use search::KnowledgeInsights;
pub use task_order::{TaskDropEdge, TaskMoveTarget, compare_task_order};
pub use view_preferences::{
    LibraryViewMode, SIDEBAR_APPS, SidebarNoteView, TaskViewMode, UpdateViewPreference,
    ViewPreferences,
};

const COMMAND_CAPACITY: usize = 64;
const EVENT_CAPACITY: usize = 64;
const WATCH_DEBOUNCE: Duration = Duration::from_millis(100);
const WATCH_IDLE_TICK: Duration = Duration::from_millis(500);
#[cfg(not(test))]
const WATCH_FALLBACK_SCAN: Duration = Duration::from_secs(30);
#[cfg(test)]
const WATCH_FALLBACK_SCAN: Duration = Duration::from_secs(1);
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
    local_embeddings: bool,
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
            local_embeddings: false,
        }
    }

    pub fn with_local_embeddings(mut self) -> Self {
        self.local_embeddings = true;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct DirectoryKey {
    section: String,
    directory: Vec<String>,
}

#[derive(Debug)]
pub struct AppSnapshot {
    pub project_path: Option<PathBuf>,
    pub media_base: Option<String>,
    epoch: SessionEpoch,
    sequence: u64,
    compilation: Arc<CastleCompilation>,
    relationship_views: OnceLock<Option<RelationshipViews>>,
    normalized_search_entries: OnceLock<Vec<String>>,
    note_indexes_by_id: HashMap<String, usize>,
    note_indexes_by_route: HashMap<String, usize>,
    note_indexes_by_source: HashMap<String, usize>,
    note_resource_indexes_by_id: HashMap<String, usize>,
    note_indexes_by_directory: HashMap<DirectoryKey, Vec<usize>>,
    folder_indexes_by_directory: HashMap<DirectoryKey, Vec<usize>>,
}

impl AppSnapshot {
    fn from_service(epoch: SessionEpoch, service: &CastleService) -> Self {
        let mut snapshot = Self::new(epoch, service.publication_compilation());
        if service.project_library.identity() != service.project_library.root() {
            snapshot.project_path = Some(service.project_library.identity().to_owned());
            snapshot.media_base = service.project_library.media_base().map(str::to_owned);
        }
        snapshot
    }

    pub fn new(epoch: SessionEpoch, compilation: Arc<CastleCompilation>) -> Self {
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

        let mut note_indexes_by_directory = HashMap::<DirectoryKey, Vec<usize>>::new();
        for (index, note) in compilation.knowledge_base.notes.iter().enumerate() {
            note_indexes_by_directory
                .entry(DirectoryKey {
                    section: note.section.clone(),
                    directory: note_directory(note),
                })
                .or_default()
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
            project_path: None,
            media_base: None,
            epoch,
            sequence: NEXT_SNAPSHOT_SEQUENCE.fetch_add(1, Ordering::Relaxed),
            compilation,
            relationship_views: OnceLock::new(),
            normalized_search_entries: OnceLock::new(),
            note_indexes_by_id,
            note_indexes_by_route,
            note_indexes_by_source,
            note_resource_indexes_by_id,
            note_indexes_by_directory,
            folder_indexes_by_directory,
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
                RelationshipViews::deserialize(&self.compilation.relationship_graph).ok()
            })
            .as_ref()
    }

    pub fn library_root(&self) -> &Path {
        &self.compilation.library_root
    }

    pub fn repository_root(&self) -> &Path {
        &self.compilation.repository_root
    }

    pub fn note_by_id(&self, note_id: &str) -> Option<&CatalogNote> {
        self.note_indexes_by_id
            .get(note_id)
            .and_then(|index| self.notes.get(*index))
    }

    pub fn note_index_by_id(&self, note_id: &str) -> Option<usize> {
        self.note_indexes_by_id.get(note_id).copied()
    }

    pub fn note_by_route(&self, route: &str) -> Option<&CatalogNote> {
        self.note_indexes_by_route
            .get(route)
            .and_then(|index| self.notes.get(*index))
    }

    pub fn note_by_source(&self, source: &str) -> Option<&CatalogNote> {
        self.note_indexes_by_source
            .get(source)
            .and_then(|index| self.notes.get(*index))
    }

    pub fn task_source_revision(&self, note_id: &str) -> Option<&str> {
        self.compilation.task_source_revision(note_id)
    }

    pub fn note_markdown(&self, note_index: usize) -> Option<&str> {
        let note = self.notes.get(note_index)?;
        let resource_index = self.note_resource_indexes_by_id.get(&note.id)?;
        self.compilation
            .note_resources
            .get(*resource_index)
            .map(|resource| resource.content.content.as_str())
    }

    pub fn note_content(&self, note_id: &str) -> Option<&NoteContent> {
        let resource_index = self.note_resource_indexes_by_id.get(note_id)?;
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
        (canonical == expected && canonical.is_file()).then_some(canonical)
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
        self.note_indexes_by_directory
            .get(&DirectoryKey {
                section: section.to_owned(),
                directory: directory.to_vec(),
            })
            .cloned()
            .unwrap_or_default()
    }

    pub fn adjacent_notes(&self, note_id: &str) -> (Option<&CatalogNote>, Option<&CatalogNote>) {
        let Some(note) = self.note_by_id(note_id) else {
            return (None, None);
        };
        let mut folder_notes = self.notes_in_directory(&note.section, &note_directory(note));
        folder_notes.sort_by(|&left, &right| {
            castle_core::locale_compare(&self.notes[left].title, &self.notes[right].title)
        });
        let Some(index) = folder_notes
            .iter()
            .position(|&index| self.notes[index].id == note_id)
        else {
            return (None, None);
        };
        let previous = index
            .checked_sub(1)
            .map(|previous| &self.notes[folder_notes[previous]]);
        let next = folder_notes.get(index + 1).map(|&next| &self.notes[next]);
        (previous, next)
    }

    pub fn folders_in_directory(&self, section: &str, directory: &[String]) -> Vec<usize> {
        self.folder_indexes_by_directory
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
    Stale,
    Unavailable,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeServiceStatus {
    pub kind: ServiceStatusKind,
    pub message: String,
    pub generated_at: String,
}

impl RuntimeServiceStatus {
    fn opening() -> Self {
        Self {
            kind: ServiceStatusKind::Opening,
            message: "Castle is opening the library.".into(),
            generated_at: String::new(),
        }
    }

    fn ready(state: &ServiceState) -> Self {
        Self {
            kind: ServiceStatusKind::Ready,
            message: "Castle's native library session is ready.".into(),
            generated_at: state.generated_at.clone(),
        }
    }

    fn failed(kind: ServiceStatusKind, reason: &anyhow::Error) -> Self {
        Self {
            kind,
            message: format!("{reason:#}"),
            generated_at: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentOperation {
    Refresh,
    SaveSource,
    CreateSource,
    CreateFolder,
    MoveSource,
    DeleteSource,
    DeleteFolder,
    RestoreTrash,
    RestoreSource,
    MutateTask,
    CreateTask,
    DeleteTask,
    RestoreTask,
    UpdatePerson,
}

#[derive(Debug, Clone)]
pub enum RuntimeEvent {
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
        operation: ContentOperation,
        delta: Box<CompilationDelta>,
        snapshot: Arc<AppSnapshot>,
    },
}

impl RuntimeEvent {
    pub fn epoch(&self) -> SessionEpoch {
        match self {
            Self::ServiceStatus { epoch, .. }
            | Self::LibraryReady { epoch, .. }
            | Self::ViewPreferencesChanged { epoch, .. }
            | Self::ContentChanged { epoch, .. } => *epoch,
        }
    }
}

type RuntimeResult<T> = std::result::Result<T, String>;
type Reply<T> = mpsc::Sender<RuntimeResult<T>>;

enum LibraryCommand {
    RecoverCloud {
        destination: PathBuf,
        reply: Reply<()>,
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
        reply: Reply<()>,
    },
    SaveSource {
        input: SaveSourceInput,
        reply: Reply<SaveSourceResult>,
    },
    CreateSource {
        input: CreateSourceInput,
        reply: Reply<SaveSourceResult>,
    },
    CreateFolder {
        input: CreateFolderInput,
        reply: Reply<CreateFolderResult>,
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
        expected_revision: Option<String>,
        reply: Reply<PersonMutationResult>,
    },
    RefreshExternalChanges {
        reply: Option<Reply<bool>>,
    },
    CloudWake,
    Shutdown,
}

pub struct LibrarySession {
    epoch: SessionEpoch,
    search: Arc<search::LibrarySearch>,
    commands: Arc<SyncSender<LibraryCommand>>,
    worker: Option<thread::JoinHandle<()>>,
    watcher_stop: Sender<()>,
    watcher: Option<thread::JoinHandle<()>>,
}

#[derive(Clone)]
pub struct LibraryClient {
    epoch: SessionEpoch,
    search: Arc<search::LibrarySearch>,
    commands: SyncSender<LibraryCommand>,
}

pub use castle_project::{
    CloudClient, CloudConflict, CloudContent, CloudDevice, CloudEntry, CloudHistory, CloudMember,
    CloudProjectInfo, CloudRequest,
};
pub use castle_project::{RecoverySummary, import_recovery, is_project};
pub fn import_project(source: &Path, destination: &Path) -> Result<()> {
    castle_project::Project::import(source, destination)
}
pub fn open_cloud_replica(endpoint: &str, id: &str, destination: &Path) -> Result<()> {
    // Apple's dispatch workers have a smaller stack than a Rust thread. Initial
    // Turso schema compilation needs additional stack space in debug builds.
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("castle-cloud-open".into())
            .stack_size(8 * 1024 * 1024)
            .spawn_scoped(scope, || {
                castle_project::Project::download(&CloudClient::saved(endpoint)?, id, destination)
            })?
            .join()
            .map_err(|_| anyhow!("Cloud project opener stopped"))?
    })
}

impl LibraryClient {
    pub fn export_pending(&self, destination: PathBuf) -> Result<()> {
        self.request(|reply| LibraryCommand::RecoverCloud { destination, reply })
    }
    pub fn cloud_attachments(&self) -> Result<Vec<String>> {
        self.request(|reply| LibraryCommand::CloudAttachments { reply })
    }
    pub fn pin_attachment(&self, path: String) -> Result<()> {
        self.request(|reply| LibraryCommand::PinCloud { path, reply })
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
        self.search.search(snapshot, request)
    }

    pub fn knowledge_insights(&self, snapshot: &AppSnapshot) -> Result<KnowledgeInsights> {
        self.search.knowledge_insights(snapshot)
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
            expected_revision: Some(revision),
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
    ) -> Result<()> {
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
            .map_err(anyhow::Error::msg)
    }
}

impl LibrarySession {
    pub fn spawn(options: LibrarySessionOptions) -> (Self, Receiver<RuntimeEvent>) {
        let epoch = SessionEpoch::next();
        let search = Arc::new(search::LibrarySearch::new(
            epoch,
            options.cache_root.join("knowledge"),
            options.local_embeddings,
        ));
        let (command_sender, command_receiver) = mpsc::sync_channel(COMMAND_CAPACITY);
        let (event_sender, event_receiver) = mpsc::sync_channel(EVENT_CAPACITY);
        let (watcher_stop, watcher_stop_receiver) = mpsc::channel();
        let (watcher_ready, watcher_ready_receiver) = mpsc::channel();
        let library_root = options
            .library_root
            .canonicalize()
            .unwrap_or_else(|_| options.library_root.clone());
        let watcher_commands = command_sender.clone();
        let watcher_events = event_sender.clone();
        let watcher = (!castle_project::is_project(&library_root)).then(|| {
            let thread = thread::Builder::new()
                .name(format!("castle-library-watcher-{}", epoch.get()))
                .spawn(move || {
                    run_library_watcher(
                        epoch,
                        library_root,
                        watcher_commands,
                        watcher_events,
                        watcher_stop_receiver,
                        watcher_ready,
                    );
                })
                .expect("Castle could not start its filesystem watcher thread");
            let _ = watcher_ready_receiver.recv();
            thread
        });
        let command_sender = Arc::new(command_sender);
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
                run_library_session(epoch, options, command_receiver, event_sender, cloud)
            })
            .expect("Castle could not start its library worker thread");
        (
            Self {
                epoch,
                search,
                commands: command_sender,
                worker: Some(worker),
                watcher_stop,
                watcher,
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

    pub fn read_source(&self, note_id: impl Into<String>) -> Result<SourceDocument> {
        self.request(|reply| LibraryCommand::ReadSource {
            note_id: note_id.into(),
            reply,
        })
    }

    pub fn save_source(&self, input: SaveSourceInput) -> Result<SaveSourceResult> {
        self.request(|reply| LibraryCommand::SaveSource { input, reply })
    }

    pub fn create_source(&self, input: CreateSourceInput) -> Result<SaveSourceResult> {
        self.client().create_source(input)
    }

    pub fn create_folder(&self, input: CreateFolderInput) -> Result<CreateFolderResult> {
        self.request(|reply| LibraryCommand::CreateFolder { input, reply })
    }

    pub fn move_source(&self, input: MoveSourceInput) -> Result<MoveSourceResult> {
        self.request(|reply| LibraryCommand::MoveSource { input, reply })
    }

    pub fn delete_source(&self, input: DeleteSourceInput) -> Result<DeleteSourceResult> {
        self.request(|reply| LibraryCommand::DeleteSource { input, reply })
    }

    pub fn delete_folder(&self, input: DeleteFolderInput) -> Result<DeleteFolderResult> {
        self.request(|reply| LibraryCommand::DeleteFolder { input, reply })
    }

    pub fn restore_source(&self, input: RestoreSourceInput) -> Result<SaveSourceResult> {
        self.request(|reply| LibraryCommand::RestoreSource { input, reply })
    }

    pub fn mutate_task(&self, input: MutateTaskInput) -> Result<TaskMutationResult> {
        self.client().mutate_task(input)
    }

    pub fn create_task(&self, input: CreateTaskInput) -> Result<TaskMutationResult> {
        self.request(|reply| LibraryCommand::CreateTask { input, reply })
    }

    pub fn delete_task(&self, input: DeleteTaskInput) -> Result<DeleteTaskResult> {
        self.request(|reply| LibraryCommand::DeleteTask { input, reply })
    }

    pub fn restore_task(&self, input: RestoreTaskInput) -> Result<TaskMutationResult> {
        self.request(|reply| LibraryCommand::RestoreTask { input, reply })
    }

    pub fn update_person(&self, input: UpdatePersonInput) -> Result<PersonMutationResult> {
        self.request(|reply| LibraryCommand::UpdatePerson {
            input,
            expected_revision: None,
            reply,
        })
    }

    pub fn refresh_external_changes(&self) -> Result<bool> {
        self.request(|reply| LibraryCommand::RefreshExternalChanges { reply: Some(reply) })
    }

    pub fn shutdown(mut self) {
        self.search.retire();
        let _ = self.watcher_stop.send(());
        let _ = self.commands.send(LibraryCommand::Shutdown);
        if let Some(watcher) = self.watcher.take() {
            let _ = watcher.join();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        self.search.finish_pending();
    }

    fn request<T>(&self, command: impl FnOnce(Reply<T>) -> LibraryCommand) -> Result<T> {
        let (reply_sender, reply_receiver) = mpsc::channel();
        self.commands
            .send(command(reply_sender))
            .map_err(|_| anyhow!("Castle's library session is not running."))?;
        reply_receiver
            .recv()
            .map_err(|_| anyhow!("Castle's library session stopped before replying."))?
            .map_err(anyhow::Error::msg)
    }
}

impl Drop for LibrarySession {
    fn drop(&mut self) {
        self.search.retire();
        let _ = self.watcher_stop.send(());
        if self.worker.is_some() {
            let _ = self.commands.try_send(LibraryCommand::Shutdown);
        }
    }
}

fn run_library_watcher(
    epoch: SessionEpoch,
    library_root: PathBuf,
    commands: SyncSender<LibraryCommand>,
    events: SyncSender<RuntimeEvent>,
    stop: Receiver<()>,
    ready: Sender<()>,
) {
    let (watch_event_sender, watch_events) = mpsc::channel();
    let mut watcher = match notify::recommended_watcher(move |result| {
        let _ = watch_event_sender.send(result);
    }) {
        Ok(watcher) => watcher,
        Err(reason) => {
            send_watcher_error(&events, epoch, anyhow!(reason));
            let _ = ready.send(());
            return;
        }
    };
    if let Err(reason) = watcher.watch(&library_root, RecursiveMode::Recursive) {
        send_watcher_error(&events, epoch, anyhow!(reason));
        let _ = ready.send(());
        return;
    }
    let _ = ready.send(());

    let mut refresh_deadline = None;
    let mut fallback_deadline = Instant::now() + WATCH_FALLBACK_SCAN;
    loop {
        if stop.try_recv().is_ok() {
            break;
        }
        let now = Instant::now();
        let wait = refresh_deadline
            .map(|deadline: Instant| deadline.saturating_duration_since(now))
            .unwrap_or(WATCH_IDLE_TICK)
            .min(WATCH_IDLE_TICK)
            .min(fallback_deadline.saturating_duration_since(now));
        match watch_events.recv_timeout(wait) {
            Ok(Ok(event)) if is_library_content_event(&event, &library_root) => {
                refresh_deadline = Some(Instant::now() + WATCH_DEBOUNCE);
            }
            Ok(Ok(_)) => {}
            Ok(Err(reason)) => send_watcher_error(&events, epoch, anyhow!(reason)),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                send_watcher_error(
                    &events,
                    epoch,
                    anyhow!("Castle's filesystem watcher stopped unexpectedly."),
                );
                break;
            }
        }

        let now = Instant::now();
        let notification_due = refresh_deadline.is_some_and(|deadline| now >= deadline);
        let fallback_due = now >= fallback_deadline;
        if notification_due || fallback_due {
            refresh_deadline = None;
            fallback_deadline = now + WATCH_FALLBACK_SCAN;
            if commands
                .send(LibraryCommand::RefreshExternalChanges { reply: None })
                .is_err()
            {
                break;
            }
        }
    }
}

fn is_library_content_event(event: &Event, library_root: &Path) -> bool {
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    event.paths.iter().any(|path| {
        path.strip_prefix(library_root).is_ok_and(|relative| {
            relative
                .components()
                .all(|component| !component.as_os_str().to_string_lossy().starts_with('.'))
        })
    })
}

fn send_watcher_error(
    events: &SyncSender<RuntimeEvent>,
    epoch: SessionEpoch,
    reason: anyhow::Error,
) {
    let _ = send_status(
        events,
        epoch,
        RuntimeServiceStatus::failed(ServiceStatusKind::Stale, &reason),
    );
}

fn run_library_session(
    epoch: SessionEpoch,
    options: LibrarySessionOptions,
    commands: Receiver<LibraryCommand>,
    events: SyncSender<RuntimeEvent>,
    mut cloud: castle_project::CloudPoller,
) {
    if send_status(&events, epoch, RuntimeServiceStatus::opening()).is_err() {
        return;
    }
    let mut service = match CastleService::open(ServiceOptions {
        library_root: options.library_root,
        repository_root: options.repository_root,
        cache_root: options.cache_root,
    }) {
        Ok(service) => service,
        Err(reason) => {
            let _ = send_status(
                &events,
                epoch,
                RuntimeServiceStatus::failed(ServiceStatusKind::Unavailable, &reason),
            );
            return;
        }
    };
    let state = service.state();
    let snapshot = Arc::new(AppSnapshot::from_service(epoch, &service));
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
    if send_status(&events, epoch, RuntimeServiceStatus::ready(&state)).is_err() {
        return;
    }

    loop {
        if let Err(error) = cloud
            .tick(&mut service.project_library)
            .and_then(|changed| {
                if changed {
                    service.refresh()?;
                    publish_current(&mut service, epoch, &events, ContentOperation::Refresh)?;
                }
                Ok(())
            })
        {
            cloud.error = Some(format!("{error:#}"));
        }
        let command = match commands.recv_timeout(Duration::from_millis(500)) {
            Ok(command) => command,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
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
                let status = service.project_library.sync_status().map(|mut v| {
                    v["error"] = serde_json::json!(cloud.error);
                    v
                });
                send_reply(reply, status);
            }
            LibraryCommand::EnableCloud { endpoint, reply } => {
                send_reply(reply, service.project_library.enable_cloud(&endpoint))
            }
            LibraryCommand::AddMedia { source, reply } => {
                let result = service.project_library.add_media(&source).and_then(|path| {
                    service.refresh()?;
                    publish_current(&mut service, epoch, &events, ContentOperation::Refresh)?;
                    Ok(path)
                });
                send_reply(reply, result);
            }
            LibraryCommand::SaveProjectCopy { destination, reply } => {
                send_reply(reply, service.save_project_copy(&destination))
            }
            LibraryCommand::UpdateViewPreference(update) => {
                let preferences = view_preferences::update(&library_root, update)
                    .and_then(|value| {
                        service.project_library.commit()?;
                        Ok(value)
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
                send_reply(reply, service.read_source(&note_id));
            }
            LibraryCommand::RunCreationAction { action, reply } => {
                let operation = if matches!(action, CastleCreation::CreateTask(_)) {
                    ContentOperation::CreateTask
                } else {
                    ContentOperation::CreateSource
                };
                let result = service.run_creation_action(action);
                if result.as_ref().is_ok_and(|result| result.created) {
                    finish_mutation(&mut service, epoch, &events, operation, reply, result);
                } else {
                    send_reply(reply, result);
                }
            }
            LibraryCommand::CreateTitledNote {
                directory,
                title,
                reply,
            } => {
                let result = service.create_titled_note(&directory, &title);
                finish_mutation(
                    &mut service,
                    epoch,
                    &events,
                    ContentOperation::CreateSource,
                    reply,
                    result,
                );
            }
            LibraryCommand::CreateNamedFolder {
                directory,
                name,
                reply,
            } => {
                let result = service.create_named_folder(&directory, &name);
                finish_mutation(
                    &mut service,
                    epoch,
                    &events,
                    ContentOperation::CreateFolder,
                    reply,
                    result,
                );
            }
            LibraryCommand::SaveSheet {
                path,
                revision,
                workbook,
                reply,
            } => {
                let root = &service.publication_compilation().library_root;
                send_reply(
                    reply,
                    SheetLibrary::new(root)
                        .save(&path, &revision, &workbook)
                        .and_then(|value| {
                            service.project_library.commit()?;
                            Ok(value)
                        }),
                );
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
                let root = &service.publication_compilation().library_root;
                send_reply(
                    reply,
                    castle_core::import_canvas_media(root, &path).and_then(|value| {
                        service.project_library.commit()?;
                        Ok(value)
                    }),
                );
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
                send_reply(
                    reply,
                    CanvasLibrary::new(&service.publication_compilation().library_root)
                        .create(&name)
                        .and_then(|value| {
                            service.project_library.commit()?;
                            Ok(value)
                        }),
                );
            }
            LibraryCommand::SaveCanvas {
                path,
                revision,
                data,
                reply,
            } => {
                send_reply(
                    reply,
                    CanvasLibrary::new(&service.publication_compilation().library_root)
                        .save(&path, &revision, data)
                        .and_then(|value| {
                            service.project_library.commit()?;
                            Ok(value)
                        }),
                );
            }
            LibraryCommand::ReadCalendarEvent { note_id, reply } => {
                send_reply(reply, service.read_calendar_event(&note_id));
            }
            LibraryCommand::SaveCalendarEvent {
                fields,
                edit,
                reply,
            } => {
                let operation = if edit.is_some() {
                    ContentOperation::SaveSource
                } else {
                    ContentOperation::CreateSource
                };
                let result = service.save_calendar_event(fields, edit);
                finish_mutation(&mut service, epoch, &events, operation, reply, result);
            }
            LibraryCommand::SaveSource { input, reply } => {
                let result = service.save_source(input);
                finish_mutation(
                    &mut service,
                    epoch,
                    &events,
                    ContentOperation::SaveSource,
                    reply,
                    result,
                );
            }
            LibraryCommand::CreateSource { input, reply } => {
                let result = service.create_source(input);
                finish_mutation(
                    &mut service,
                    epoch,
                    &events,
                    ContentOperation::CreateSource,
                    reply,
                    result,
                );
            }
            LibraryCommand::CreateFolder { input, reply } => {
                let result = service.create_folder(input);
                finish_mutation(
                    &mut service,
                    epoch,
                    &events,
                    ContentOperation::CreateFolder,
                    reply,
                    result,
                );
            }
            LibraryCommand::MoveSource { input, reply } => {
                let result = service.move_source(input);
                finish_mutation(
                    &mut service,
                    epoch,
                    &events,
                    ContentOperation::MoveSource,
                    reply,
                    result,
                );
            }
            LibraryCommand::DeleteSource { input, reply } => {
                let result = service.delete_source(input);
                finish_mutation(
                    &mut service,
                    epoch,
                    &events,
                    ContentOperation::DeleteSource,
                    reply,
                    result,
                );
            }
            LibraryCommand::DeleteFolder { input, reply } => {
                let result = service.delete_folder(input);
                finish_mutation(
                    &mut service,
                    epoch,
                    &events,
                    ContentOperation::DeleteFolder,
                    reply,
                    result,
                );
            }
            LibraryCommand::ListTrash { reply } => {
                send_reply(reply, service.trash_items());
            }
            LibraryCommand::RestoreTrash { id, reply } => {
                let result = service.restore_trash_item(&id);
                finish_mutation(
                    &mut service,
                    epoch,
                    &events,
                    ContentOperation::RestoreTrash,
                    reply,
                    result,
                );
            }
            LibraryCommand::RestoreSource { input, reply } => {
                let result = service.restore_source(input);
                finish_mutation(
                    &mut service,
                    epoch,
                    &events,
                    ContentOperation::RestoreSource,
                    reply,
                    result,
                );
            }
            LibraryCommand::MutateTask {
                input,
                expected_revision,
                reply,
            } => {
                let result = service.mutate_task_at_revision(input, expected_revision.as_deref());
                finish_mutation(
                    &mut service,
                    epoch,
                    &events,
                    ContentOperation::MutateTask,
                    reply,
                    result,
                );
            }
            LibraryCommand::MoveTask {
                task_id,
                target,
                expected_revision,
                reply,
            } => {
                let result = (|| {
                    if service.refresh_if_changed()?.is_some() {
                        publish_current(&mut service, epoch, &events, ContentOperation::Refresh)?;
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
                        .mutate_task_at_revision(
                            MutateTaskInput {
                                task_id,
                                command: TaskCommand::Move { status, sort_order },
                            },
                            Some(&expected_revision),
                        )
                        .map(Some)
                })();
                if matches!(result, Ok(None)) {
                    send_reply(reply, result);
                } else {
                    finish_mutation(
                        &mut service,
                        epoch,
                        &events,
                        ContentOperation::MutateTask,
                        reply,
                        result,
                    );
                }
            }
            LibraryCommand::CreateTask { input, reply } => {
                let result = service.create_task(input);
                finish_mutation(
                    &mut service,
                    epoch,
                    &events,
                    ContentOperation::CreateTask,
                    reply,
                    result,
                );
            }
            LibraryCommand::DeleteTask { input, reply } => {
                let result = service.delete_task(input);
                finish_mutation(
                    &mut service,
                    epoch,
                    &events,
                    ContentOperation::DeleteTask,
                    reply,
                    result,
                );
            }
            LibraryCommand::RestoreTask { input, reply } => {
                let result = service.restore_task(input);
                finish_mutation(
                    &mut service,
                    epoch,
                    &events,
                    ContentOperation::RestoreTask,
                    reply,
                    result,
                );
            }
            LibraryCommand::UpdatePerson {
                input,
                expected_revision,
                reply,
            } => {
                let result = service.update_person_at_revision(input, expected_revision.as_deref());
                finish_mutation(
                    &mut service,
                    epoch,
                    &events,
                    ContentOperation::UpdatePerson,
                    reply,
                    result,
                );
            }
            LibraryCommand::RefreshExternalChanges { reply } => {
                let result = service.refresh_if_changed();
                match result {
                    Ok(Some(_)) => {
                        let published = publish_current(
                            &mut service,
                            epoch,
                            &events,
                            ContentOperation::Refresh,
                        );
                        if let Err(reason) = &published {
                            let _ = send_status(
                                &events,
                                epoch,
                                RuntimeServiceStatus::failed(ServiceStatusKind::Stale, reason),
                            );
                        }
                        send_optional_reply(reply, published.map(|()| true));
                    }
                    Ok(None) => send_optional_reply(reply, Ok(false)),
                    Err(reason) => {
                        let _ = send_status(
                            &events,
                            epoch,
                            RuntimeServiceStatus::failed(ServiceStatusKind::Stale, &reason),
                        );
                        send_optional_reply(reply, Err(reason));
                    }
                }
            }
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
            generated_at: service.state().generated_at,
        },
    );
}

fn finish_mutation<T>(
    service: &mut CastleService,
    epoch: SessionEpoch,
    events: &SyncSender<RuntimeEvent>,
    operation: ContentOperation,
    reply: Reply<T>,
    result: Result<T>,
) {
    match result.and_then(|value| {
        service.project_library.commit()?;
        Ok(value)
    }) {
        Ok(value) => {
            if let Err(reason) = publish_current(service, epoch, events, operation) {
                let _ = send_status(
                    events,
                    epoch,
                    RuntimeServiceStatus::failed(ServiceStatusKind::Stale, &reason),
                );
            }
            send_reply(reply, Ok(value));
        }
        Err(reason) => send_reply(reply, Err(reason)),
    }
}

fn publish_current(
    service: &mut CastleService,
    epoch: SessionEpoch,
    events: &SyncSender<RuntimeEvent>,
    operation: ContentOperation,
) -> Result<()> {
    let compilation = service.publication_compilation();
    let delta = service.compilation_delta(&compilation)?;
    let snapshot = Arc::new(AppSnapshot::from_service(epoch, service));
    service.acknowledge_current_publication();
    events
        .send(RuntimeEvent::ContentChanged {
            epoch,
            operation,
            delta: Box::new(delta),
            snapshot,
        })
        .map_err(|_| anyhow!("Castle's runtime event receiver was closed."))?;
    Ok(())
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
    let _ = reply.send(result.map_err(|reason| format!("{reason:#}")));
}

fn send_optional_reply<T>(reply: Option<Reply<T>>, result: Result<T>) {
    if let Some(reply) = reply {
        send_reply(reply, result);
    }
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
                | RuntimeEvent::ViewPreferencesChanged { .. } => {}
                RuntimeEvent::ContentChanged { .. } => {
                    panic!("content changed before the library became ready")
                }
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
        assert_eq!(
            snapshot.project_path.as_deref(),
            Some(file.canonicalize()?.as_path())
        );
        let read = session.read_source("hello")?;
        session.save_source(SaveSourceInput {
            note_id: read.note_id,
            source_file: read.source_file,
            expected_revision: read.revision,
            markdown: read.markdown.replace("Before", "After"),
        })?;
        let movie = temp.path().join("clip.mp4");
        fs::write(&movie, vec![42; 1_050_000])?;
        assert_eq!(session.client().add_media(movie)?, "assets/clip.mp4");
        assert!(fs::metadata(snapshot.library_root().join("assets/clip.mp4"))?.len() < 256);
        let copy = temp.path().join("copy.castle");
        session.client().save_project_copy(copy.clone())?;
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
            if let RuntimeEvent::ContentChanged {
                operation: ContentOperation::CreateSource,
                snapshot,
                ..
            } = events.recv_timeout(Duration::from_secs(30)).unwrap()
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
        loop {
            if let RuntimeEvent::ContentChanged {
                operation: ContentOperation::DeleteFolder,
                snapshot,
                ..
            } = events.recv_timeout(Duration::from_secs(30)).unwrap()
            {
                assert!(snapshot.note_by_id(&first.note_id).is_none());
                assert!(snapshot.note_by_id(&second.note_id).is_none());
                break;
            }
        }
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
        loop {
            if let RuntimeEvent::ContentChanged {
                operation: ContentOperation::MoveSource,
                snapshot,
                ..
            } = events.recv_timeout(Duration::from_secs(30)).unwrap()
            {
                let note = snapshot.note_by_id(&moved.note_id).unwrap();
                assert_eq!(note.source_file, "notes/research/renamed.md");
                assert_eq!(note.route, moved.route);
                break;
            }
        }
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
        let capture = client
            .run_creation_action(CastleCreation::CaptureStash("# Trail\n\nA thought.".into()))
            .unwrap();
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
        assert_eq!(
            client
                .read_source(capture.note_id.clone())
                .unwrap()
                .markdown,
            "# Trail\n\nA thought.\n"
        );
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
                assert_eq!(
                    snapshot.note_by_id(&capture.note_id).unwrap().section,
                    "stash"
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
        let first = client.search(&initial, request.clone()).unwrap();
        assert!(first.results.is_empty());
        let initial_insights = client.knowledge_insights(&initial).unwrap();
        assert_eq!(initial_insights.overview.generation, first.generation);
        assert_eq!(
            client.search(&initial, request.clone()).unwrap().generation,
            first.generation
        );

        let created = client
            .create_titled_note("notes".into(), "Cobalt chevron".into())
            .unwrap();
        let updated = loop {
            if let RuntimeEvent::ContentChanged {
                snapshot,
                operation: ContentOperation::CreateSource,
                ..
            } = events.recv_timeout(Duration::from_secs(30)).unwrap()
            {
                break snapshot;
            }
        };
        let insights = client.knowledge_insights(&updated).unwrap();
        assert_eq!(
            insights.overview.notes.total,
            initial_insights.overview.notes.total + 1
        );
        assert!(!insights.semantic_available);
        let response = client.search(&updated, request.clone()).unwrap();
        assert_eq!(insights.overview.generation, response.generation);
        assert_ne!(response.generation, first.generation);
        assert_eq!(response.results[0].note_id, created.note_id);
        assert_eq!(response.results[0].route, "/note/notes/cobalt_chevron");
        assert_eq!(
            updated.fallback_search("cobalt chevron", 1)[0].id,
            created.note_id
        );
        assert!(client.search(&initial, request.clone()).is_err());
        assert!(client.knowledge_insights(&initial).is_err());
        let from_another_session =
            AppSnapshot::new(SessionEpoch::next(), Arc::clone(&updated.compilation));
        assert!(
            client
                .search(&from_another_session, request.clone())
                .is_err()
        );
        session.shutdown();
        assert!(client.search(&updated, request).is_err());
        assert!(client.knowledge_insights(&updated).is_err());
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
                .note_markdown(snapshot.note_indexes_by_id[&welcome.id])
                .unwrap()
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
    fn directory_queries_return_only_direct_children() {
        let cache = tempfile::tempdir().unwrap();
        let repository = repository_root();
        let configuration = castle_core::load_castle_configuration(&repository).unwrap();
        let project_path = cache.path().join("directory-query.castle");
        fs::copy(&configuration.library_path, &project_path).unwrap();
        let service = CastleService::open(ServiceOptions {
            library_root: project_path,
            repository_root: configuration.repository_path,
            cache_root: cache.path().to_owned(),
        })
        .unwrap();
        let snapshot = AppSnapshot::new(SessionEpoch::next(), service.publication_compilation());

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
            Some("notes/field_note_template.md")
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
    fn successful_mutations_publish_authoritative_snapshots_and_deltas() {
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
        assert!(before.note_by_id("notes/runtime_created").is_none());

        session
            .create_source(CreateSourceInput {
                note_id: "notes/runtime_created".into(),
                source_file: "notes/runtime_created.md".into(),
                markdown: "# Runtime Created\n\nWritten through the session actor.\n".into(),
            })
            .unwrap();

        loop {
            match events.recv_timeout(Duration::from_secs(30)).unwrap() {
                RuntimeEvent::ContentChanged {
                    epoch,
                    operation,
                    delta,
                    snapshot,
                } => {
                    assert_eq!(epoch, session.epoch());
                    assert_eq!(operation, ContentOperation::CreateSource);
                    assert!(
                        delta
                            .notes
                            .upserted
                            .iter()
                            .any(|note| note.id == "notes/runtime_created")
                    );
                    assert!(snapshot.note_by_id("notes/runtime_created").is_some());
                    break;
                }
                RuntimeEvent::ServiceStatus { .. }
                | RuntimeEvent::ViewPreferencesChanged { .. } => {}
                RuntimeEvent::LibraryReady { .. } => panic!("received two ready snapshots"),
            }
        }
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
        loop {
            if let RuntimeEvent::ContentChanged {
                operation: ContentOperation::UpdatePerson,
                snapshot,
                ..
            } = events.recv_timeout(Duration::from_secs(10)).unwrap()
            {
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
                break;
            }
        }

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

        loop {
            match events.recv_timeout(Duration::from_secs(30)).unwrap() {
                RuntimeEvent::ContentChanged {
                    operation,
                    snapshot,
                    ..
                } => {
                    assert_eq!(operation, ContentOperation::MutateTask);
                    assert_eq!(
                        snapshot
                            .tasks
                            .iter()
                            .find(|candidate| candidate.id == task.id)
                            .map(|candidate| candidate.status),
                        Some(status)
                    );
                    break;
                }
                RuntimeEvent::ServiceStatus { .. }
                | RuntimeEvent::ViewPreferencesChanged { .. } => {}
                RuntimeEvent::LibraryReady { .. } => panic!("received two ready snapshots"),
            }
        }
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
        let updated = loop {
            if let RuntimeEvent::ContentChanged {
                operation: ContentOperation::MutateTask,
                snapshot,
                ..
            } = events.recv_timeout(Duration::from_secs(10)).unwrap()
            {
                break snapshot;
            }
        };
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
    fn external_markdown_edits_are_debounced_and_published() {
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
        edited.push_str("\n\nUpdated by the filesystem watcher test.\n");
        fs::write(source_path, edited).unwrap();
        session.refresh_external_changes().unwrap();

        loop {
            match events.recv_timeout(Duration::from_secs(30)).unwrap() {
                RuntimeEvent::ContentChanged {
                    epoch,
                    operation,
                    snapshot,
                    ..
                } => {
                    assert_eq!(epoch, session.epoch());
                    assert_eq!(operation, ContentOperation::Refresh);
                    let note_index = snapshot.note_index_by_id(&welcome_id).unwrap();
                    assert!(
                        snapshot
                            .note_markdown(note_index)
                            .unwrap()
                            .contains("Updated by the filesystem watcher test.")
                    );
                    break;
                }
                RuntimeEvent::ServiceStatus { .. }
                | RuntimeEvent::ViewPreferencesChanged { .. } => {}
                RuntimeEvent::LibraryReady { .. } => panic!("received two ready snapshots"),
            }
        }
        session.shutdown();
    }
}
