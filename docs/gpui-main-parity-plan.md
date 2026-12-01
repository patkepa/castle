# GPUI migration and main parity plan

Bring the latest `main` into `experiment/gpui`, then make the native GPUI desktop app functionally equivalent to the Electron desktop app on the integrated revision. Keep both of `main`’s browser targets working throughout. The [GPUI desktop architecture](gpui-desktop-architecture.md) describes the runtime design and data-safety rules that apply to this work.

## 1. Integrate main and establish the reference

The planning comparison used `main` at `56726d4` (the GitHub Pages viewer fix) and `experiment/gpui` at `3d0d279`. The branch had 12 unique commits and was missing 25 from `main`.

The initial integration landed locally as `1594557` on
`experiment/gpui-main-integration`. Its parents are the GPUI plan commit
`7f40fb3` and the fetched `main` at `56726d4`.

1. Fetch both branches immediately before integration. Start an integration branch from the latest `experiment/gpui` with this plan included, then merge the fetched `origin/main`. Record both source SHAs and the merge commit. Keep the published experiment history intact so the integration can land through review.
2. Resolve the conflicts by responsibility. The preview at the planning revisions reported 11 conflicted paths.

   | Paths | Resolution |
   | --- | --- |
   | `.github/workflows/pages.yml` | Preserve `main`’s `cargo xtask build viewer`, base path, hash routing, and `apps/desktop/dist` upload. Verify the Pages build uses the synthetic example library. |
   | `apps/web/scripts/build-cloudflare.mjs`, `package.json`, `scripts/sync-person-locations.mjs` | Preserve `main`’s npm workspaces, Cloudflare Rust bootstrap, and location-sync entry point. Keep Astro’s Public projection and the Desktop projection explicit. |
   | `native/Cargo.toml`, `native/Cargo.lock` | Keep `main`’s Rust workspace, including `castle_snapshot`, and add `castle_runtime` and `castle_desktop`. Resolve dependencies through Cargo from the merged manifests and verify locked builds. Keep GPUI out of generic Linux checks by using an explicit package selection wherever the existing command uses `--workspace`. |
   | `native/xtask/Cargo.toml`, `native/xtask/src/main.rs` | Preserve `main`’s command names, defaults, and target semantics. Give GPUI explicit commands such as `dev gpui`, `build gpui`, `check-gpui`, `test gpui`, and `package-gpui`. Carry over argument forwarding, bundle identity, signing, and zip support. |
   | `README.md`, `native/README.md` | Document the integrated layout, the two browser targets, and the explicit GPUI and Electron workflows. |
   | `examples/library/people/alex_morgan.md` | Reconcile the record edits field by field against the current schema. Run the location-cache check and validate the example library. |

3. Review the automatic merges in `castle_core`, `castle_contracts`, and the architecture checker. Confirm that the runtime uses the merged service APIs, generated contracts still match the Rust schema in `packages/contracts`, and obsolete root app paths have not returned.
4. Run `npm ci`, `cargo xtask check`, `cargo xtask validate-library`, and the explicit GPUI checks on macOS. Smoke-test Electron, GPUI, the Pages viewer under its deployed base path, and the Astro build with its Public snapshot. Confirm the Public output excludes desktop-only data and assets. Keep the integration commit focused on restoring these baselines before starting feature ports.
5. Pin the integrated Electron build as the behavioral reference. For each flow below, record the entry point, inputs, visible states, keyboard behavior, persisted changes, error/recovery behavior, and corresponding Electron tests. Capture reference screenshots where controls or layout affect how the flow works. When newer `main` changes the reference, record the new SHA and update the affected parity cases.

## 2. Port functionality in dependency order

Track each row as open until GPUI passes its comparison with Electron. Use the same Markdown library in separate disposable copies and compare both the visible outcome and persisted files. Treat the Electron routes in `apps/desktop/src/App.tsx`, platform adapters in `apps/desktop/src/platform/`, tests in `apps/desktop/test/`, and shared helpers in `packages/content/` as the starting inventory. Include actions, menus, and dialogs that have no route.

