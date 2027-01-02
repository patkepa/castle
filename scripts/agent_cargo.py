#!/usr/bin/env python3
"""Coordinate Cargo checks, tests and builds across Castle worktrees."""

import argparse
import ctypes
import fcntl
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


SLOTS = 2
XTASK_COMMANDS = {"build", "check", "check-gpui", "test", "lint"}


def build_slot(directory):
    """Wait for either build slot. Closing the file releases the lock."""
    waiting = False
    while True:
        for index in range(SLOTS):
            slot = (directory / str(index)).open("a")
            try:
                fcntl.flock(slot, fcntl.LOCK_EX | fcntl.LOCK_NB)
                return slot
            except BlockingIOError:
                slot.close()
        if not waiting:
            print("Waiting for another Castle build to finish…", file=sys.stderr)
            waiting = True
        time.sleep(0.25)


def clone_tree(source, destination, clonefile):
    # cp -c can silently fall back to copying many GiB on unsupported volumes.
    # Only clone regular files. Never follow or reproduce links into another tree.
    destination.mkdir()
    with os.scandir(source) as entries:
        for entry in entries:
            path = destination / entry.name
            if entry.is_dir(follow_symlinks=False):
                clone_tree(entry.path, path, clonefile)
            elif not entry.is_file(follow_symlinks=False):
                raise OSError(f"unexpected file in {source}")
            elif clonefile(os.fsencode(entry), os.fsencode(path), 1):  # CLONE_NOFOLLOW
                raise OSError(os.strerror(ctypes.get_errno()))


def seed_dependencies(root, source, clonefile):
    """Seed an empty host cache from an idle checkout with the same dependencies."""
    import tomllib

    debug = root / "target/debug"
    original = source / "target/debug"
    if debug.exists() or not (original / "build").is_dir():
        return 0
    toolchain = (root / "rust-toolchain.toml").read_bytes()
    if (source / "rust-toolchain.toml").read_bytes() != toolchain:
        return 0
    lock = (root / "Cargo.lock").read_bytes()
    if lock != (source / "Cargo.lock").read_bytes():
        return 0

    # Cargo 1.100 groups artifacts by package name. Exclude every name with
    # a path or git dependency, even if another version is a registry crate.
    if not tomllib.loads(toolchain.decode())["toolchain"]["channel"].startswith("1.100."):
        return 0
    packages = tomllib.loads(lock.decode())["package"]
    names = {p["name"] for p in packages}
    names -= {p["name"] for p in packages if not p.get("source", "").startswith("registry+")}
    count = 0
    with (original / ".cargo-build-lock").open("rb") as guard:
        fcntl.flock(guard, fcntl.LOCK_SH | fcntl.LOCK_NB)
        # Cargo only writes its cache tag when it creates target/ itself.
        # Preserve its clean safeguard. Never mark an existing directory.
        if not debug.parent.exists():
            tag = (original.parent / "CACHEDIR.TAG").read_bytes()
            debug.parent.mkdir()
            (debug.parent / "CACHEDIR.TAG").write_bytes(tag)
        with tempfile.TemporaryDirectory(dir=debug.parent) as tmp:
            stage = Path(tmp) / "debug"
            (stage / "build").mkdir(parents=True)
            for package in (original / "build").iterdir():
                if package.name in names and not package.is_symlink() and package.is_dir():
                    clone_tree(package, stage / "build" / package.name, clonefile)
                    count += 1
            if count and not debug.exists():
                stage.rename(debug)
                return count
    return 0


def warm_start(root, source, args):
    if sys.platform != "darwin" or sys.version_info < (3, 11) or (root / "target/debug").exists():
        return
    overrides = {"CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR", "CARGO_BUILD_BUILD_DIR"}
    if overrides.intersection(os.environ) or (root / "target").is_symlink():
        return
    custom = {"--target-dir", "--config", "--release", "-r", "--profile", "--manifest-path"}
    if any(arg.partition("=")[0] in custom for arg in args):
        return
    try:
        if source is None:
            listing = subprocess.check_output(["git", "worktree", "list", "--porcelain", "-z"])
            source = Path(os.fsdecode(listing.split(b"\0", 1)[0].removeprefix(b"worktree ")))
        count = seed_dependencies(root, source, ctypes.CDLL(None, use_errno=True).clonefile)
        if count:
            print(f"Cloned {count} registry packages from {source}", file=sys.stderr)
    except BlockingIOError:
        print("Source build is busy. Starting with an empty cache.", file=sys.stderr)
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError) as error:
        print(f"Skipping cache seed ({error})", file=sys.stderr)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    seed = parser.add_mutually_exclusive_group()
    seed.add_argument(
        "--seed-from", type=Path, help="trusted checkout for a first build (default: main worktree)"
    )
    seed.add_argument("--no-seed", action="store_true", help="skip dependency cloning")
    parser.add_argument("command", choices=["build", "check", "test", "clippy", "xtask"])
    parser.add_argument("args", nargs=argparse.REMAINDER)
    options = parser.parse_args()
    if options.command == "xtask" and (not options.args or options.args[0] not in XTASK_COMMANDS):
        parser.error("use cargo xtask directly for other tasks")

    root = Path.cwd()
    if not (root / "Cargo.toml").is_file():
        parser.error("run from the workspace root")
    locks = Path(tempfile.gettempdir()) / f"castle-cargo-{os.getuid()}"
    locks.mkdir(mode=0o700, exist_ok=True)
    jobs = str(max(1, (os.cpu_count() or 1) // SLOTS))
    os.environ.setdefault("CARGO_BUILD_JOBS", jobs)
    os.environ.setdefault("RUST_TEST_THREADS", jobs)
    # A second build in this checkout would block in Cargo and waste a slot.
    checkout = root.stat()
    with (locks / f"checkout-{checkout.st_dev}-{checkout.st_ino}").open("a") as local:
        try:
            fcntl.flock(local, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            print("Waiting for this worktree's build to finish…", file=sys.stderr)
            fcntl.flock(local, fcntl.LOCK_EX)
        with build_slot(locks):
            if not options.no_seed:
                warm_start(root, options.seed_from, options.args)
            return subprocess.call(["cargo", options.command, *options.args])


if __name__ == "__main__":
    sys.exit(main())
