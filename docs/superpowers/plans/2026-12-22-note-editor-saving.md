# Note Editor Saving Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Edits in the new note view are saved by themselves, survive leaving the note and closing the app, and never overwrite a version that came from somewhere else.

**Architecture:** `Saving` is a plain state machine that knows revisions, times and what is unsaved, and nothing about GPUI or files. `CastleApp` owns the open `NoteEditor` and carries out what `Saving` asks for: it writes the document on a background thread and sends it through the existing `save_source`. Everything that leaves a note goes through one function that saves first and then goes on.

**Tech Stack:** Rust 2024, `gpui` 0.3.0, `gpui-kit` 1.1.0, `castle_core::EditorState`, `castle_runtime::LibraryClient`.

**Spec:** `docs/superpowers/specs/2026-12-22-unified-note-editor-design.md`, the saving half of stage 4. The title and properties follow in their own plan. Builds on `2026-12-22-note-editor-editing.md`.

## Global Constraints

- "The current editor stays in place until the last stage." The new view shows only with `CASTLE_NOTE_EDITOR=1`. Without it, saving, leaving and closing work exactly as they do now.
- "Opening a note and leaving it writes nothing."
- "Castle saves one second after you stop typing, and at least every ten seconds during continuous typing."
- "It also saves at once on ⌘S, leaving the note, switching libraries, closing the window, quitting, and when the app moves to the background on iPhone and iPad."
- "Typing continues during a save. Edits made meanwhile go into the next one."
- "Leaving a note no longer asks about unsaved changes. Navigation waits for the save, and stays on the note only if the save fails."
- "What is written is read back before it is saved. If it would not look the same, the bar says so and the last good file stays until you choose to save anyway."
- "Castle's own saves come back as change events too. They must not reset the cursor, selection or undo history."
- "The status is quiet: nothing while saved, a small “Saving…” only when a save takes more than a second, and a bar above the note when something needs a decision."
- `AGENTS.md`: GPUI Kit buttons, spacing from `self.metrics()`, no layout by platform, behavior-named tests.
- Another session edits this checkout. Re-read a shared file before editing it, change only the lines a task names, stage only this plan's own lines, and never reformat other files.
- Run the app on a copy of `examples/Library.castle`, never on the original.

Out of scope: the title, tags and properties, and a new note opening with the cursor in it (next plan); replacing the old editor (stage 7).

## Review Focus

1. **Typing while a save is on its way** and then leaving at once: the last characters are in the file.
2. **The file changes elsewhere while a save is on its way:** neither version is lost, and the bar asks.
3. **A save fails** (disk full, project busy) and the person quits: the app asks before throwing the text away.
4. **Switching quickly between notes** never writes one note's text into another's file.
5. **A note that is deleted or moved elsewhere while it is open** with unsaved edits keeps its text on screen.

## Decisions this plan makes

- **Leaving waits for the save** and then goes where the person was going. A second click elsewhere while waiting replaces the first destination.
- **Taking in another version** keeps the caret in the same block and at the same place when that block is unchanged, and at the start of the changed part otherwise. The page does not scroll.
- **Undo after another version was taken in** brings the earlier text back and saves it, as any edit does.
- **Keep both** saves a file named `<name> (my version).md` beside the note, with a number when that exists, and then takes in the other version. An explicit `id` in the copy is replaced, because two notes cannot share one.
- **Keep mine** saves over the version that the bar showed. If the file has changed again since, the bar asks again.
- **Losing the window's focus** counts as leaving: it saves at once. This also covers moving to the background on iPhone and iPad.
- **A note that would not read back the same** is not autosaved. The bar offers "Save anyway".
- The open note is loaded through `read_source` off the main thread. Until it arrives, the page shows the header alone.

## Files

| File | Responsibility |
| --- | --- |
| `crates/castle_core/src/note_document/editing.rs`, `editing/history.rs` | `take_in`: another version as one undoable edit |
| `crates/castle_core/src/service.rs` | `save_copy` |
| `crates/castle_runtime/src/lib.rs` | `save_copy` on the client |
| `crates/castle_app/src/ui/note_editor/saving.rs` | `Saving`, the state machine |
| `crates/castle_app/src/ui/note_editor/session.rs` | `CastleApp`'s side: opening, saving, leaving, changes from elsewhere |
| `crates/castle_app/src/ui/note_editor/bar.rs` | The bar above the note and the quiet status |
| `ui/mod.rs`, `ui/editor.rs`, `ui/app_menu.rs`, `ui/note_placement.rs`, `ui/trash.rs` | One call each into `session.rs` |

---

### Task 1: Take in another version of a note

**Files:**
- Modify: `crates/castle_core/src/note_document.rs`, `note_document/editing.rs`, `editing/history.rs`
- Test: `note_document/editing/tests.rs`

**Interfaces:**
- Produces: `EditorState::take_in(&mut self, other: NoteDocument)`; `NoteDocument::set_frame(&mut self, other: &NoteDocument)`, private to the crate, for what surrounds the blocks (`head`, `tail`, `ending`, `ends_open`).

