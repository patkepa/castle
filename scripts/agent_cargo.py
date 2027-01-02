#!/usr/bin/env python3
"""Coordinate Cargo checks, tests and builds across Castle worktrees."""

import argparse
import os
from pathlib import Path
import sys

sys.dont_write_bytecode = True

import build_queue
from cargo_cache import warm_start

XTASK_COMMANDS = {"build", "check", "check-gpui", "test", "lint"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    seed = parser.add_mutually_exclusive_group()
    seed.add_argument(
        "--seed-from", type=Path, help="use only this trusted checkout for dependency cloning"
    )
    seed.add_argument(
        "--no-seed", action="store_true", help="skip dependency cloning and registration"
    )
    parser.add_argument(
        "command", choices=["build", "check", "test", "clippy", "rustc", "xtask", "doctor"]
    )
    parser.add_argument("args", nargs=argparse.REMAINDER)
    options = parser.parse_args()
    if options.command == "xtask" and (not options.args or options.args[0] not in XTASK_COMMANDS):
        parser.error("use cargo xtask directly for other tasks")

    root = Path.cwd()
    if not (root / "Cargo.toml").is_file():
        parser.error("run from the workspace root")
    locks = build_queue.lock_directory()
    if options.command == "doctor":
        from cargo_doctor import report

        return report(root, locks, options.args)

    with build_queue.admission(locks, root, options.command) as local:
        if not options.no_seed:
            warm_start(root, options.seed_from, options.args, locks)
        result = build_queue.run_cargo(locks, options.command, options.args)
        if result == 0 and not options.no_seed:
            # Successful builds opt this checkout into automatic cache discovery.
            local.truncate(0)
            local.write(os.fsencode(root))
        return result


if __name__ == "__main__":
    sys.exit(main())