| Order | Scope and Electron reference | GPUI work and acceptance |
| --- | --- | --- |
| 1 | **Shell, routing, and library lifecycle.** Home and shortcuts, navigation history, sidebar modes, settings, menus, context actions, pins, recent notes, and the library chooser. Reference the navigation, library chooser, keyboard shortcut, window chrome, and preference tests. | Extend the existing shell, typed routes, watcher, and chooser. Preserve encoded paths, aliases and redirects, back/forward, focus, shortcuts, and compact sidebar behavior. Open, switch, recover, and relaunch libraries with the same per-library settings and cache isolation. Verify missing folders, stale snapshots, and pending operations across switches. |
| 2 | **Library and reader.** `/library`, `/browse/:sectionId/*`, `/note/*`, built-in Help, note links, assets, outlines, backlinks, navigation, and reading progress. Reference `noteMarkdown`, `noteBacklinks`, `readingProgress`, and `builtInDocumentManifest`. | Extend the existing reader and list/grid views. Cover every supported Markdown construct, anchor, linked asset, empty/error state, and built-in override. Restore the deferred reader parity fixtures using the merged reference. Drive representative flows entirely by keyboard. |
| 3 | **Editing and Search.** Note and folder actions, source/preview, library preferences, command palette, lexical and semantic/hybrid search, and index feedback. Reference `note_source_editor`, `libraryNoteCreation`, `libraryPaths`, `noteSearch`, `indexStatus`, and `searchShadowDiagnostics`. | Complete create, move, rename, delete, and restore wherever Electron offers them. Match preview, undo, validation, revision conflicts, dirty-close, and recovery. Match search filters, result ordering and navigation, shortcuts, index readiness and fallbacks. Compare stored Markdown and verify external edits and overlapping operations preserve user changes. |
| 4 | **Structured workspaces.** Tasks, Calendar, Projects, Stash, People, relationship hierarchy, graph and map, and Castle Actions. Reference the corresponding feature tests and record builders. | Complete Tasks with the inspector/form, planner, list and custom groups, ordering, and keyboard support. Port the other surfaces in vertical slices from route to mutation and refresh. Compare forms, views, filters, status changes, and resulting records, including calendar date behavior, location handling, delete/restore, and error states that Electron exposes. |
| 5 | **Documents and media.** Canvas, Sheets, playlists, and note media. Reference the JSON Canvas, canvas library/media, ODS, sheet library, playlist, and video tests. | Match Canvas file navigation, imports, editing, connections, drag/resize, undo/redo, and atomic autosave, preserving compatible extension fields. Match Sheets navigation, supported ODS operations and calculation behavior, and file round-trips. Match playlist and supported media interactions, asset permissions, and missing-file handling. Open GPUI-written files in Electron to verify compatibility. |
| 6 | **AI and knowledge integrations.** AI chat sidebar, provider configuration, retrieval/citations, audit state, index, and existing CLI/MCP access. Reference the AI privacy, provider, orchestrator, matching, and audit tests. | Match the provider and consent flows, grounding and citations, streaming, cancellation, errors, and audit behavior. Use a fake provider for deterministic comparisons. Confirm that index, CLI, and MCP workflows still work against libraries edited by GPUI. |
| 7 | **Packaged desktop parity.** Identity and signing, native dialogs, clipboard/IME, accessibility, clean-machine startup, and relaunch. Reference the Electron identity, security, and window chrome tests. | Exercise the signed GPUI bundle on each desktop platform supported by the reference release. Verify platform-specific behavior, keyboard focus, assistive technology, accessibility labels and controls, and app identity. Measure startup, large-library refresh, scrolling, and input latency on the same fixtures and hardware used for the Electron baseline. Validate signing, notarization, and clean-machine installation for macOS distribution. |

Run the packaged-app keyboard, accessibility, and latency checks for the existing Library, editor, and Tasks flows early, then repeat them before cutover. Use the shared Rust engine, contracts, snapshots, and session actor for domain logic. For behavior defined only in Electron, capture it in tests before porting it.

