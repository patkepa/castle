# Single-file Castle project execution plan

## Decision and contract

Castle uses one project format: a `.castle` file backed by the local Turso SQLite engine. Markdown remains the editable document format inside the database. Original media bytes, canvases, sheets, settings, and project metadata live in the same project file. Desktop and native application entry points open `.castle` files only. Folder import and project export are explicit data-transfer operations, not alternate project backends.

A closed project, or a successful **Save a copy**, must be movable as one file and reopen with its committed documents and media. Active editing has one writer owner per project. Derived search indexes and machine preferences remain rebuildable/local.

## Implemented

- Versioned Turso project schema, Markdown and metadata storage, chunked media payloads, and database-backed range reads.
- Project create/open/copy/export operations and one-time folder import in the native project layer and CLI.
- Electron and GPUI project selection, session ownership, source edits, canvas/sheet/media integration, and project-aware library registry.
- Snapshot compilation directly from `.castle` files.
- Checked checkpoint and copy behavior so a standalone copy contains acknowledged changes and media.
- File-only chooser and validation behavior. Directory libraries are not accepted as active Castle projects.

See [Portable project files](../README.md#portable-project-files) for user commands and [Architecture](../ARCHITECTURE.md) for boundaries.

## Verification already recorded

The implementation branch recorded a byte-exact example-folder import/export, desktop project-open and edit flows, Electron video seeking, GPUI edits/media imports, and isolated copies containing the latest acknowledged note and complete movie. A sparse MP4 fixture exercised offsets beyond 2 GiB. See the prior experiment notes in repository history for measured timings and limitations; these checks do not replace release validation across operating systems and storage conditions.

## Remaining release work

1. **Portability and recovery:** run native and JavaScript suites plus GPUI checks; exercise interrupted writes, stale staging cleanup, low disk space, failed checkpoint, and abrupt termination. Confirm the last acknowledged revision remains readable.
2. **Media:** verify full payload hashes and randomized byte ranges across chunk boundaries, beyond 2 GiB, and near EOF. Cover seek cancellation, suffix ranges, unsupported codecs, and session teardown.
3. **Concurrency:** confirm a second process cannot become a writer, concurrent windows serialize mutations, and project switching invalidates old media URLs.
4. **Snapshot parity:** compare public and desktop outputs compiled from `.castle` against the known fixture, including effective dates, links, ordering, and privacy filtering.
5. **Cross-platform:** repeat create, import, edit, copy, move, reopen, export, and recovery on supported macOS, Windows, and Linux filesystems.
6. **Performance:** measure cold and warm open, save, first-frame, and seek latency, RSS, WAL growth, and temporary disk use on a constrained machine and with a multi-gigabyte movie.

## Release commands

Run the repository checks before release:

```sh
cargo xtask test native
cargo xtask test javascript
cargo xtask check-gpui
cargo xtask check
```

Keep the multi-gigabyte and destructive-recovery scenarios in disposable fixtures. Record engine/toolchain versions, source hashes, project revision, and results so a future Turso upgrade can repeat the portability controls.
