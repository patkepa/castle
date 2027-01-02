"""Populate empty Cargo profiles with private APFS clones of registry packages."""

import argparse
import ctypes
import fcntl
import os
from pathlib import Path
import subprocess
import sys
import tempfile


IOS_TARGETS = ("aarch64-apple-ios", "aarch64-apple-ios-sim")


def checkout_lock(locks, root):
    checkout = root.stat()
    return locks / f"checkout-{checkout.st_dev}-{checkout.st_ino}"


def worktrees():
    listing = subprocess.check_output(["git", "worktree", "list", "--porcelain", "-z"])
    return [
        Path(os.fsdecode(value[len(b"worktree ") :]))
        for value in listing.split(b"\0")
        if value.startswith(b"worktree ")
    ]


def sources(locks):
    """Trust the main checkout and linked trees previously built by this user."""
    for index, tree in enumerate(worktrees()):
        try:
            if index == 0 or checkout_lock(locks, tree).read_bytes() == os.fsencode(tree):
                yield tree
        except OSError:
            continue  # Unregistered here, inaccessible, or prunable.


def profiles(root, args):
    """Only seed known workspace layouts. Ignore options for rustc or the test binary."""
    if {
        "CARGO_TARGET_DIR",
        "CARGO_BUILD_TARGET_DIR",
        "CARGO_BUILD_BUILD_DIR",
        "CARGO_BUILD_TARGET",
    }.intersection(os.environ):
        return []
    parser = argparse.ArgumentParser(add_help=False, allow_abbrev=False, exit_on_error=False)
    parser.add_argument("--target", action="append", default=[])
    parser.add_argument("--target-dir", type=Path)
    parser.add_argument("--manifest-path", type=Path)
    parser.add_argument("--release", "-r", action="store_true")
    cargo = args[: args.index("--")] if "--" in args else args
    if any(arg.partition("=")[0] in ("--config", "--profile") for arg in cargo):
        return []
    try:
        options, _ = parser.parse_known_args(cargo)
    except argparse.ArgumentError:
        return []
    if options.target_dir and (root / options.target_dir) != root / "target":
        return []
    if options.manifest_path and (root / options.manifest_path) != root / "Cargo.toml":
        return []
    if any(target not in IOS_TARGETS for target in options.target):
        return []
    profile = (
        "release"
        if options.release or cargo[:2] in (["build", "server"], ["build", "cli"])
        else "debug"
    )
    # Cross builds also compile build scripts and proc macros for the host.
    return [Path(profile), *(Path(target) / profile for target in options.target)]


def registry_packages(root, source):
    import tomllib

    toolchain = (root / "rust-toolchain.toml").read_bytes()
    if (source / "rust-toolchain.toml").read_bytes() != toolchain:
        return set()
    # Cargo 1.100 groups artifacts by package name.
    if not tomllib.loads(toolchain.decode())["toolchain"]["channel"].startswith("1.100."):
        return set()

    def packages(tree):
        with (tree / "Cargo.lock").open("rb") as lock:
            return tomllib.load(lock)["package"]

    local = packages(root)
    original = packages(source)
    # Adding a workspace crate alone should not invalidate the entire cache.
    if [p for p in local if "source" in p] != [p for p in original if "source" in p]:
        return set()
    # Exclude ambiguous names even if one version comes from a registry.
    names = {p["name"] for p in local}
    names -= {
        p["name"] for p in local + original if not p.get("source", "").startswith("registry+")
    }
    return names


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


def seed_dependencies(root, source, profile, clonefile):
    """Publish a complete profile or leave it to Cargo. Never merge into a used cache."""
    destination = root / "target" / profile
    original = source / "target" / profile
    build = original / "build"
    if destination.exists() or not build.is_dir():
        return 0
    if destination.resolve() != destination or build.resolve() != build:
        return 0
    with (original / ".cargo-build-lock").open("rb") as guard:
        fcntl.flock(guard, fcntl.LOCK_SH | fcntl.LOCK_NB)
        names = registry_packages(root, source)
        if not names:
            return 0
        # Cargo only tags directories it creates. Preserve the clean safeguard
        # on new target/ and target/<triple>/ roots. Never tag existing ones.
        for parent in (Path("target"), Path("target") / profile.parent):
            if not (root / parent).exists():
                tag = (source / parent / "CACHEDIR.TAG").read_bytes()
                (root / parent).mkdir()
                (root / parent / "CACHEDIR.TAG").write_bytes(tag)
        count = 0
        with tempfile.TemporaryDirectory(dir=destination.parent) as tmp:
            stage = Path(tmp) / profile.name
            (stage / "build").mkdir(parents=True)
            for package in build.iterdir():
                if package.name in names and not package.is_symlink() and package.is_dir():
                    clone_tree(package, stage / "build" / package.name, clonefile)
                    count += 1
            if count and not destination.exists():
                stage.rename(destination)
                return count
    return 0


def warm_start(root, source, args, locks):
    if sys.platform != "darwin" or sys.version_info < (3, 11):
        return
    missing = [p for p in profiles(root, args) if not (root / "target" / p).exists()]
    if not missing:
        return
    try:
        candidates = [source.resolve()] if source else list(sources(locks))
        clonefile = ctypes.CDLL(None, use_errno=True).clonefile
    except (OSError, subprocess.CalledProcessError) as error:
        print(f"Skipping cache seed ({error})", file=sys.stderr)
        return
    for profile in missing:
        for tree in candidates:
            if tree == root:
                continue
            try:
                count = seed_dependencies(root, tree, profile, clonefile)
            except BlockingIOError:
                continue
            except (OSError, ValueError, KeyError) as error:
                print(f"Skipping {tree} cache ({error})", file=sys.stderr)
                continue
            if count:
                print(
                    f"Cloned {count} registry packages for {profile} from {tree}", file=sys.stderr
                )
                break
