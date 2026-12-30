CREATE TABLE project (
    format TEXT PRIMARY KEY CHECK(format = 'castle'),
    version INTEGER NOT NULL,
    uuid TEXT NOT NULL,
    revision INTEGER NOT NULL,
    endpoint TEXT,
    cursor INTEGER NOT NULL DEFAULT 0
);
-- Text is UTF-8 (TEXT) or one Zstandard frame (BLOB). Size and digest
-- always describe the original UTF-8 bytes.
CREATE TABLE entry (
    path TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK(kind IN ('directory','text','binary')),
    modified_ns INTEGER NOT NULL,
    size INTEGER NOT NULL CHECK(size >= 0),
    digest TEXT,
    source TEXT
);
CREATE TABLE chunk (digest TEXT PRIMARY KEY, bytes BLOB NOT NULL);
CREATE TABLE piece (
    payload TEXT NOT NULL,
    ordinal INTEGER NOT NULL,
    digest TEXT NOT NULL,
    PRIMARY KEY(payload, ordinal)
);

CREATE INDEX entry_payload ON entry(digest);
CREATE INDEX piece_chunk ON piece(digest);
CREATE TABLE cleanup (pending INTEGER NOT NULL);
INSERT INTO cleanup VALUES (0);