### Integration checkpoint

GitHub's `main` was verified at `56726d4` on December 1, 2026. The local
`experiment/gpui-main-integration` branch contains that revision through
merge `1594557`. The local `feat/gpui` implementation branch descends from
that merge. The published `experiment/gpui` still points to `3d0d279`.
GPUI now has Home shortcuts, note history, shared layout
and pin settings, Markdown link and heading navigation, note and folder
creation, folder removal, note moves and renames, indexed search, and
Castle creation actions in the palette. The note reader shows progress
above scrollable notes and exposes a toolbar toggle. It uses Electron's
per-library `reading_progress` setting and defaults to on for older
settings files.
The GPUI View settings menu opens the library chooser and controls the
sidebar, edge auto-hide, visibility for the four configurable workspace
tabs, reading progress, and note outlines. The desktop and Electron
builds share the same per-library settings keys. Markdown Help opens the
shared bundled guide and uses `notes/castle_help.md` when the library
provides an override. The editor creates that file on first edit.
Removing the override restores the bundled guide. View settings lists
Search, Sidebar, and the focus-region shortcuts. F6 and Shift+Left focus
the current sidebar destination when visible, with Home as the fallback
for hidden workspace tabs. Shift+Right restores the prior content focus
when it is still mounted. These shortcuts leave text fields and open
overlays alone. The native application menu routes library switching,
file opening, editing, search, history, help, and window commands through
the existing GPUI actions. Close and Quit use the same dirty-draft prompt
as the window close button. Packaged-app menu and sidebar interaction
checks remain open.

The note reader and Canvas cards share Markdown parsing for nested lists
and quotes, ordered list starting values, read-only checklists, paragraph
line breaks, and strikethrough. Parser fixtures cover these structures,
Setext headings, escaped table pipes, and tilde fences. Resolved note
links in the reader and Canvas show the destination’s section, reading
time, title, and excerpt on hover or keyboard focus. Preview and click
use the same destination lookup for relative and routed Markdown links.
A fixture covers encoded paths, heading fragments, built-in Help,
attachments, and external links. The shared parser also recognizes
angle-bracket autolinks, bare web and email links, balanced link
destinations and optional titles, and multi-backtick code spans. The
fixtures cover URL punctuation, destinations with spaces and parentheses,
and URLs inside code. Reference links and images resolve definitions
throughout the document, including inside lists and quotes. Fixtures
cover forward references, full, collapsed, and shortcut labels, Unicode
case folding, multiline definitions, and the first-definition rule.
Footnotes in the note reader and Canvas cards are numbered by first use.
Each marker jumps to the definition, and each return link focuses its
specific reference. Fixtures cover repeated, nested, and undefined
references, and a headless GPUI window verified both jumps.
The reader and Canvas now use the CommonMark/GFM parser for block and
inline structure. The adapter retains Castle wiki links, UTF-16 backlink
positions, footnote navigation, and soft line breaks. Electron and GPUI
check the same fixtures for table alignment and uneven rows, character
references, inline images, quote continuations, and literal HTML blocks.
A GPUI window test verifies immediate keyboard-focus preview, the
500 ms hover delay, and the 160 ms dismissal delay with hover retention
over the preview card. Packaged side-by-side reader verification remains open.

The note sidebar groups backlink mentions by source and links each
context excerpt to its own occurrence. Opening a mention uses the
reader’s navigation history and scrolls to and focuses the source link.
A fixture compares the rendered links’ UTF-16 anchors with the compiler
output for repeated mentions, Unicode text, nested quotes and lists,
tables, and headings. An isolated GPUI window test verified centering
the target link and activating it with Enter after focus moved. The
packaged sidebar-to-reader flow remains open.

