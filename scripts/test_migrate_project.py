"""Integration tests for the standalone converter, using the current Castle CLI."""

from compression import zstd
from contextlib import closing
import hashlib
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import unittest

import migrate_project as migration


CLI = os.environ.get("CASTLE_CLI") or migration.default_cli()
PROJECT_ID = "a" * 32
HOST = "iroh://58" + "66" * 31
TEXT = "# Test\n\nŁódź and Zürich\n" * 512
ATTACHMENT = bytes(range(256)) * 4


def digest(data):
    return hashlib.sha256(data).hexdigest()


def fixture(path, version, endpoint=HOST):
    # The original header and sync_state are deliberately different from v5.
    with closing(sqlite3.connect(path)) as db, db:
        db.executescript(
            """
            CREATE TABLE project(format, version, uuid, revision);
            CREATE TABLE entry(path, kind, modified_ns, size, digest, source);
            CREATE TABLE piece(payload, ordinal, digest);
            CREATE TABLE chunk(digest, bytes);
            CREATE TABLE cleanup(pending);
            INSERT INTO cleanup VALUES (0);
        """
        )
        if version in (2, 4):
            db.executescript((migration.SCHEMA / "sync.sql").read_text(encoding="utf-8"))
            db.execute("CREATE TABLE sync_state(singleton, endpoint, cursor)")
            db.execute("INSERT INTO sync_state VALUES(1, ?, 42)", (endpoint,))
            db.execute("INSERT INTO sync_entry VALUES('a.md', 'identity', 'head')")
            db.execute("INSERT INTO sync_pin VALUES('identity')")
            db.execute("INSERT INTO sync_conflict VALUES('head', '{}', 'task')")
            db.execute("INSERT INTO sync_deferred VALUES('other', 40, '{}')")
            db.execute(
                "INSERT INTO sync_change VALUES(7,'head','identity','prev',1,'a.md','text',?,?,?)",
                (len(TEXT.encode()), digest(TEXT.encode()), TEXT),
            )
        db.execute("INSERT INTO project VALUES('castle', ?, ?, 123)", (version, PROJECT_ID))
        text = zstd.compress(TEXT.encode()) if version in (3, 4) else TEXT
        db.execute(
            "INSERT INTO entry VALUES('a.md','text',999,?,?,?)",
            (len(TEXT.encode()), digest(TEXT.encode()), text),
        )
        sha = digest(ATTACHMENT)
        db.execute(
            "INSERT INTO entry VALUES('photo.png','binary',8,?,?,NULL)", (len(ATTACHMENT), sha)
        )
        db.execute("INSERT INTO piece VALUES(?,0,?)", (sha, sha))
        db.execute("INSERT INTO chunk VALUES(?,?)", (sha, ATTACHMENT))


class MigrationTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.source = self.root / "Old #1 Ż.castle"
        self.dest = self.root / "Migrated.castle"
        if not CLI:
            self.fail("Build the v5 Castle CLI or set CASTLE_CLI to its path")

    def convert(self, *options, succeeds=True):
        before = {p: p.read_bytes() for p in self.root.iterdir()}
        run = subprocess.run(
            [sys.executable, migration.__file__, "--castle", CLI, self.source, self.dest, *options],
            text=True,
            capture_output=True,
        )
        if succeeds:
            self.assertEqual(run.returncode, 0, run.stderr)
            self.assertTrue(self.dest.is_file())
        else:
            self.assertNotEqual(run.returncode, 0)
        files = {
            p: p.read_bytes() for p in self.root.iterdir() if not (succeeds and p == self.dest)
        }
        self.assertEqual(files, before)
        return run.stderr

    def test_preserves_project_and_sync_rows_and_compresses_pending_text(self):
        for version in (1, 2, 3, 4):
            with self.subTest(version=version):
                self.source = self.root / f"Old #{version} Ż.castle"
                self.dest = self.root / f"Migrated-{version}.castle"
                fixture(self.source, version)
                self.convert()
                synced = version in (2, 4)
                with closing(sqlite3.connect(self.dest)) as db:
                    self.assertEqual(db.execute("PRAGMA integrity_check").fetchone(), ("ok",))
                    header = db.execute("SELECT * FROM project").fetchone()
                    self.assertEqual(
                        header,
                        (
                            "castle",
                            5,
                            PROJECT_ID,
                            123,
                            HOST if synced else None,
                            42 if synced else 0,
                        ),
                    )
                    self.assertEqual(
                        db.execute("SELECT bytes FROM chunk").fetchone(), (ATTACHMENT,)
                    )
                    modified, frame = db.execute(
                        "SELECT modified_ns, source FROM entry WHERE kind='text'"
                    ).fetchone()
                    self.assertEqual(modified, 999)
                    self.assertEqual(zstd.decompress(frame), TEXT.encode())
                    if synced:
                        row = db.execute(
                            "SELECT sequence, parent, parent_pending, source FROM sync_change"
                        ).fetchone()
                        self.assertEqual(row[:3], (7, "prev", 1))
                        self.assertEqual(zstd.decompress(row[3]), TEXT.encode())
                        for table in ("sync_entry", "sync_pin", "sync_conflict", "sync_deferred"):
                            self.assertEqual(
                                db.execute(f"SELECT count(*) FROM {table}").fetchone(), (1,)
                            )
                        self.assertIsNone(
                            db.execute(
                                "SELECT 1 FROM sqlite_schema WHERE name='sync_state'"
                            ).fetchone()
                        )

    def test_web_host_requires_explicit_independent_copy(self):
        fixture(self.source, 2, "https://example.com")
        self.assertIn("--local-copy", self.convert(succeeds=False))
        self.convert("--local-copy")
        with closing(sqlite3.connect(self.dest)) as db:
            uuid, endpoint, cursor = db.execute(
                "SELECT uuid,endpoint,cursor FROM project"
            ).fetchone()
            self.assertNotEqual(uuid, PROJECT_ID)
            self.assertEqual((endpoint, cursor), (None, 0))
            self.assertIsNone(
                db.execute("SELECT 1 FROM sqlite_schema WHERE name LIKE 'sync_%'").fetchone()
            )

    def test_remote_pieces_survive_but_cannot_be_published_as_a_local_copy(self):
        fixture(self.source, 4)
        with closing(sqlite3.connect(self.source)) as db, db:
            db.execute("DELETE FROM chunk")
        self.convert("--local-copy", succeeds=False)
        self.convert()
        with closing(sqlite3.connect(self.dest)) as db:
            self.assertEqual(
                db.execute("SELECT digest FROM piece").fetchone(), (digest(ATTACHMENT),)
            )
            self.assertIsNone(db.execute("SELECT 1 FROM chunk").fetchone())

    def test_refuses_uncheckpointed_source_and_existing_destination(self):
        fixture(self.source, 1)
        wal = Path(str(self.source) + "-wal")
        wal.write_bytes(b"pending")
        self.assertIn("journal", self.convert(succeeds=False))
        wal.write_bytes(b"")
        self.dest.write_bytes(b"existing project")
        self.assertIn("already exists", self.convert(succeeds=False))

    def test_rejects_bad_digests_and_unsupported_formats(self):
        fixture(self.source, 1)
        with closing(sqlite3.connect(self.source)) as db, db:
            db.execute("UPDATE entry SET digest='bad' WHERE kind='text'")
        self.assertIn("Corrupt project text", self.convert(succeeds=False))
        for version in (5, 999):
            with closing(sqlite3.connect(self.source)) as db, db:
                db.execute("UPDATE project SET version=?", (version,))
            self.assertIn(f"found {version}", self.convert(succeeds=False))


if __name__ == "__main__":
    unittest.main()