- [ ] **Step 1: Write the failing tests:**
  - `another_version_replaces_only_what_differs`: taking in a version with one changed paragraph reports one change of one block; blocks that are the same keep their `BlockId`.
  - `the_caret_stays_where_it_was`: with the caret in an unchanged block before, after and inside the changed part.
  - `undo_brings_back_the_version_before`, including changed frontmatter, line endings and the trailing newline; `redo` returns to the other version; `write()` is equal byte for byte in both directions.
  - `taking_in_the_same_text_changes_nothing`, and adds no undo step.
  - Property test `any_version_can_be_taken_in`: for two random notes `a` and `b` from the existing generators, `state(a).take_in(read(b))` writes `b` exactly, and undo writes `a` exactly.
- [ ] **Step 2: Run them.** `cargo test -p castle-core take`. Expected: fail to compile.
- [ ] **Step 3: Implement.** Compare blocks by their original lines, or by content where a block was edited. Skip the common start and end, swap the middle in one `step`, and give the new blocks fresh ids. `Step` gains an optional frame that is swapped together with its changes.
- [ ] **Step 4: Run them again,** then all `note_` tests and 60,000 release cases of the new property. Expected: pass.
- [ ] **Step 5: Commit** "Take in another version of a note as one edit".

### Task 2: Decide when and what to save

**Files:**
- Create: `ui/note_editor/saving.rs`

**Interfaces:**
- Produces:

```rust
pub(super) struct Saving { /* revision, source_file, edit counts, times, phase */ }

pub(super) enum Phase {
    Quiet,
    /// The last save did not work.
    Failed(String),
    /// The file would not show what is on the screen.
    Unfaithful,
    /// Another version is in the file.
    Changed(SourceDocument),
    Deleted,
}

/// One save on its way. `edits` is what it contains.
pub(super) struct Ticket { pub(super) edits: u64, pub(super) revision: String, pub(super) source_file: String }

pub(super) enum Seen { Nothing, TakeIn(SourceDocument), Asks }

impl Saving {
    pub(super) fn new(document: &SourceDocument) -> Self;
    pub(super) fn edited(&mut self, now: Instant);
    pub(super) fn is_unsaved(&self) -> bool;
    /// When the next save is due by itself. `None` while one is on its way, while nothing is unsaved, or while the bar asks something.
    pub(super) fn due(&self) -> Option<Instant>;
    /// `None` if nothing is unsaved or a save is on its way.
    pub(super) fn begin(&mut self, now: Instant) -> Option<Ticket>;
    pub(super) fn finish(&mut self, ticket: Ticket, result: Result<String, String>) ;
    pub(super) fn unfaithful(&mut self, ticket: Ticket);
    /// What stands in the file now, or `None` if it is gone.
    pub(super) fn seen(&mut self, found: Option<SourceDocument>) -> Seen;
    pub(super) fn keep_mine(&mut self, now: Instant);
    pub(super) fn save_anyway(&mut self, now: Instant);
    pub(super) fn is_slow(&self, now: Instant) -> bool;
}
```

- [ ] **Step 1: Write the failing tests** (plain `#[test]`, times passed in):
  - `opening_and_leaving_saves_nothing`; `saves_a_second_after_the_last_edit`; `saves_every_ten_seconds_while_typing`.
  - `edits_during_a_save_go_into_the_next_one`, with the revision that the first one returned.
  - `its_own_save_is_not_a_change_from_elsewhere`, also when the event arrives before the reply.
  - `another_version_is_taken_in_when_nothing_is_unsaved`, `another_version_asks_when_something_is`, `nothing_is_saved_while_it_asks`.
  - `another_version_during_a_save_asks_after_it_fails`: `finish` with a revision conflict asks for the file again instead of reporting a failure.
  - `keep_mine_saves_over_the_version_that_was_shown`; `a_failed_save_is_tried_again_after_the_next_edit`; `a_moved_file_is_saved_where_it_is_now`; `a_deleted_file_asks_only_when_something_is_unsaved`.
- [ ] **Step 2: Run them.** Expected: fail to compile.
- [ ] **Step 3: Implement.** Constants `PAUSE = 1 s`, `LONGEST = 10 s`, `SLOW = 1 s`. A change seen during a save is kept and judged in `finish`.
- [ ] **Step 4: Run them again.** Expected: pass.
- [ ] **Step 5: Commit** "Decide when a note is saved".

### Task 3: Open and save notes in the app

**Files:**
- Create: `ui/note_editor/session.rs`
- Modify: `ui/note_editor.rs`, `ui/mod.rs` (a field `open_note: Option<OpenNote>`, its reset where `editor` is reset), `ui/editor.rs` (`save_note` calls `save_open_note` first)

**Interfaces:**
- Consumes: `Saving`, `LibraryClient::{read_source, save_source}`, `NoteDocument::try_write`.
- Produces: `struct OpenNote { note_id, epoch, editor: Option<Entity<NoteEditor>>, saving: Saving, then: Option<Leave>, timer: Option<Task<()>> }`; `CastleApp::save_open_note(&mut self, cx)`; `NoteEditor` emits `NoteEdited`.