The note reader and Canvas render nested emphasis and strikethrough,
formatted link labels, and inline library images, including linked
images. Fixtures verify Markdown parsing, local image resolution, and
backlink positions inside formatted text. Visible HTTPS raster images
in the reader and Canvas use the same request queue and address checks
as video posters. HTTPS GIF, APNG, and WebP retain their frame delays.
The cache counts every frame. When collecting frames would exceed the
frame or decoded-byte limit, the reader uses the first frame. An isolated
GPUI window test verified that the renderer advances to the next frame.
HTTPS SVG uses the same image queue and renders vector shapes, text,
embedded SVG, and embedded PNG, JPEG, GIF, and WebP image data. It ignores
filesystem and network references. Fixtures cover sizing, opacity, data
formats, and external image references. Local APNG, GIF, and WebP files use
the same animation decoder as HTTPS images. Finite animations preserve the
declared play count and hold their last frame. A GPUI window test verifies
that a finite GIF repeats once and then stops. On macOS, Markdown notes and
Canvas cards play CSS and SMIL animations in local and HTTPS SVGs. WebKit
decodes the SVG as an image with scripts disabled, and GPUI draws its
transparent frames in the same layer as other images. Castle limits playback
to visible images and keeps the native still frame for reduced motion,
unsupported platforms, or capture failures. A macOS smoke test measured
motion in GPUI-rendered frames from a note and a Canvas card. Packaged
image comparisons remain open.

Library folder and note tiles and the note reader now offer context
actions by right-click or Shift+F10. Folder actions include copying the
Castle link, pinning, creating a note in the target folder, and
confirming removal through the existing Trash flow. The folder
background has creation actions. Note actions include copying Castle
and Obsidian links and the record ID, moving, and renaming. The reader
also offers editing and follows the new note ID after a move or rename.
The browser viewer offers Open in new tab. The Electron desktop window
blocks those popups and its external opener accepts only HTTPS and mailto
URLs. Interactive menu verification remains open.

GPUI now keeps workspace and note-heading history within the active
library. The navbar arrows, platform navigation shortcuts, and mouse
navigation buttons traverse it. Revisiting a heading restores its
anchor, and a new destination after going back starts a new branch of
history. Move and rename replace the current note entry. The existing
save and discard checks run before history advances. Navigation input
and focus recovery still need packaged comparison.

The macOS bundle chooses its data directory independently of the
launch directory. Its first launch opens the chooser, an explicit
library can be opened from a parent checkout, and relaunch restores
the last selected library when it is available. A missing selection
returns to the chooser. Tests exercise startup against a disposable library outside
the source checkout. The package command also supports GPUI's
runtime Metal shaders for local builds without Xcode's optional
Metal component. The archive built with that option passed strict
signature and bundle identity checks after extraction. Its executable
links only to macOS system dynamic libraries. Direct startup from the
extracted bundle aborted after a macOS application-services connection
error in the workspace sandbox. Finder launch and interactive checks
remain open. The bundle registers Castle links and Canvas, ODS, and
Markdown document types. OS open requests wait for the active library,
and Finder and the File menu reuse the existing document loaders and
navigation guards. The app keeps one workspace window and reopens it from
the Dock after it is closed. Headless checks cover queued note links and
their heading fragments. LaunchServices delivery still needs packaged
verification.

GPUI Tasks opens an inspector from task cards. The create and edit form
saves the title, description, workflow status, schedule, estimate,
project, people, and tags through the shared Markdown mutation service.
Group and final-deadline tags retain Electron's format. The inspector
can add, complete, and remove checklist items. Task edits check the
revision from the displayed snapshot and preserve the draft if the
source changes. The Tasks workspace now defaults to List, with Board as
an alternate view. Personal and per-project tabs share group, status,
and text filters. The list groups tasks by due date and supports
keyboard selection. Custom groups and view mode use Electron's
per-library settings, and new tasks inherit defaults from the selected
group and workspace. List and Board support dragging before or after a
task and dropping onto a status to append it. Alt+Up or Alt+Down moves
within a status, and Alt+Left or Alt+Right moves to an adjacent status.
The library worker resolves placement against current tasks, including
tasks hidden by filters, and checks the dragged source revision before
saving. The project tabs can create projects through Castle's shared
creation service, group selected projects into folders, rename and
remove folders, and reorder tabs and folder members by dragging.
Project folders and tab order use the same per-library settings as
Electron. Task list rows and board cards now have a GPUI Kit context menu
for opening the source note, copying links and record IDs, editing, setting
status, and moving the task to Trash after confirmation. A GPUI window
test opens the list menu with Shift+F10 and the board menu by right-click,
checks copied references and focus recovery, and saves an edit opened
from the list menu. Packaged verification of the planning flows remains open.

