mod blocks;
mod chunking;
mod publisher;
mod queries;
mod schema;
mod tools;

pub use chunking::{CHUNKING_VERSION, KnowledgeChunk, chunk_note};
pub use publisher::{
    CurrentIndexManifest, IndexPublisher, IndexPublisherOptions, IndexStatus, PublishResult,
    ResolvedIndex, create_library_key,
};
pub use queries::{
    CountBucket, EntityAnalytics, EntityKind, EntityQuery, KnowledgeIndex, KnowledgeOverview,
    MAXIMUM_SEARCH_RESULTS, NoteAnalytics, NoteContext, NoteContextRequest, RelatedNotesRequest,
    SearchFilters, SearchRequest, SearchResponse, SearchResult, SearchScope,
    StructuredQueryResponse, TursoKnowledgeIndex,
};
pub use tools::{CastleToolService, ToolServerMetadata};
