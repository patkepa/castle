use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, OnceLock},
};

use crate::NoteLinkIndex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use castle_contracts::{CatalogNote, KnowledgeBase, LibraryFolder, SectionSummary};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Heading {
    pub depth: usize,
    pub label: String,
    pub id: String,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BacklinkOccurrence {
    pub anchor_id: String,
    pub context: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BacklinkGroup {
    pub source_note_id: String,
    pub occurrences: Vec<BacklinkOccurrence>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OutgoingLinkOccurrence {
    /// Catalog position of the target in this compilation.
    pub target: usize,
    /// The anchor and sentence depend on the rendered Markdown at this
    /// offset, even when inserting another note shifts the target index.
    pub offset: usize,
    pub anchor_id: String,
    pub context: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NoteContent {
    pub id: String,
    pub content: String,
    pub headings: Vec<Heading>,
    pub outgoing_note_ids: Vec<String>,
    pub backlink_note_ids: Vec<String>,
    pub backlinks: Vec<BacklinkGroup>,
    pub related_note_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SearchEntry {
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SearchIndex {
    pub generated_at: String,
    pub entries: Vec<SearchEntry>,
}

#[derive(Debug, Clone)]
pub struct NoteResource {
    pub content_path: String,
    pub content: NoteContent,
}

#[derive(Debug, Clone)]
pub(crate) struct SourceNote {
    pub task_source_revision: Option<String>,
    pub calendar_color: Option<castle_contracts::CalendarEventColor>,
    pub id: String,
    pub section: String,
    pub section_label: String,
    pub relative_path: String,
    pub source_file: String,
    pub route: String,
    pub title: String,
    pub content: String,
    pub excerpt: String,
    pub headings: Vec<Heading>,
    pub tags: Vec<String>,
    pub aliases: Vec<String>,
    pub status: String,
    pub avatar_url: String,
    pub modified_at: String,
    pub word_count: usize,
    pub reading_minutes: usize,
    pub pinned: bool,
    pub outgoing_note_ids: Vec<String>,
    pub outgoing_link_occurrences: Vec<OutgoingLinkOccurrence>,
    pub backlink_note_ids: Vec<String>,
    pub backlinks: Vec<BacklinkGroup>,
    pub related_note_ids: Vec<String>,
    pub content_line_offset: usize,
    pub frontmatter: Value,
    pub search_text: String,
    pub wiki_link_diagnostics: Vec<Value>,
    pub wiki_link_replacement_count: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompilationStats {
    pub note_count: usize,
    pub section_count: usize,
    pub record_count: usize,
    pub task_count: usize,
    pub relationship_node_count: usize,
    pub calendar_event_count: usize,
    #[serde(default)]
    pub wiki_link_replacement_count: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompilationDiagnostics {
    #[serde(default)]
    pub wiki_links: Vec<Value>,
    pub record_warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub route_warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct CastleCompilation {
    pub knowledge_base: KnowledgeBase,
    pub note_resources: Vec<Arc<NoteResource>>,
    pub relationship_graph: Arc<Value>,
    pub search_index: SearchIndex,
    pub library_root: PathBuf,
    pub repository_root: PathBuf,
    pub asset_files: Vec<PathBuf>,
    pub source_files_by_note_id: Arc<BTreeMap<String, String>>,
    pub diagnostics: CompilationDiagnostics,
    pub stats: CompilationStats,
    pub(crate) configuration: crate::CastleConfiguration,
    pub(crate) source_notes: Vec<Arc<SourceNote>>,
    pub(crate) compiled_notes: Vec<Arc<SourceNote>>,
    pub(crate) note_links: Arc<OnceLock<NoteLinkIndex>>,
}

impl CastleCompilation {
    pub fn note_links(&self) -> &NoteLinkIndex {
        self.note_links.get_or_init(|| NoteLinkIndex::new(self))
    }

    pub fn task_source_revision(&self, note_id: &str) -> Option<&str> {
        self.source_notes
            .iter()
            .find(|note| note.id == note_id && note.section == "tasks")?
            .task_source_revision
            .as_deref()
    }
}