GPUI Calendar includes day, week, month, and year views, scheduled tasks,
recurring events, and event details. Its structured form creates and edits
Markdown events, supports time-range selection, and moves events to Castle
Trash with undo. The native regression test covers duplicate filenames,
revision conflicts, cross-year moves, and trash/restore. Side-by-side
desktop and browser verification remain open, so the parity rows still need
their acceptance checks.
Event context menus open the source note and copy the Castle link,
event details, or record ID.

The Projects workspace is available from the sidebar, search, and the
Create Project action. It includes status and text filters, keyboard
selection, connected tasks, events, and people, a Markdown note preview,
and link and record-ID copying. Right-click or Shift+F10 opens the project
row menu. Opening it selects the row, and its actions open the source
note or copy a reference. Side-by-side interaction testing remains open.

Stash uses the shared native capture action for its multiline composer and
lists filtered captures by local date, with 24 items per page. Its cards
can open notes and external links, copy record references, and move or
rename captures from the inbox. Right-click or Shift+F10 opens the Stash
card menu with these note actions. YouTube captures in macOS GPUI show a
poster and open an inline WebKit player when Play video is selected. The
source link remains available. The app closes the player if filtering,
paging, or a note edit removes the playing capture or video. Live
playback and side-by-side interaction testing remain open.

People now uses the compiled relationship data for Graph, Split, and
Hierarchy views, with search, group and edge filters, and person profiles.
The graph supports zooming, panning, and manual node placement. Profiles
open linked notes, locations, and events. The structured profile editor
saves identity, relationships, location, and Markdown body changes using
revision checks, with confirmation before discarding a draft. The Map view
uses the compiled coordinates for shared address markers and city zones.
It supports pan, zoom, fit, linked profiles, and switching between a
person's locations. The OpenStreetMap basemap loads visible tiles and
caches them locally. The graph layout uses live repulsion and springs,
keeps dragged nodes pinned, and reheats after filter changes. It supports
pause, resume, fit, and zoom. Side-by-side interaction testing remains
open.
Person rows and graph nodes now have context menus for opening source notes,
copying references, and centering the graph on a selected node.

GPUI Canvas lists, opens, and creates managed JSON Canvas files. It can
edit, move, resize, connect, and delete cards, with undo, redo, and
revision-checked autosave. The Electron parser accepted the Atlas fixture
after a native save, including its note anchors and extension fields.
Canvas also opens standalone files and exports to a chosen destination.
Standalone edits stay in memory until export. Connector controls support
labels, sides, arrowheads, colors, and deletion. The Electron parser
accepted a standalone export with edited connector properties. Managed
Canvas imports PNG, JPEG, GIF, WebP, and PDF through the file picker or a
drop onto the canvas. Image cards display an inline preview, and image and
PDF cards open in the system viewer from the library assets directory.
The native runtime test saves and reopens an imported file reference.
The Electron parser and media URL helper resolved a native-written PDF
reference. The media placement tool supports a default-size click, a
drag-sized rectangle with a live preview, and Escape to cancel. Native
tests cover grid snapping, reverse drags, minimum dimensions, and zoomed
coordinates. Text cards and linked note cards render scrollable Markdown.
Double-clicking a note opens the reader at its heading. Double-clicking a
text card edits Markdown in place. Cards support Shift-click and marquee
selection, group movement, duplication with internal connectors, and
eight resize handles. Shift constrains movement or preserves proportions.
Dragging a connector to empty space can create a connected card in one
undo step. The viewport supports pointer-centered zoom, pan, fit to
selection, and macOS trackpad magnification. Canvas remembers the last
managed document for each library. A native macOS window duplicated two
connected cards, autosaved the result, and reopened it on relaunch. The
Electron parser read all four cards, both connectors, and the original
document and connector extension fields.

