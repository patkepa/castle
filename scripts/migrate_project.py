#!/usr/bin/env python3.14
"""Convert a closed Castle v1–v4 project to a new v5 file, offline."""

import argparse
from contextlib import closing
import os
from pathlib import Path
import re
import shutil
import sqlite3
import subprocess
import sys
import tempfile

try:
    from compression import zstd
except ImportError:
    sys.exit("Run this script with Python 3.14 or newer with Zstandard support.")


ROOT = Path(__file__).resolve().parents[1]
SCHEMA = ROOT / "crates/castle_project/src"
SYNC_TABLES = ("sync_entry", "sync_change", "sync_conflict", "sync_pin", "sync_deferred")


def pack(source):
    # Match castle_project::storage::encode_text. Existing frames pass through
    # to the v5 reader for bounded decompression and digest verification.
    if isinstance(source, str):
        data = source.encode("utf-8")
        if 512 <= len(data) <= 16 * 1024 * 1024:
            frame = zstd.compress(data, level=3)
            if len(frame) + 64 < len(data):
                return frame
    return source


def snapshot(path):
    stat = path.stat()
    for suffix in ("-wal", "-journal"):
        try:
            if Path(str(path) + suffix).stat().st_size:
                raise ValueError(
                    f"Uncheckpointed journal for {path}. Keep the files together and close Castle cleanly."
                )
        except FileNotFoundError:
            pass
    return stat.st_dev, stat.st_ino, stat.st_size, stat.st_mtime_ns, stat.st_ctime_ns


def check_destination(path):
    for suffix in ("", "-wal", "-journal", "-shm"):
        if os.path.lexists(str(path) + suffix):
            raise FileExistsError(f"Destination or its journal already exists: {path}{suffix}")


def one(db, table, columns):
    rows = db.execute(f"SELECT {columns} FROM old.{table} LIMIT 2").fetchall()
    if len(rows) != 1:
        raise ValueError(f"Expected a single {table} row")
    return rows[0]


def stage(db, source, local_copy):
    # Immutable mode avoids creating even empty SQLite sidecars beside the
    # original. Only use it after checking for uncheckpointed writes.
    db.execute("PRAGMA trusted_schema = OFF")
    db.execute("ATTACH DATABASE ? AS old", (source.as_uri() + "?mode=ro&immutable=1",))
    name, version, uuid, revision = one(db, "project", "format, version, uuid, revision")
    if name != "castle" or not isinstance(uuid, str) or not re.fullmatch("[0-9a-f]{32}", uuid):
        raise ValueError("Invalid Castle project header")
    if not isinstance(revision, int) or revision < 0:
        raise ValueError("Invalid project revision")
    if version not in (1, 2, 3, 4):
        raise ValueError(f"Expected Castle format 1–4, found {version}")
    if db.execute("PRAGMA old.integrity_check").fetchone() != ("ok",):
        raise ValueError("Source database failed its integrity check")

    synced = version in (2, 4)
    tables = {"project", "entry", "piece", "chunk", "cleanup"}
    if synced:
        tables.update(("sync_state", *SYNC_TABLES))
    actual = {
        row[0]
        for row in db.execute(
            "SELECT name FROM old.sqlite_schema WHERE type='table' AND name NOT GLOB 'sqlite_*'"
        )
    }
    if actual != tables:
        raise ValueError("Unexpected tables for this Castle format")

    # Build from the current schema. Never carry old triggers, views or free pages
    # into the new project.
    db.executescript((SCHEMA / "schema.sql").read_text(encoding="utf-8"))
    endpoint, cursor = None, 0
    copy_tables = ["entry", "piece", "chunk"]
    if synced and not local_copy:
        singleton, endpoint, cursor = one(db, "sync_state", "singleton, endpoint, cursor")
        if singleton != 1 or not isinstance(cursor, int) or cursor < 0:
            raise ValueError("Invalid sync state")
        if not isinstance(endpoint, str) or not endpoint.startswith("iroh://"):
            raise ValueError(
                "This host cannot sync with v5. Use --local-copy for a standalone project."
            )
        db.executescript((SCHEMA / "sync.sql").read_text(encoding="utf-8"))
        copy_tables.extend(SYNC_TABLES)

    db.create_function("pack", 1, pack)
    with db:
        db.execute(
            "INSERT INTO project(format,version,uuid,revision,endpoint,cursor) VALUES('castle',5,?,?,?,?)",
            (uuid, revision, endpoint, cursor),
        )
        db.execute("UPDATE cleanup SET pending=?", one(db, "cleanup", "pending"))
        for table in copy_tables:
            # Only interpolate identifiers from the checked-in destination schema.
            fields = [r[1] for r in db.execute(f"PRAGMA main.table_info({table})")]
            values = ["pack(source)" if field == "source" else field for field in fields]
            db.execute(f"INSERT INTO main.{table} SELECT {','.join(values)} FROM old.{table}")
    return version


def migrate(source, destination, castle, local_copy=False):
    source = source.resolve(strict=True)
    if not source.is_file() or any(p.suffix.lower() != ".castle" for p in (source, destination)):
        raise ValueError("Use a .castle file for both source and destination")
    check_destination(destination)
    before = snapshot(source)
    with tempfile.TemporaryDirectory(dir=destination.parent) as tmp:
        staged = Path(tmp) / "staged.castle"
        with closing(sqlite3.connect(staged, uri=True)) as db:
            version = stage(db, source, local_copy)

        # The current CLI validates the intermediate file and rebuilds it with
        # Castle's own writer. Copy mode sees only a local, unlinked database.
        result = Path(tmp) / "verified.castle"
        command = "copy" if local_copy else "compact"
        subprocess.run([castle, "project", command, staged, result], check=True)
        snapshot(result)  # Only publish a self-contained, checkpointed database.
        if snapshot(source) != before:
            raise ValueError("Source changed during migration. Close Castle and retry.")
        check_destination(destination)
        os.link(result, destination)  # Atomic publication without replacing any existing path.
    return version


def default_cli():
    name = "castle.exe" if os.name == "nt" else "castle"
    for profile in ("release", "debug"):
        path = ROOT / "target" / profile / name
        if path.is_file():
            return path
    return shutil.which(name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("destination", type=Path, help="new .castle file")
    parser.add_argument("--castle", default=default_cli(), help="path to the v5 Castle CLI")
    parser.add_argument(
        "--local-copy",
        action="store_true",
        help="new project ID, current files only, no sync history or queue. Requires all attachments locally.",
    )
    args = parser.parse_args()
    if not args.castle:
        parser.error("Build the v5 CLI with 'cargo xtask build cli' or specify --castle.")
    try:
        version = migrate(args.source, args.destination, args.castle, args.local_copy)
    except subprocess.CalledProcessError:
        sys.exit("The Castle CLI could not verify the migration.")
    except (OSError, sqlite3.Error, ValueError) as error:
        sys.exit(f"Migration failed: {error}")
    print(f"Migrated format {version} to 5 at {args.destination}. Original unchanged.")


if __name__ == "__main__":
    main()
