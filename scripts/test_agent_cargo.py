from contextlib import redirect_stdout
import fcntl
import io
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import agent_cargo as agent
import build_queue as queue
import cargo_cache as cache
import cargo_doctor as doctor


class AgentCargoTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()

    def test_third_build_waits_until_either_slot_is_free(self):
        with queue.build_slot(self.root) as first, queue.build_slot(self.root) as second:
            self.assertNotEqual(first.name, second.name)

            def release(_):
                self.assertFalse(second.closed)
                second.close()

            with patch.object(queue.time, "sleep", side_effect=release) as wait:
                with queue.build_slot(self.root) as third:
                    self.assertEqual(third.name, second.name)
                wait.assert_called_once()

    def test_concurrent_builds_share_tokens_and_the_last_exit_resets_the_pool(self):
        with queue.jobserver(self.root, 8) as (read, write):
            os.set_blocking(read, False)
            self.assertEqual(os.read(read, 100), b"+" * 6)
            with queue.jobserver(self.root, 8) as (other, _):
                os.set_blocking(other, False)
                with self.assertRaises(BlockingIOError):
                    os.read(other, 1)
                os.write(write, b"+")
                self.assertEqual(os.read(other, 1), b"+")
        # Simulate an interrupted build which did not return its tokens.
        with queue.jobserver(self.root, 8) as (read, _):
            os.set_blocking(read, False)
            self.assertEqual(os.read(read, 100), b"+" * 6)

    def test_respects_job_overrides_and_inherited_jobservers(self):
        for args, env in [
            (["-j2"], {}),
            (["--jobs=2"], {}),
            ([], {"MAKEFLAGS": "--jobserver-auth=8,9"}),
        ]:
            with patch.dict(os.environ, env, clear=True), patch.object(subprocess, "call") as call:
                queue.run_cargo(self.root, "build", args)
                passed = call.call_args.kwargs
                self.assertNotIn("CARGO_MAKEFLAGS", passed["env"])
                self.assertNotIn("CARGO_BUILD_JOBS", passed["env"])
                self.assertEqual(passed["close_fds"], not env)

    def test_doctor_ignores_stale_status_and_reports_a_busy_profile_without_waiting(self):
        (self.root / "agent-old").write_text('[123, "running", "test", "stale"]')
        debug = self.root / "target/debug"
        debug.mkdir(parents=True)
        review = self.root / "target/review.txt"
        review.write_text("keep")
        output = io.StringIO()
        with queue.admission(self.root, self.root, "check"), (debug / ".cargo-build-lock").open(
            "a"
        ) as guard:
            fcntl.flock(guard, fcntl.LOCK_EX)
            with redirect_stdout(output):
                doctor.report(self.root, self.root, [])
        self.assertIn("1 running", output.getvalue())
        self.assertIn("cargo check", output.getvalue())
        self.assertIn("debug  busy", output.getvalue())
        self.assertIn("--dry-run", output.getvalue())
        self.assertNotIn("stale", output.getvalue())
        self.assertEqual(list(queue.active_agents(self.root)), [])
        self.assertEqual(review.read_text(), "keep")

    def test_helper_registers_only_a_successful_opted_in_checkout(self):
        (self.root / "Cargo.toml").touch()
        fake = self.root / "cargo"
        fake.write_text('#!/bin/sh\nexit "$CODE"\n')
        fake.chmod(0o755)
        env = dict(os.environ, PATH=str(self.root), TMPDIR=str(self.root), CARGO_BUILD_JOBS="2")
        locks = self.root / f"castle-cargo-{os.getuid()}"
        marker = cache.checkout_lock(locks, self.root)
        for args, code in [(["--no-seed"], 0), ([], 1), ([], 0)]:
            result = subprocess.run(
                [sys.executable, agent.__file__, *args, "check"],
                cwd=self.root,
                env=dict(env, CODE=str(code)),
                capture_output=True,
                timeout=10,
            )
            self.assertEqual(result.returncode, code, result.stderr)
            self.assertEqual(marker.read_bytes(), b"" if code or args else os.fsencode(self.root))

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
        self.source = Path(temp.name).resolve() / "main"
        self.root = Path(temp.name).resolve() / "linked checkout"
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

    @staticmethod
    def clone(source, dest, flags):
        shutil.copy2(source, dest)
        return 0

    def seed(self):
        return cache.seed_dependencies(self.root, self.source, Path("debug"), self.clone)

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
        (self.root / "Cargo.lock").write_text('[[package]]\nname="other"\nsource="registry+index"')
        self.assertEqual(self.seed(), 0)
        self.assertFalse(self.debug.exists())

    def test_local_crate_changes_keep_the_dependency_cache_compatible(self):
        with (self.root / "Cargo.lock").open("a") as lock:
            lock.write('[[package]]\nname="castle-app-model"\n')
        self.assertEqual(self.seed(), 1)

    def test_busy_main_falls_back_only_to_a_known_linked_checkout(self):
        other = self.root.parent / "other checkout"
        unknown = self.root.parent / "unknown"
        for tree in (other, unknown):
            shutil.copytree(self.source, tree)
            (tree / "target/debug/build/dep/artifact").write_text(tree.name)
        locks = self.root.parent
        cache.checkout_lock(locks, other).write_bytes(os.fsencode(other))
        listing = b"".join(
            b"worktree " + os.fsencode(tree) + b"\0HEAD somehash\0\0"
            for tree in [self.source, unknown, other]
        )

        with patch.object(subprocess, "check_output", return_value=listing), patch.object(
            sys, "platform", "darwin"
        ), patch.object(cache.ctypes, "CDLL") as library, patch.dict(os.environ, clear=True):
            library.return_value.clonefile.side_effect = self.clone
            self.assertEqual(list(cache.sources(locks)), [self.source, other])
            with (self.original / ".cargo-build-lock").open("a") as guard:
                fcntl.flock(guard, fcntl.LOCK_EX)
                cache.warm_start(self.root, self.source, [], locks)
                self.assertFalse(self.debug.exists())
                cache.warm_start(self.root, None, [], locks)
        self.assertEqual((self.debug / "build/dep/artifact").read_text(), other.name)

    def test_ios_profiles_are_seeded_separately_and_preserve_host_outputs(self):
        self.debug.mkdir()
        (self.debug / "host").touch()
        for triple, profile in zip(cache.IOS_TARGETS, ("release", "debug")):
            relative = Path(triple) / profile
            source = self.source / "target" / relative
            shutil.copytree(self.original, source)
            (source.parent / "CACHEDIR.TAG").write_text("platform tag")
            (source / "build/dep/artifact").write_text(triple)
            args = ["--target-dir", str(self.root / "target"), "--target=" + triple]
            if profile == "release":
                args.append("--release")
            with patch.dict(os.environ, clear=True):
                self.assertEqual(
                    cache.profiles(self.root, [*args, "--", "--release"]), [Path(profile), relative]
                )
            count = cache.seed_dependencies(
                self.root,
                self.source,
                relative,
                self.clone,
            )
            self.assertEqual(count, 1)
            dest = self.root / "target" / relative
            self.assertEqual((dest.parent / "CACHEDIR.TAG").read_text(), "platform tag")
            self.assertEqual((dest / "build/dep/artifact").read_text(), triple)
            self.assertFalse((dest / "build/local").exists())
        self.assertTrue((self.debug / "host").exists())

    def test_skips_custom_profiles_and_target_directories(self):
        with patch.dict(os.environ, clear=True):
            for args in [
                ["--target", "wasm32-unknown-unknown"],
                ["--target-dir=custom"],
                ["--profile", "custom"],
                ["--config=local.toml"],
                ["--manifest-path", "elsewhere/Cargo.toml"],
            ]:
                self.assertEqual(cache.profiles(self.root, args), [])
            os.environ["CARGO_BUILD_BUILD_DIR"] = "custom"
            self.assertEqual(cache.profiles(self.root, []), [])

    def test_existing_target_directory_is_never_marked_as_disposable(self):
        review = self.root / "target/review.txt"
        review.write_text("review")
        self.assertEqual(self.seed(), 1)
        self.assertFalse((review.parent / "CACHEDIR.TAG").exists())
        self.assertEqual(review.read_text(), "review")

    def test_failed_or_unsafe_clones_publish_nothing(self):
        with self.assertRaises(OSError):
            cache.seed_dependencies(self.root, self.source, Path("debug"), lambda *_: -1)
        (self.original / "build/dep/link").symlink_to(self.original / "xtask")
        with self.assertRaises(OSError):
            self.seed()
        self.assertEqual(list((self.root / "target").iterdir()), [])


if __name__ == "__main__":
    unittest.main()
