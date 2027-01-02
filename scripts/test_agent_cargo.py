import fcntl
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import agent_cargo as agent


class AgentCargoTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def test_third_build_waits_until_either_slot_is_free(self):
        with agent.build_slot(self.root) as first, agent.build_slot(self.root) as second:
            self.assertNotEqual(first.name, second.name)

            def release(_):
                self.assertFalse(second.closed)
                second.close()

            with patch.object(agent.time, "sleep", side_effect=release) as wait:
                with agent.build_slot(self.root) as third:
                    self.assertEqual(third.name, second.name)
                wait.assert_called_once()

    def test_runner_forwards_arguments_settings_and_exit_status(self):
        (self.root / "Cargo.toml").touch()
        fake = self.root / "cargo"
        fake.write_text(
            '#!/bin/sh\nprintf "%s\\n" "$CARGO_BUILD_JOBS" "$RUST_TEST_THREADS" "$@"\nexit 42\n'
        )
        fake.chmod(0o755)
        args = ["test", "--locked", "-p", "castle-core", "--", "a filter"]
        env = dict(
            os.environ,
            PATH=str(self.root),
            CARGO_BUILD_JOBS="2",
            RUST_TEST_THREADS="3",
            TMPDIR=str(self.root),
            CARGO_TARGET_DIR="custom",
        )
        result = subprocess.run(
            [sys.executable, agent.__file__, *args],
            cwd=self.root,
            env=env,
            capture_output=True,
            text=True,
            timeout=10,
        )
        self.assertEqual(result.returncode, 42, result.stderr)
        self.assertEqual(result.stdout.splitlines(), ["2", "3", *args])
        self.assertFalse((self.root / "target").exists())


@unittest.skipIf(sys.version_info < (3, 11), "seeding requires tomllib")
class SeedTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.source = Path(temp.name) / "main"
        self.root = Path(temp.name) / "linked checkout"
        for root in (self.source, self.root):
            (root / "target").mkdir(parents=True)
            (root / "rust-toolchain.toml").write_text('[toolchain]\nchannel = "1.100.1"')
            (root / "Cargo.lock").write_text(
                '[[package]]\nname="dep"\nsource="registry+index"\n'
                '[[package]]\nname="local"\n'
                '[[package]]\nname="both"\nsource="registry+index"\n'
                '[[package]]\nname="both"\n'
            )
        self.original = self.source / "target/debug"
        self.debug = self.root / "target/debug"
        for name in ("dep", "local", "both", "old"):
            directory = self.original / "build" / name
            directory.mkdir(parents=True)
            (directory / "artifact").write_text("original")
        (self.original / ".cargo-build-lock").touch()
        (self.original.parent / "CACHEDIR.TAG").write_text("tag")
        (self.original / "xtask").touch()
        (self.original / "incremental").mkdir()

    def seed(self):
        def clone(source, dest, flags):
            shutil.copy2(source, dest)
            return 0

        return agent.seed_dependencies(self.root, self.source, clone)

    def test_reuses_only_registry_packages_and_preserves_a_warm_checkout(self):
        self.debug.parent.rmdir()
        self.assertEqual(self.seed(), 1)
        self.assertEqual((self.debug.parent / "CACHEDIR.TAG").read_text(), "tag")
        self.assertEqual(list(self.debug.iterdir()), [self.debug / "build"])
        self.assertEqual(list((self.debug / "build").iterdir()), [self.debug / "build/dep"])
        output = self.debug / "build/dep/artifact"
        output.write_text("changed")
        self.assertEqual(self.seed(), 0)
        self.assertEqual(output.read_text(), "changed")
        self.assertEqual((self.original / "build/dep/artifact").read_text(), "original")

    def test_skips_busy_or_incompatible_sources(self):
        with (self.original / ".cargo-build-lock").open("a") as guard:
            fcntl.flock(guard, fcntl.LOCK_EX)
            with self.assertRaises(BlockingIOError):
                self.seed()
        toolchain = self.root / "rust-toolchain.toml"
        toolchain.write_text('[toolchain]\nchannel = "1.101.0"')
        self.assertEqual(self.seed(), 0)
        shutil.copy2(self.source / "rust-toolchain.toml", toolchain)
        (self.root / "Cargo.lock").write_text("different")
        self.assertEqual(self.seed(), 0)
        self.assertFalse(self.debug.exists())

    def test_existing_target_directory_is_never_marked_as_disposable(self):
        review = self.root / "target/review.txt"
        review.write_text("review")
        self.assertEqual(self.seed(), 1)
        self.assertFalse((review.parent / "CACHEDIR.TAG").exists())
        self.assertEqual(review.read_text(), "review")

    def test_failed_or_unsafe_clones_publish_nothing(self):
        with self.assertRaises(OSError):
            agent.seed_dependencies(self.root, self.source, lambda *_: -1)
        (self.original / "build/dep/link").symlink_to(self.original / "xtask")
        with self.assertRaises(OSError):
            self.seed()
        self.assertEqual(list((self.root / "target").iterdir()), [])


if __name__ == "__main__":
    unittest.main()
