mod calendar;
mod calendar_mutations;
mod canvas;
mod canvas_media;
mod castle_actions;
mod compiler;
mod configuration;
mod drawings;
mod frontmatter;
mod index_projection;
mod library_creation;
mod markdown_math;
mod migrations;
mod model;
mod normalization;
mod note_document;
mod note_links;
mod properties;
mod records;
mod references;
mod relationships;
mod service;
mod sheets;
mod sidebar;
mod snapshot;
mod source_storage;
mod structured_mutations;
mod tasks;
mod wiki_links;

pub use calendar_mutations::{CalendarEventEdit, CalendarEventFields};
pub use canvas::{
    CanvasDocument, CanvasEdge, CanvasElement, CanvasLibrary, CanvasNode, CanvasNodeKind,
    JsonCanvas, ManagedCanvas, canvas_address, canvas_title_file_name,
};
pub use canvas_media::{CanvasMediaKind, import_canvas_media, resolve_canvas_media};
pub use castle_actions::{CastleCreation, CastleCreationResult};
pub use compiler::{
    CompileOptions, NO_EXCERPT, TitleSource, compile_changed_sources, compile_library,
    compile_source_overrides, import_project, is_custom_collection, is_library_section,
};
pub use configuration::{CastleConfiguration, load_castle_configuration};
pub use drawings::{DrawingChange, DrawingFile, DrawingPage};
pub use index_projection::{
    INDEX_PROJECTION_SCHEMA_VERSION, IndexDomainData, IndexEntity, IndexEntityKind, IndexLink,
    IndexLinkKind, IndexNote, IndexProjection, ProjectionCache, build_index_projection,
    normalize_search_text,
};
pub use library_creation::folder_label;
pub use markdown_math::parse_markdown_ast;
pub use migrations::{
    CURRENT_RECORD_SCHEMA_VERSION, MigrationChange, MigrationDiagnostic, MigrationOptions,
    MigrationOutcome, MigrationPlan, MigrationSeverity, apply_record_migrations,
    plan_record_migrations,
};
pub use model::{
    BacklinkGroup, BacklinkOccurrence, CastleCompilation, CompilationStats, Heading, NoteContent,
};
pub use normalization::{github_slug, locale_compare};
pub use note_document::{
    ATOM, Alignment, Atom, Block, BlockId, BlockKind, Container, Content, EditorState, Mark,
    MarkKind, Marker, NoteDocument, Position, Selection, Table, TableRow, Text, Unit,
};
pub use note_links::{NoteLinkIndex, ResolvedNoteLink};
pub use properties::{Property, PropertyValue, read_properties, set_property};
pub use records::NoteForm;
pub use service::{
    CastleService, CompilationDelta, CreateFolderInput, CreateFolderResult, CreateSourceInput,
    DeleteFolderInput, DeleteFolderResult, DeleteSourceInput, DeleteSourceResult, MoveSourceInput,
    MoveSourceResult, RestoreSourceInput, SaveSourceInput, SaveSourceResult, ServiceOptions,
    ServiceState, SourceDocument, TrashItem,
};
pub use snapshot::{
    SnapshotDelta, SnapshotOptions, write_incremental_note_resources, write_incremental_snapshot,
    write_snapshot,
};
pub use source_storage::{SourceConflict, source_revision};

pub use structured_mutations::{read_person_fields, update_person_coordinates};

pub use sheets::{
    CalculationError, MAX_PREVIEW_COLUMNS, MAX_PREVIEW_ROWS, ManagedSheet, SheetCell,
    SheetCellKind, SheetLibrary, Spreadsheet, SpreadsheetDocument, SpreadsheetWorkbook,
    spreadsheet_column_label,
};