The macOS Atlas comparison uses the same document, window size, and fit
zoom in both renderers. The native file list, document header, floating
placement tools, zoom controls, and translucent card and group colors
follow the Electron layout. Selection opens a toolbar above the selected
cards or connector. Card and connector properties remain available from
that toolbar. A GPUI interaction test checks that selecting a card
preserves the board bounds.

On macOS, visible link cards use nonpersistent WebKit views. Up to six
pages refresh once per second while the canvas retains pointer input.
A macOS fixture verified that a page changing after load appears in a
subsequent preview. GPUI interaction tests exercise card manipulation,
inline editing, connections, undo, and standalone export. Physical
trackpad input and interactive cross-platform parity remain unverified.

GPUI Sheets has a folder browser for managed ODS files and opens local
workbooks from the native picker or a file drop. Workbook tabs show a
scrollable grid with row and column labels. The reader accepts stored and
DEFLATE ZIP entries, retains typed cells and cached formula values, and
bounds preview expansion to 500 rows and 64 columns per tab. The native
reader opened an Electron-generated ODS archive and its compressed copy.
Cells in workbooks within the preview limits can be edited and cleared.
Managed save uses atomic replacement with revision checks. Export
preserves the original bytes for an unedited workbook. Electron's ODS
parser reopened a native export with edits and recalculated its formula.
GPUI recalculates on open and after cell edits. It supports the
reference's ten worksheet functions, arithmetic, ranges, and error
states, and retains cached values for unsupported formulas loaded from
disk. A shared ODS fixture matched Electron's display values and errors
for 33 expressions. GPUI also supports qualified OpenFormula references
to other worksheets. The grid supports arrow keys, Enter and F2,
clipboard copy and cut, and pasting a tab-separated block as one undoable
change. Undo and redo retain up to 50 workbook states. Truncated
workbooks can be edited within the preview and exported to a separate
file. Tests cover clipboard bounds, batch recalculation, undo history,
and preserving the truncated source. Side-by-side UI verification
remains open.

GPUI folder playlists recognize YouTube links, direct video URLs, and
provider embeds using the same classification cases as Electron. The
folder view includes video tiles and a filterable keyboard queue. Queue
items can open their source in the browser or open the associated note.
The note reader resolves relative library assets and opens indexed
audio, video, and PDF attachments in the system viewer. It reports
missing files and rechecks the resolved path at activation. On macOS,
the AVFoundation player is wired into the direct-video queue and local
note audio and video. It provides pause, seek, mute, and optional queue
advance. The native bridge played a WAV fixture to completion. The
local video smoke tests did not produce frames in this environment.
Playlist selection, autoplay settings, and watched progress are saved
per library in desktop state. Direct media resumes from saved progress
once the player is ready. Tests cover the resume and completion
thresholds, library isolation, and progress history limits. The native
bridge resumed a WAV fixture near its saved seek position. Playlist
tiles and queue rows show YouTube thumbnails and provider posters from
Open Graph or Twitter metadata. Fetches are limited to visible items,
check the destination and resolved IP addresses, and fall back when an
image is unavailable. Tests cover metadata priority, decoding, private
targets, and request deduplication. The workspace could not resolve the
YouTube image host during the live smoke test. The macOS queue can mount
YouTube and provider iframes in a nonpersistent WebKit view. It keeps
reload and browser controls available and removes the view when playback
closes or moves to another entry. A native smoke test covered rejected
URLs, placement, clipping, hiding, and removal. YouTube uses the IFrame
Player API to feed progress and completion into the same queue and
per-library progress store as direct video. Reopening a YouTube entry
starts from its saved position when it qualifies for resume. Automatic
play begins when the player is ready and more than half of it is visible.
Scripted fixtures cover progress, pause, replay, and message validation.
The playlist note panel shows the current video's full Markdown alongside
the player. Close or Escape restores the queue, and Open full note opens
the reader. Filtering the queue keeps the active video visible.
Up, Down, Home, and End move focus through the visible queue and scroll
the focused row into view. Enter or Space activates the focused row.
Moving focus and reselecting the active video preserve the current
playback session.
Playlist tiles and queue rows also expose the source note's context
actions by right-click or Shift+F10.
The Fullscreen control and the F shortcut expand the active playlist
player. F, Escape, or Exit fullscreen restores the queue or note panel
using the same playback session. Tests cover ownership of the window's
fullscreen state, cancellation during entry, and re-entry during exit.
WebKit failed to run its content process in the workspace sandbox.
Packaged fullscreen interactions, live embedded playback, and
cross-platform UI verification remain open.

