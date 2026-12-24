# Castle architecture

Castle has one GPUI application for macOS, iPad and iPhone. It opens a
portable project locally and can synchronize changes with Castle Server.

```text
castle_app (GPUI) ──► castle_runtime ──► castle_core
                            │                │
                            ├─► castle_index │
                            │                ▼
                            └─────────► castle_project ──► .castle file
                                              │
                                        castle_sync
                                              │
                                        castle_server
```

## Workspace boundaries

- `crates/castle_app` owns navigation, views and platform integration. Mac and
  iPad use the desktop layout. iPhone uses the phone shell. The macOS WebKit
  adapters provide Canvas previews and embedded video playback.
- `crates/castle_runtime` serializes edits in a live session. The app reads
  immutable snapshots in memory and rejects updates from retired sessions.
- `crates/castle_core` parses Markdown, normalizes links, validates records,
  applies mutations and generates local snapshots. It owns the record schemas.
- `crates/castle_contracts` owns Rust transport and domain types. Run
  `cargo xtask generate contracts` after changing them. A Rust test compares
  the checked-in JSON schema with the exported definitions.
- `crates/castle_index` owns rebuildable search data. The iOS app uses
  lexical search. Desktop can also use local embeddings.
- `crates/castle_cli` provides project import and export, validation, migration,
  inspection, local snapshots and a daemon. The daemon publishes a catalog
  under its cache directory and sends changes to clients over stdout.
  `crates/castle_mcp` exposes local knowledge tools.

See the [Canvas elements proposal](docs/canvas-elements-plan.md) for the
planned separation of board interactions, card content and portable widget data.

## Portable storage

`crates/castle_project` owns the versioned Turso database, incremental writes,
attachments, and import and export. Each writable project has a single owner.
The owner exposes a private working directory to file-based editors and the
compiler. It commits edits and checkpoints the database before acknowledging
a save. Media can be streamed through a session-scoped loopback endpoint.

A closed project or a successful **Save a copy** contains the original data.
Search indexes and machine-local preferences can be recreated.

## Optional synchronization

`crates/castle_sync` defines the wire protocol, device credentials and merge
rules. On opt-in, the project owner journals edits and outgoing operations in
the same database transaction. A device advances its cursor when it applies a
server page. `crates/castle_server` authorizes operations, orders revisions,
stores chunks and provides authenticated exports. It runs as a headless service.
See [hosting and recovery](docs/cloud-sync.md) for upgrade instructions.

## Development

The root Cargo workspace pins a single toolchain. The `xtask` crate runs the
developer commands listed in the [README](README.md). Platform-specific
packaging lives alongside the app and in `xtask/src/gpui_bundle.rs`. Castle
and GPUI Kit use the same official `gpui` crate. In `vendor/gpui_platform_ios`,
Castle patches the matching iOS backend for native Files dialogs, file
export and adaptive ProMotion refresh rates.
