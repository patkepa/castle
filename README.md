# Castle

Castle is a local-first Markdown workspace for macOS, iPad and iPhone. The GPUI app
opens portable `.castle` files. Notes, tasks, calendars, canvases, spreadsheets
and attachments work locally. Castle Server provides optional multi-device sync.

## Getting started

Install Xcode and rustup on macOS. Run these commands from the repository root.
Rustup selects the toolchain pinned in `rust-toolchain.toml`.

```sh
cargo xtask dev
cargo xtask dev -- --library /path/to/Journal.castle
```

By default, the development app opens `examples/Library.castle`. Use **Save a copy**
before experimenting if you want to keep the sample unchanged. Set a different
default in `CONFIGURATION.local.md` following the [configuration guide](CONFIGURATION.md).

Development and test builds keep source line numbers for backtraces.
For local variable inspection in a debugger, run
`CARGO_PROFILE_DEV_DEBUG=2 cargo xtask dev` or
`CARGO_PROFILE_TEST_DEBUG=2 cargo xtask test`.

| Command | Purpose |
| --- | --- |
| `cargo xtask build` | Build Castle without launching it |
| `cargo xtask install` | Build, sign and install the release in `/Applications/Castle.app` on macOS |
| `cargo xtask check` | Check formatting, lint, test the workspace and build the app |
| `cargo xtask test` | Run all Rust tests, including GPUI |
| `cargo xtask doctor` | Show active builds, the queue and cache sizes (add `--all` for linked worktrees) |
| `cargo xtask validate-library` | Check cached coordinates offline and validate the configured project |
| `cargo xtask package --make` | Sign the macOS app and create a zip in `target/castle-package/` |
| `cargo xtask build cli` | Build the `target/release/castle` command |
| `cargo xtask build server` | Build the optional sync server |

See the [app guide](crates/castle_app/README.md) for signing, simulators and
iPhone and iPad installation. The [architecture](ARCHITECTURE.md) and
[CLI guide](crates/README.md) describe the Rust workspace.
For all UI work, follow [Brick, Castle’s design standard](DESIGN.md).

### Parallel builds

When several agents are compiling on the same Mac or Linux host, run these
commands from each worktree root. Start with the package you changed and
choose the final check that covers your changes.

```sh
./scripts/agent_cargo.py check --locked -p castle-app --tests
./scripts/agent_cargo.py test --locked -p castle-core parses_frontmatter
./scripts/agent_cargo.py test --locked -p castle-app-model saving
./scripts/agent_cargo.py xtask check-gpui
```

For note saves and task quick entry, test `castle-app-model` with the filter
`saving` or `quick_entry`. These tests run without building GPUI or the database.
The full app checks still cover them.

The helper admits one command per worktree and two at a time per user sharing
a temporary directory. Each build gets one job and Cargo shares the remaining
CPU slots. On an eight-core Mac one build can use seven jobs, or two can use
eight in total. Explicit `-j`, `CARGO_BUILD_JOBS` or an inherited jobserver
override that pool. Rust test threads default to half the logical CPUs unless
you set `RUST_TEST_THREADS`. Plain Cargo commands run independently.
Use `cargo xtask format` and `cargo xtask dev` directly. The small `xtask`
launcher builds under `target/xtask/` so formatting can start during app builds.

Keep a separate `target/` per checkout. A shared build directory can run
another checkout's binary. On macOS with Python 3.11+ and APFS, the first build
of each host, iOS device or simulator profile can clone registry dependencies
using copy-on-write. Castle crates, other local code, incremental state and
final binaries stay local. The simulator packaging and device flash scripts
use the helper automatically for the Rust build.

