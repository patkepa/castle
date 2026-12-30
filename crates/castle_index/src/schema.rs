pub const INDEX_SCHEMA_VERSION: u32 = 8;

pub const INDEX_SCHEMA: &str = r#"
PRAGMA foreign_keys = ON;

CREATE TABLE index_metadata (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE search_blocks (
  block_id INTEGER PRIMARY KEY,
  documents BLOB NOT NULL,
  markdown BLOB NOT NULL,
  checksum BLOB NOT NULL
);

CREATE TABLE notes (
  note_id TEXT PRIMARY KEY,
  block_id INTEGER NOT NULL REFERENCES search_blocks(block_id),
  record_id TEXT,
  source_file TEXT NOT NULL UNIQUE,
  route TEXT NOT NULL,
  title TEXT NOT NULL,
  excerpt TEXT NOT NULL,
  source_revision TEXT NOT NULL,
  projection_digest TEXT NOT NULL,
  source_line_offset INTEGER NOT NULL,
  word_count INTEGER NOT NULL,
  reading_minutes INTEGER NOT NULL,
  chunk_count INTEGER NOT NULL
);

CREATE INDEX notes_block ON notes(block_id);

CREATE TABLE note_links (
  source_note_id TEXT NOT NULL REFERENCES notes(note_id) ON DELETE CASCADE,
  target_note_id TEXT NOT NULL REFERENCES notes(note_id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('outgoing', 'related')),
  source_line INTEGER,
  PRIMARY KEY (source_note_id, target_note_id, kind)
);
CREATE INDEX note_links_target ON note_links(target_note_id, kind);

CREATE TABLE domain_entities (
  kind TEXT NOT NULL,
  entity_id TEXT NOT NULL,
  note_id TEXT,
  ordinal INTEGER NOT NULL,
  status TEXT NOT NULL,
  entity_date TEXT NOT NULL,
  payload_json TEXT NOT NULL,
  PRIMARY KEY (kind, entity_id)
);
CREATE INDEX domain_entities_note ON domain_entities(note_id);
CREATE INDEX domain_entities_order ON domain_entities(kind, ordinal);
CREATE INDEX domain_entities_status ON domain_entities(kind, status);
CREATE INDEX domain_entities_date ON domain_entities(kind, entity_date);

CREATE TABLE domain_entity_people (
  kind TEXT NOT NULL,
  entity_id TEXT NOT NULL,
  person_note_id TEXT NOT NULL,
  PRIMARY KEY (kind, entity_id, person_note_id),
  FOREIGN KEY (kind, entity_id) REFERENCES domain_entities(kind, entity_id) ON DELETE CASCADE
);
CREATE INDEX domain_entity_people_person ON domain_entity_people(person_note_id, kind);

CREATE TABLE note_entity_references (
  note_id TEXT NOT NULL REFERENCES notes(note_id) ON DELETE CASCADE,
  reference_kind TEXT NOT NULL CHECK (reference_kind = 'person'),
  reference_id TEXT NOT NULL,
  PRIMARY KEY (note_id, reference_kind, reference_id)
);
CREATE INDEX note_entity_references_lookup
  ON note_entity_references(reference_kind, reference_id, note_id);

CREATE TABLE domain_documents (
  kind TEXT PRIMARY KEY,
  payload_json TEXT NOT NULL
);
"#;
