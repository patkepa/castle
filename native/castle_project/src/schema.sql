CREATE TABLE project (
    format TEXT PRIMARY KEY CHECK(format = 'castle'),
    version INTEGER NOT NULL,
    uuid TEXT NOT NULL,
    revision INTEGER NOT NULL
);
INSERT INTO project VALUES ('castle', 1, lower(hex(randomblob(16))), 0);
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

CREATE TABLE stash_date (path TEXT PRIMARY KEY, created_at TEXT NOT NULL);
CREATE INDEX entry_payload ON entry(digest);
CREATE INDEX piece_chunk ON piece(digest);
CREATE TABLE cleanup (pending INTEGER NOT NULL);
INSERT INTO cleanup VALUES (0);
