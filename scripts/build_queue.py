"""Per-user admission control, shared Cargo jobserver and live queue status."""

from contextlib import contextmanager, ExitStack
import errno
import fcntl
import json
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
import time

from cargo_cache import checkout_lock

SLOTS = 2


def lock_directory():
    directory = Path(tempfile.gettempdir()) / f"castle-cargo-{os.getuid()}"
    directory.mkdir(mode=0o700, exist_ok=True)
    info = directory.lstat()
    if not stat.S_ISDIR(info.st_mode) or info.st_uid != os.getuid() or info.st_mode & 0o077:
        raise PermissionError(f"Expected a private build lock directory at {directory}")
    return directory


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


@contextmanager
def admission(locks, root, command):
    # Keep only the subcommand in the status file. Test arguments may be private.
    with tempfile.NamedTemporaryFile(dir=locks, prefix="agent-", mode="w") as status:
        fcntl.flock(status, fcntl.LOCK_EX)

        def update(phase):
            status.seek(0)
            json.dump([os.getpid(), phase, command, str(root)], status)
            status.truncate()
            status.flush()

        # Waiting for the same checkout should never take up a global slot.
        with checkout_lock(locks, root).open("a+b") as local:
            try:
                fcntl.flock(local, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                update("waiting for checkout")
                print("Waiting for this worktree's build to finish…", file=sys.stderr)
                fcntl.flock(local, fcntl.LOCK_EX)
            update("queued")
            with build_slot(locks):
                update("running")
                yield local


def active_agents(locks):
    for entry in sorted(locks.glob("agent-*")):
        try:
            with entry.open() as status:
                try:
                    fcntl.flock(status, fcntl.LOCK_SH | fcntl.LOCK_NB)
                except BlockingIOError:
                    pid, phase, command, root = json.load(status)
                    yield pid, phase, command, root
                # A crash can leave an unlocked file behind. Ignore it.
        except (OSError, ValueError):
            continue


@contextmanager
def jobserver(locks, cpus):
    """Share spare jobs across builds. Each Cargo already has one implicit job."""
    fifo = locks / "jobs"
    with ExitStack() as stack:

        def descriptor(flags):
            fd = os.open(fifo, flags | os.O_NONBLOCK | os.O_NOFOLLOW)
            stack.callback(os.close, fd)
            os.set_blocking(fd, True)
            return fd

        # Serialize first-open detection. The kernel discards all tokens when
        # the last reader and writer exit, including after an interrupted build.
        with (locks / "init").open("a") as mutex:
            fcntl.flock(mutex, fcntl.LOCK_EX)
            if not fifo.exists():
                os.mkfifo(fifo, 0o600)
            if not fifo.is_fifo():
                raise OSError(f"Invalid Cargo jobserver at {fifo}")
            try:
                write = descriptor(os.O_WRONLY)
            except OSError as error:
                if error.errno != errno.ENXIO:  # no readers yet
                    raise
                read = descriptor(os.O_RDONLY)
                write = descriptor(os.O_WRONLY)
                os.write(write, b"+" * max(0, cpus - SLOTS))
            else:
                read = descriptor(os.O_RDONLY)
        yield read, write


def run_cargo(locks, command, args):
    cpus = os.cpu_count() or 1
    env = os.environ.copy()
    env.setdefault("RUST_TEST_THREADS", str(max(1, cpus // SLOTS)))
    invocation = ["cargo", command, *args]
    cargo = args[: args.index("--")] if "--" in args else args
    inherited = any(
        "--jobserver-" in env.get(key, "") for key in ("CARGO_MAKEFLAGS", "MAKEFLAGS", "MFLAGS")
    )
    explicit = "CARGO_BUILD_JOBS" in env or any(
        arg.startswith("-j") or arg.partition("=")[0] == "--jobs" for arg in cargo
    )
    if inherited or explicit or cpus <= SLOTS:
        if not inherited and not explicit:
            env["CARGO_BUILD_JOBS"] = "1"
        return subprocess.call(invocation, env=env, close_fds=not inherited)
    with jobserver(locks, cpus) as (read, write):
        env["CARGO_MAKEFLAGS"] = f"-j --jobserver-auth={read},{write}"
        return subprocess.call(invocation, env=env, pass_fds=(read, write))