The helper tries the main worktree first, then other linked checkouts that
successfully used the helper under this user and temporary directory. Only
use it in trusted checkouts. It skips busy profiles and requires matching
toolchains and external packages in `Cargo.lock`. If no source matches, Cargo
builds normally. Use `--seed-from /path/to/trusted/checkout` to choose a
single source or `--no-seed` to skip cloning and registering the current
checkout for this run. Place either flag before the command.
Recheck the [Cargo build directory layout](https://doc.rust-lang.org/cargo/reference/build-cache.html)
and the cache paths in [CI](.github/workflows/native.yml) on toolchain upgrades.

Run `cargo xtask doctor` for queue status, free disk space and a breakdown
by profile. Add `--all` to scan the other worktrees. Sizes include shared
blocks and may exceed the space you can reclaim. Preview cleanup with
`cargo clean --workspace --dry-run` from the checkout you want to clean.
When the checkout is idle, `cargo clean --workspace` removes workspace build
outputs and retains third-party dependencies. A plain `cargo clean` also
deletes other files under `target/`, including review screenshots and packages.

### Signing local macOS installs

`cargo xtask install` selects your Apple Development certificate when exactly
one is valid. Keeping the same signing identity and bundle ID lets macOS
recognize Castle across updates. After switching from ad-hoc signing, you may
need to grant [Input Monitoring](crates/castle_app/README.md#steam-controller-on-macos)
once more.

If several certificates match, run `security find-identity -v -p codesigning`
and pass the one you want with `cargo xtask install --identity "<name or fingerprint>"`.
If none match, the installer warns and signs ad hoc. To request ad-hoc signing
explicitly, use `cargo xtask install --identity -`. The separate
`cargo xtask package` command still defaults to ad-hoc signing.

## Tasks

See [Scheduling and recovering tasks](docs/tasks.md) for Today, final deadlines, Calendar, repeats, reminders and draft recovery.

## Portable project files

A `.castle` file is Castle's only project format. It contains Markdown, canvases, settings, sheets, and original attachments in a local Turso database. In GPUI, choose **New project**, **Open project**, or **Save a copy**. Use **Add media** to embed an audio or video file and reference its returned path in Markdown. GPUI streams supported media from the open database.

On macOS, you can also double-click a project in Finder after installing the packaged app. On iPhone and iPad, **Open a copy from Files** imports an editable copy into Castle’s Documents folder. Use **Save a copy** to export it to another location in Files.

To delete a note, right-click it or use **Note actions** in the reader, then choose **Move to Trash**. To review deleted notes, tasks, events, and folders, open **Trash** in settings: click the Castle icon, or use the **Settings** tab on iPhone. **Restore** returns an item to its original location. If that path is already in use, move or rename the current item first.

Build the CLI with `cargo xtask build cli` and add `target/release` to your path. To convert a Markdown folder, use `castle project import` once. Each command below is an independent example.

```sh
castle project create Journal.castle
castle project import path/to/markdown-folder Atlas.castle
castle validate --library Atlas.castle
castle project copy Atlas.castle Backup.castle
castle project inspect Atlas.castle
castle project compact Atlas.castle Smaller.castle
castle project export Atlas.castle restored-library
```

Choose a new destination for each command. Import and export are data-transfer operations. Castle opens and edits `.castle` files only. A closed project or a successful **Save a copy** can be moved by itself. Use the application's copy action while editing. Castle allows one active owner per project and uses a private temporary directory for existing file-based editors. Search indexes and machine-local preferences can be rebuilt or recreated on another machine.

### Migrate an older project

Close the source project before starting. The script accepts `.castle` projects and recovery archives in formats 1–4. Use Python 3.14 with Zstandard support and the v5 CLI from this checkout.

```sh
cargo xtask build cli
python3.14 scripts/migrate_project.py Atlas.castle Atlas-v5.castle
./target/release/castle project inspect Atlas-v5.castle
```

The script works offline, leaves the original intact and refuses to overwrite a destination. It preserves the project ID, revision, Iroh connection, sync cursor, queued changes, conflicts and offline pins. Remote-only attachments still need their host. Verify the migrated file and continue editing only that file. If the script reports an uncheckpointed journal, keep it with the original and close the project cleanly in the old build.

For projects linked to an old web host, add `--local-copy`. This creates an independent project with a new ID and requires all current attachments on disk. The original retains the sync history and pending queue. The copy contains only the current files.

### Inspect or reduce project size

Close the project before running the CLI. `inspect` prints aggregate byte counts as JSON without filenames or note text. It shows reusable database pages, logical content by category, local attachment chunks, missing chunks and pending edits. These numbers overlap. For example, two references to one image share its stored chunks.

- Use **Save a copy** or `project copy` for an independent file. Castle downloads missing attachments, copies current content including Trash and assigns a new ID. The copy leaves out sync history, pending operations and unused database pages. Review Trash before sharing.
- Use `project compact` to rebuild your own file offline. It keeps the project ID, sync connection, pending revisions, conflicts and offline pins. Remote-only attachments can still require the host. Verify the new file, then continue editing only one of the two files.

Castle reads and writes only project format 5. Local and synced projects use the same format. Castle compresses text and pending edits when that saves space. Use the [migration script](#migrate-an-older-project) for earlier files. All devices and the host need sync protocol 2.

Open **Sync & devices → Pair device** on your computer, then [scan the QR code on your iPhone or iPad](docs/cloud-sync.md#pair-an-iphone-or-ipad-with-iroh). Castle syncs automatically over Iroh.

## License

Castle is available under the [MIT License](LICENSE).