GPUI Castle chat opens from the navbar and the Castle AI shortcut.
Local retrieval supports explicitly attached notes, opt-in library
search, incremental output, clickable source citations, cancellation,
and in-memory conversation clearing. The runtime checks that citations
and excerpts come from the same library snapshot. When GPUI finds an
installed Codex CLI, the external provider waits for a per-request
system confirmation before retrieving or sending the selected context.
The confirmation defaults to Cancel. A fake provider verified that
denied and cancelled requests never launch it, approved requests use
the selected scope, unknown citation handles stay unlinked, and a
stalled child is stopped. The chat sidebar's Audit view records provider,
outcome, timing, dispatch state, and source, citation, response, and tool
counts in memory. It retains up to 100 finished requests, keeps active
requests when clearing finished entries, and resets on library switch.
The composer supports fuzzy `@` note mentions and the local
`/attach-current`, `/search`, `/summarize`, and `/clear` commands.
Picker navigation stays inside chat, and attaching a note leaves
library-wide search under its separate toggle. Live Codex authentication
and request verification and packaged-app comparisons remain open.

Knowledge Insights opens from View settings in GPUI. The Electron tree
contains the diagnostics component and a render fixture. The GPUI page
shows counts from the active library's search-index generation, entity
statuses, semantic-index availability, and the same session audit as
Castle chat. Refresh retries the current snapshot, and library changes
invalidate the previous result. GPUI prepares the shared on-device model
and publishes the lexical index in the background when a library opens
or changes. Semantic and hybrid runtime requests use the enriched
generation when available and fall back to lexical search. The command
palette requests lexical results, matching the Electron palette.
Knowledge Insights reports model, dimensions, and scheduler metrics.
A deterministic provider test covers fallback, adoption of an enriched
generation without a Markdown edit, publication after an edit, and
shutdown. Knowledge Insights also reports search agreement between the
lexical index and the native fallback ranking. Palette searches compare
the first ten results before folder rows reduce the visible note count.
The window retains aggregate counts in memory. Production model loading
and packaged UI verification remain open.

## 3. Verify and cut over

- **Per feature.** Exercise the normal app entry point and the same fixture in both builds. A parity result covers enabled controls, keyboard interaction, navigation, normal and failure states, and persisted effects. For a write, include validation failure, revision conflict, external changes, interrupted operations, undo or restore where available, and reopening the library.
- **Per integration change.** Run the existing `main` check suite and explicit GPUI build and tests on macOS. Verify the Pages viewer at its base path and Astro’s Public-profile boundaries. Add coverage for GPUI behavior and edge cases that existing checks cannot exercise.
- **Before cutover.** Require evidence for every inventoried Electron flow and supported platform. Exercise the signed bundle against `examples/library` and a representative large library locally. Rehearse recovery from invalid Markdown, missing libraries, stale indexes, external edit conflicts, and interrupted writes. Confirm an existing library opens in GPUI and still opens in the Electron fallback. Require an explicit decision before excluding any reference behavior from the 1:1 target.
- **Cutover.** Once all parity checks pass, make GPUI the default desktop command and distribution target. Retain the last working Electron release and rehearse rollback. Remove Electron-only runtime code in a follow-up that keeps the React viewer, its browser platform adapter, and Astro covered by their own deployment checks.
