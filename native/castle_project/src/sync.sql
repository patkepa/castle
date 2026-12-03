CREATE TABLE sync_state (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    endpoint TEXT NOT NULL,
    cursor INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE sync_entry (
    path TEXT PRIMARY KEY,
    identity TEXT NOT NULL UNIQUE,
    head TEXT NOT NULL
);
CREATE TABLE sync_change (
    sequence INTEGER PRIMARY KEY,
    operation TEXT NOT NULL UNIQUE,
    identity TEXT NOT NULL,
    parent TEXT,
    parent_pending INTEGER NOT NULL DEFAULT 0,
    stash_date TEXT,
    path TEXT NOT NULL,
    kind TEXT NOT NULL,
    size INTEGER NOT NULL,
    digest TEXT,
    source TEXT
);
CREATE INDEX sync_change_payload ON sync_change(digest);
CREATE TABLE sync_conflict(operation TEXT PRIMARY KEY, revision TEXT NOT NULL,task TEXT);
CREATE TABLE sync_pin(identity TEXT PRIMARY KEY);
CREATE TABLE sync_deferred(identity TEXT PRIMARY KEY, cursor INTEGER NOT NULL, revision TEXT NOT NULL);
