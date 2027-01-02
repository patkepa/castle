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

- `crates/castle_app` owns navigation, views and platform integration. All
  app components follow [Brick](DESIGN.md). The macOS WebKit
  adapters provide Canvas previews and embedded video playback.
- `crates/castle_app_model` holds note save decisions and task quick-entry
  parsing. It depends on `castle_contracts` and Chrono. The app supplies time,
  input and document versions so these behaviors can be tested without GPUI.
- `crates/castle_runtime` serializes edits in a live session. The app reads
  immutable snapshots in memory and rejects updates from retired sessions.
  Body edits can share lookup tables and title order when indexed keys,
  titles and positions still match. Each snapshot keeps its own recent
  note order and prepares fallback search text in parallel on first use.
  In-process replies preserve typed errors so both editors
  can recognize a stale revision without parsing its message.
  The desktop [Agents tab](docs/gpui-agent-panel.md#agents) uses a separate
  window-scoped runtime that talks to the local Codex app server and the
  Claude CLI over stdio. Each has its own adapter behind one interface.
  [Remote Agents](docs/remote-agents.md) on iPad and iPhone uses a
  per-device grant and a bounded channel from the embedded Iroh host
  to this same window. Source edits and coding transcripts stay outside
  the library session.
  [Automatic thread titles](docs/ai-tasks.md) use the same
  [CLI discovery and communication](crates/castle_runtime/src/ai/cli.rs),
  account checks and model catalogs as Agents. A
  [separate CLI process](crates/castle_runtime/src/ai/cli/completion.rs)
  receives excerpts of the first exchange and runs without tools or library access.
- `crates/castle_core` parses Markdown, normalizes links, validates records,
  applies mutations and generates local snapshots. It owns the record schemas.
  When opening a library, the compiler parses batches of notes in parallel
  and reports errors in file order. Incremental compilation shares unchanged
  notes, resources and the People graph. The compiler and service share a
  map from note IDs to file paths until an ID or path changes. Changes to
  a person also refresh tasks and events that can reference people.
  Changes to link targets, anchors or surrounding text refresh the
  affected backlinks.
  Changes to note identities, titles or aliases rebuild link resolution.
- `crates/castle_contracts` owns Rust transport and domain types. Run
  `cargo xtask generate contracts` after changing them. A Rust test compares
  the checked-in JSON schema with the exported definitions.
- `crates/castle_index` builds a local keyword index for all platforms. It
  records source lines for matching passages and supports structured queries
  over notes, tasks, calendar events, people and relationships.
- `crates/castle_cli` provides project import and export, validation, migration,
  inspection, local snapshots and a daemon. The daemon publishes a catalog
  under its cache directory and sends changes to clients over stdout.
  `crates/castle_mcp` exposes local knowledge tools.

`crates/castle_app/src/ui/ink` holds the pens, strokes and undo that Canvas, the
calendar and notes share. A calendar or note stroke is pinned to a place, and
the page tells where that place is on the screen. `castle-drawings/` in the
project has one JSON file for each month of the calendar and each note. A note
and the ink that its edits have moved are saved in one transaction.
`castle_sync` merges these files stroke by stroke.

The [Canvas elements guide](docs/canvas-elements-plan.md) explains how to
register a widget, route input and store portable state in a JSON Canvas file.

## Portable storage

`crates/castle_project` owns the versioned Turso database, incremental writes,
attachments, and import and export. Each writable project has a single owner.
The daemon and file-based clients have a complete source tree. The native
app can pass verified Markdown and modification times directly to the
compiler for built-in collections. This starts at 512 text entries or 8 MiB
of text and has a 96 MiB handoff budget. Opening a source editor materializes
one file. Structural writes and full refreshes restore the remaining sources
in bounded batches. The working tree scan covers materialized files and
rejects collisions with deferred paths.

Castle accepts only format 5. It checks the version before reading sync
settings or reclaiming space. The project header holds an optional Iroh
endpoint and a revision cursor. Enabling sync creates the outbox and remote
heads without changing the format version.

Entries and queued edits store either UTF-8 text or a Zstandard frame in
the source column. The writer tries level 3 on text of at least 512 bytes
and keeps the frame if it saves more than 64 bytes. Sizes, limits, digests
and wire revisions refer to the uncompressed text. Rebuilding a project
verifies the original bytes and reuses the compressed frames.

A successful transaction commits a live edit. If the following checkpoint
fails, the app and daemon report that the edit was saved and retry only
the checkpoint. Replaying a committed command could duplicate
a task or toggle a checkbox twice. Keep the project and its journal together
while a checkpoint is pending.

A source conflict means the file changed since the editor loaded it.
The draft stays open so the user can copy their changes before reloading
the current revision.

**Save a copy** hydrates attachments and rebuilds the current entries and
their referenced chunks under a fresh ID. **Compact** preserves the ID and
all sync tables, including deferred revisions and the operation ancestry of
pending writes. Both stage a new database beside the destination, checkpoint
and reopen it, verify the revision, and publish without overwriting a file.

Audio and video use a session-scoped loopback endpoint. The app extracts
images of at least 64 KiB on first use into a private, digest-keyed cache.
It retains up to 128 files and 128 MiB, allowing one larger image by itself.
Export always reads original bytes. Attachments use authenticated binary
PUT and GET requests at `/v2/chunks/{project}/{digest}`. Each chunk is at
most 1 MiB. Both ends verify the digest.

Search schema 8 keeps two immutable local generations. Castle rebuilds
older local indexes automatically. A compact SQL catalog tracks links,
source revisions and projection digests. Each block groups up to 64 notes
with a target of 512 KiB of Markdown and search text. A single larger note
gets its own block. The publisher stores search documents and Markdown in
separate Zstandard frames and verifies a checksum over both. Passages refer
to spans of normalized text when possible. Code and other text absent
from the normalized document stay searchable in passage queries.

When a note changes, the publisher rewrites the affected blocks while
keeping unchanged catalog rows and links. The runtime shares decoded
blocks with the previous reader when their checksums match. It caches up
to 96 MiB of decoded search data, measured before deserialization, and
streams any remaining blocks per query. Only a request for note context
needs to decompress a Markdown frame.

After publishing the first generation, the background
worker can cache derived fields for large libraries. The compiler verifies
the cache checksum, rechecks source integrity, resolves links and keys
each lookup by the transformed Markdown and its metadata. A missing or
damaged cache falls back to computing those fields.

To measure opening a project, saving a single note and searching during
index publication, run
`cargo test --locked --release -p castle-runtime --test library_save -- --ignored --nocapture --test-threads=1`.
The benchmark creates temporary projects with 1,000, 10,000 and 50,000 notes.
It also edits a backlink's context in 10,000 linked notes across 200 folders.
It reports the median of three body edits from submission through snapshot
delivery. The search test times a query 140 ms after an edit and reports
index publication time separately. Compare runs with the same build profile
and disk, with no competing builds.

For a 50 MiB Markdown workload, run
`cargo test --locked --release -p castle-runtime --test library_save measure_large_project_storage -- --ignored --nocapture`.
This reports source and project bytes, first and warm opens, temporary
files, median edit latency, initial and incremental search publication,
indexed query latency, search cache bytes, derived cache bytes and shutdown
time.
Use the same command with `measure_image_project_storage` for 128 image
paths totaling 50 MiB. It measures extraction and copying with synthetic
bytes and excludes image decoding.

To measure Library redraws, run
`cargo test --locked -p castle-app --bin castle-app large_library_draw_times -- --ignored --nocapture`.
The GPUI test opens a temporary folder with 5,000 notes and measures the
folder and an open note separately. It skips five warm-up frames and reports
the median of the next 50 redraws for each view.

## Optional synchronization

`crates/castle_sync` defines the wire protocol, device credentials and merge
rules. On opt-in, the project owner journals edits and outgoing operations in
the same database transaction. A device advances its cursor when it applies a
server page. `crates/castle_server` authorizes operations, orders revisions,
stores chunks and serves paired devices exclusively over Iroh. The client
and host require the `castle/sync/2` ALPN. Each QUIC stream carries an
HTTP request, with control messages at `/v2/sync`. There is no HTTP
listener. Backups and standalone project exports require local access to
the host database.

The desktop app links the server library. A dedicated worker owns a private
database and Iroh endpoint across window and project changes. Requests to
the app’s own endpoint use an in-process stream with the same authorization.
Only a private control channel can enroll the host. A standalone host can
approve its first pairing at the terminal. iOS builds include the client only.
See [pairing and recovery](docs/cloud-sync.md) for setup instructions.

When a device shows a pairing QR from a synced project, the host associates
the request with that project's ID for the lifetime of the code. The QR
contains no project metadata. An existing device on the same account can
look up the live code. After approval, only the newly enrolled device can
retrieve the target. The receiving app checks the account's project list
and opens the matching replica once, preserving any local drafts.

The device list is scoped to the paired account. The host tracks recent
authenticated activity in memory for 15 seconds. The app matches devices to
active cursors by project-specific IDs. Other members see a display name and
device type without access to the account’s device IDs or pairing controls.

Project presence uses two authenticated Iroh streams, one for publishing
and one for receiving project snapshots. Both require the
`castle-presence/2` HTTP upgrade. Each stream allows six Protobuf frames
in flight and samples the latest pending state when space opens.
Larger frames use the last frame on that stream as an LZ4 dictionary.
The host rechecks authorization after role, membership or device changes.

The app's library worker sleeps until a command, a transfer or watch
completion, or the next retry deadline. A quiet watch renews without
pulling the project again. The worker publishes status when the outbox,
server cursor or connection state changes. A hidden mobile scene drops
presence and pauses new transfers while local saves and checkpoint retries
continue. On return it reconnects and publishes the current view.

The [v2 schema](crates/castle_sync/src/presence_stream/wire.rs) uses
Protobuf field numbers declared directly in Rust with `prost`. Each
stream starts with a full snapshot. Later frames can reference peers and
strokes in the last transmitted snapshot, retaining a matching prefix of
points and Pencil samples and replacing the rest. A skipped input sample
therefore needs no replay. Receivers reconstruct complete views before
publishing them to the host or the UI. Reconnecting resets both the
snapshot and the compression dictionary.

Run `cargo test --release -p castle-sync --lib benchmark_presence -- --ignored --nocapture`
to compare framed sizes and local encoding and decoding times for the
same cursor and Pencil traces.

The server keeps an expiring view per device in memory. A view contains
the current location and, where applicable, a logical text caret or a
board-space pointer and bounded stroke previews. The canvas interpolates
between pointer samples and places the pointer directly at a live pen tip.
The project journal remains the authority for saved changes. A committed
stroke ID replaces its preview.

The project owner reconciles all ready changes, including deferred revisions,
before updating the editor's working directory. Matching acknowledgements
leave files alone. A single replacement at the same path swaps just that file.
A new Markdown file and its new parent directories can be installed together
without overwriting an existing path. The app reuses parsed notes when the
rest of the library is unchanged. Renames, deletions and changes to several
files still swap a complete staged directory. All three operations can be
reversed if the transaction fails.

An open project watches the host for commits. A new edit can shorten the
retry delay after a network failure. On a reused connection, a pull or a
push of up to 64 KiB waits up to four seconds for response headers before
giving up that connection. A fresh connection, the response body and the
long-running watch keep their normal timeouts.

Run `cargo test --locked --release -p castle-server --test replicas measure_live_calendar_sync -- --ignored --nocapture`
to time Calendar creation through publication on a second replica. The
test uses a temporary 1,000-note project and an Iroh host on loopback.
It excludes initial setup, screen rendering and physical network latency.

## Development

The root Cargo workspace pins a single toolchain. The `xtask` crate runs the
developer commands listed in the [README](README.md). Platform-specific
packaging lives alongside the app and in `xtask/src/gpui_bundle.rs`. Castle
and GPUI Kit use the same official `gpui` crate. In `vendor/gpui_platform_ios`,
Castle patches the matching iOS backend for native Files dialogs, file
export and adaptive ProMotion refresh rates. GPUI wakes a paused display
link when a window needs another frame. Touch movement and trackpad
scrolling request high refresh until the scene settles.
