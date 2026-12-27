CREATE TABLE IF NOT EXISTS device_name(device TEXT PRIMARY KEY,name TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS device(id TEXT PRIMARY KEY,account TEXT NOT NULL,label TEXT NOT NULL,credential TEXT UNIQUE NOT NULL);
CREATE TABLE IF NOT EXISTS project(id TEXT PRIMARY KEY,name TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS member(project TEXT NOT NULL,account TEXT NOT NULL,role TEXT NOT NULL,PRIMARY KEY(project,account));
CREATE TABLE IF NOT EXISTS invitation(ticket TEXT PRIMARY KEY,project TEXT NOT NULL,role TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS revision(cursor INTEGER PRIMARY KEY,project TEXT NOT NULL,operation TEXT NOT NULL,identity TEXT NOT NULL,change TEXT NOT NULL,result TEXT NOT NULL,conflict INTEGER NOT NULL,author TEXT NOT NULL,accepted_ns INTEGER NOT NULL,UNIQUE(project,operation));
CREATE INDEX IF NOT EXISTS revision_identity ON revision(project,identity,cursor);
CREATE INDEX IF NOT EXISTS revision_feed ON revision(project,cursor);
CREATE TABLE IF NOT EXISTS head(project TEXT NOT NULL,identity TEXT NOT NULL,path TEXT,path_key TEXT,operation TEXT NOT NULL,PRIMARY KEY(project,identity),UNIQUE(project,path_key));
CREATE TABLE IF NOT EXISTS blob(project TEXT NOT NULL,digest TEXT NOT NULL,data BLOB NOT NULL,PRIMARY KEY(project,digest));
CREATE TABLE IF NOT EXISTS conflict(project TEXT NOT NULL,operation TEXT NOT NULL,identity TEXT NOT NULL,PRIMARY KEY(project,operation));
CREATE TABLE IF NOT EXISTS pairing(
    id TEXT PRIMARY KEY,
    issuer TEXT UNIQUE NOT NULL,
    expires INTEGER NOT NULL,
    credential TEXT,
    label TEXT,
    code TEXT
);
CREATE TABLE IF NOT EXISTS pairing_project(
    id TEXT PRIMARY KEY,
    project TEXT NOT NULL,
    expires INTEGER NOT NULL,
    device TEXT
);
