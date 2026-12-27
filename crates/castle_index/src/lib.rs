mod chunking;
mod probe;
mod publisher;
mod queries;
mod schema;
mod tools;

pub use chunking::{CHUNKING_VERSION, KnowledgeChunk, chunk_note};
pub use probe::{
    TURSO_PINNED_VERSION, TursoCapabilityReport, run_capability_probe, verify_database_integrity,
};
pub use publisher::{
    CurrentIndexManifest, IndexPublisher, IndexPublisherOptions, IndexStatus, PublishResult,
    ResolvedIndex, create_library_key,
};
pub use queries::{
    CountBucket, EntityAnalytics, EntityKind, EntityQuery, KnowledgeIndex, KnowledgeOverview,
    NoteAnalytics, NoteContext, NoteContextRequest, RelatedNotesRequest, SearchFilters,
    SearchRequest, SearchResponse, SearchResult, StructuredQueryResponse, TursoKnowledgeIndex,
};
pub use tools::{CastleToolService, ToolServerMetadata};
