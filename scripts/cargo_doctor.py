"""Read-only diagnostics for Castle's local build queue and Cargo caches."""

import argparse
import fcntl
import shutil
import subprocess

from build_queue import active_agents
from cargo_cache import IOS_TARGETS, worktrees


def busy(directory):
    try:
        with (directory / ".cargo-build-lock").open("rb") as lock:
            fcntl.flock(lock, fcntl.LOCK_SH | fcntl.LOCK_NB)
    except BlockingIOError:
        return True
    except FileNotFoundError:
        pass
    return False


def sizes(directory):
    # Count only known Cargo locations. Packages and review images can also live in target/.
    paths = [
        directory / "incremental",
        directory / "build/xtask",
        *(directory / "build").glob("castle-*"),
    ]
    paths = [path for path in paths if path.is_dir() and not path.is_symlink()]

    # Use separate du invocations to avoid hard-link deduplication between totals.
    def gib(items):
        if not items:
            return 0
        result = subprocess.check_output(["du", "-sk", *items], text=True)
        return sum(int(line.split()[0]) for line in result.splitlines()) / 1024**2

    return gib([directory]), gib(paths)


def report(root, locks, args):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--all", action="store_true", help="include all linked worktrees")
    options = parser.parse_args(args)
    agents = list(active_agents(locks))
    running = sum(phase == "running" for _, phase, _, _ in agents)
    print(f"Castle builds · {running} running · {len(agents) - running} waiting")
    for pid, phase, command, tree in agents:
        print(f"  {pid}  {phase}  cargo {command}  {tree}")
    print(
        f"\n{shutil.disk_usage(root).free / 1024**3:.1f} GiB free on the current volume", flush=True
    )
    for tree in worktrees() if options.all else [root]:
        target = tree / "target"
        if target.is_symlink() or not target.is_dir():
            continue
        profiles = [target / "xtask"]
        for base in [target, *(target / triple for triple in IOS_TARGETS)]:
            if not base.is_symlink():
                profiles.extend([base / "debug", base / "release"])
        print(tree, flush=True)
        for directory in profiles:
            if not directory.is_dir() or directory.is_symlink():
                continue
            name = directory.relative_to(target)
            try:
                state = "busy" if busy(directory) else "idle"
                total, local = sizes(directory)
                print(
                    f"  {name}  {state}  {total:.2f} GiB total  {local:.2f} GiB Castle + incremental",
                    flush=True,
                )
            except (OSError, subprocess.CalledProcessError):
                print(f"  {name}  unable to measure")
    print("\nClones can share disk blocks. Preview cleanup in an idle checkout with")
    print("  cargo clean --workspace --dry-run")