- [ ] **Step 1: Write the failing GPUI tests** with a real library in a temporary directory:
  - `typing_is_saved_after_a_pause`: type, advance the clock one second, wait for the runtime; the file holds the text, and unedited lines are byte-identical.
  - `opening_a_note_writes_nothing`: the file's bytes and modification time stay the same.
  - `cmd_s_saves_at_once`; `losing_focus_saves_at_once`.
  - `typing_goes_on_during_a_save`: caret, selection and undo survive the save's own change event.
  - `a_note_that_would_read_back_differently_is_not_saved`, using a stub for the check.
- [ ] **Step 2: Run them.** Expected: fail.
- [ ] **Step 3: Implement.** Clone the document on the main thread, write and check it on the background executor, then call `save_source` there. Compare epoch and note id when the result arrives. Remove the "changes are not saved" line.
- [ ] **Step 4: Run them again.** Expected: pass.
- [ ] **Step 5: Commit** "Save notes while they are edited".

### Task 4: Save before leaving

**Files:**
- Modify: `ui/note_editor/session.rs`, `ui/mod.rs` (`navigate_workspace`, `begin_library_switch`, `on_app_quit`), `ui/editor.rs` (`may_close`), `ui/app_menu.rs` (`prepare_window_close`), `ui/note_placement.rs`, `ui/trash.rs`

**Interfaces:**
- Produces: `enum Leave { Navigate(Navigation), Library(PathBuf), Close { quit: bool }, Place(PlacementKind), Remove }`; `CastleApp::save_then(&mut self, then: Leave, window: Option<&mut Window>, cx) -> bool`, which returns `true` when nothing is unsaved and the caller can go on.

- [ ] **Step 1: Write the failing GPUI tests:**
  - `leaving_a_note_saves_it_first`: type and follow a link at once; the other note opens and the file holds the last character.
  - `leaving_during_a_save_saves_the_rest_too`; `the_last_destination_wins`.
  - `a_failed_save_keeps_the_note_open`, with the reason in the bar and the text still there.
  - `closing_the_window_saves_first`; `closing_after_a_failed_save_asks`; `switching_libraries_saves_first`.
  - `moving_and_deleting_save_first`.
  - `quick_switching_never_mixes_notes`: 30 switches between two notes with typing in each; each file holds only its own text.
  - `without_the_setting_leaving_works_as_before`.
- [ ] **Step 2: Run them.** Expected: fail.
- [ ] **Step 3: Implement.** GPUI gives quitting only a moment, so `on_app_quit` saves on the calling thread as a last resort. The normal way out is `prepare_window_close`.
- [ ] **Step 4: Run them again,** then `cargo xtask check-gpui`. Expected: pass.
- [ ] **Step 5: Commit** "Save a note before leaving it".

### Task 5: Changes from elsewhere

**Files:**
- Create: `ui/note_editor/bar.rs`
- Modify: `ui/note_editor/session.rs`, `ui/mod.rs` (one call where content changes are applied), `crates/castle_core/src/service.rs`, `crates/castle_runtime/src/lib.rs`

**Interfaces:**
- Consumes: `EditorState::take_in`, `Saving::seen`.
- Produces: `CastleService::save_copy(&mut self, note_id: &str, markdown: &str) -> Result<SaveSourceResult>`, the same on `LibraryClient`; `CastleApp::check_open_note(&mut self, cx)`.

- [ ] **Step 1: Write the failing tests.** In `castle-core`: `a_copy_gets_a_free_name_and_its_own_id`, for a note with and without an explicit `id`, and when `(my version)` exists already. With GPUI:
  - `another_version_appears_in_place`: caret, scroll position and undo as decided above.
  - `unsaved_edits_and_another_version_ask`: the bar offers "Keep mine", "Use the other version" and "Keep both", and nothing is written until one is chosen.
  - One test for what each of the three does to the files and the page.
  - `a_note_deleted_elsewhere_offers_to_save_it_as_new`; `a_note_moved_elsewhere_goes_on_saving`.
  - `save_anyway_writes_the_note`; `a_slow_save_says_so`.
- [ ] **Step 2: Run them.** Expected: fail.
- [ ] **Step 3: Implement.** On every content change, read the open note's source in the background and hand it to `Saving::seen`. The bar is a row above the list with Kit buttons and an alert role.
- [ ] **Step 4: Run them again,** then `cargo xtask test native` and `cargo xtask check-gpui`. Expected: pass.
- [ ] **Step 5: Commit** "Handle notes that change elsewhere".

### Task 6: Measure and look

- [ ] **Step 1: Measure** in a release build on a 10,000-line note: typing during saves keeps the 95th percentile at 8 ms or less, and handing a save to the background takes 5 ms or less on the main thread.
- [ ] **Step 2: Look at it:** the bar in its five forms, on a Mac and at phone width.
- [ ] **Step 3: Try it by hand** on a copy of the example library: edit a note in Castle while a script edits the same file.
- [ ] **Step 4: Write "Saving result"** in the spec and commit.
- [ ] **Step 5: Final review** by one fresh reviewer, one fix pass, then report to Patryk.
