# Calendar and note drawing: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Draw on calendar days and notes with the Canvas tools, and keep the drawings.

**Architecture:** The Canvas stroke, tools and toolbar move to `ui/ink`. A generic `ink::Layer<P>` holds strokes pinned to `P`. Each page says where a pin is on the screen (a `Frame`), and the layer paints, erases, undoes and saves. Strokes have IDs, so the app sends "put these, remove those" to the runtime, which owns the files.

**Tech Stack:** Rust, GPUI, GPUI Kit, serde_json, the existing Castle runtime and sync crates.

**Spec:** `docs/superpowers/specs/2026-12-25-calendar-and-note-drawing-design.md`

## Global constraints

- Castle never erases or re-aims a drawing. Only the eraser and Undo remove one.
- Existing Canvas drawing tests pass unchanged, and the Canvas file format does not change.
- Markdown files are never changed by drawing.
- Spacing comes from `self.metrics()` and behavior from `self.policy()`. `cfg(target_os = "ios")` is for platform APIs only.
- Nothing may appear only on hover.
- Files: `castle-drawings/calendar/YYYY-MM.json`, `castle-drawings/notes/<sha256 of note ID>.json`.
- Clippy warnings are errors. Format with `cargo xtask format`.

## Review focus

1. A stroke still being saved when the user changes week, closes the note or quits: it is saved to the page it was drawn on (Tasks 4, 6).
2. A drag that starts on one day and ends on another, or outside the grid: one whole stroke, pinned to the first day (Task 4).
3. A drawing file from a newer Castle, or a damaged one: nothing is lost, and the page still works (Task 2).
4. A note open while sync or another app changes it: ink on unchanged paragraphs stays with them (Task 7).
5. An event form, popover or note menu open when drawing is turned on: it closes or stays usable, and never sits under the input layer (Tasks 4, 6).

### Task 1: Share the ink tools

**Files:** Create `ui/ink.rs`, `ui/ink/mark.rs` (moved), `ui/ink/tools.rs` (from `canvas/drawing/toolbar.rs`). Modify `ui/canvas/drawing.rs` and its submodules, `ui/mod.rs`.

**Produces:**
- `ink::{Mark, Kind, Position, Tool, ERASER_RADIUS}`
- `ink::Tools { tool: Option<Tool>, pen, highlighter, styles_open }` with `draw(&self, kind, zoom, start) -> Mark` and `close()`
- `ink::Action { Tool(Tool), Palette, Color(u32), Weight(usize) }` and `Tools::apply(&mut self, Action)`
- `ink::toolbar(&Tools, prefix, ToolbarLayout, act: impl Fn(Action, &mut Window, &mut App)) -> Div`

- [ ] Move the code. Canvas keeps its own anchoring, storage and element IDs.
- [ ] `cargo test --locked -p castle-app canvas` passes with no test edited. Commit.

### Task 2: Drawing files

**Files:** Create `castle_core/src/drawings.rs`. Modify `castle_core/src/{lib,service,source_storage}.rs`, `service/writes.rs`, `service/trash.rs`, `castle_runtime/src/lib.rs`.

**Produces:**
- `DrawingPage::{Calendar(String), Note(String)}`
- `DrawingFile { strokes: Vec<Value>, .. }`, `DrawingChange { put: Vec<Value>, remove: Vec<String> }`
- `LibraryClient::{drawings(page), edit_drawings(page, change), save_note(input, change)}`

- [ ] Tests, then code:
  - `drawings_put_replace_and_remove_strokes_by_id`
  - `strokes_from_a_newer_castle_survive_an_edit`
  - `a_damaged_drawing_file_is_reported_and_left_alone`
  - `a_note_and_its_moved_ink_are_saved_together_or_not_at_all`
  - `trashing_and_restoring_a_note_or_folder_keeps_its_ink`
  - `a_new_note_under_a_trashed_name_has_no_ink`
  - `drawing_does_not_recompile_the_library`
- [ ] Trashed ink waits in `castle-drawings/trash/<sha256 of trash ID>/`. Commit.

### Task 3: Sync

**Files:** `castle_sync/src/drawings.rs` (new), `castle_sync/src/lib.rs`, `castle_project/src/sync.rs`, `castle_server/src/store.rs`, `castle_server/tests/replicas.rs`, `docs/cloud-sync.md`.

**Produces:** `castle_sync::drawing_identity(path: &str) -> Option<String>`: the first 32 hex digits of a digest of the path, for `castle-drawings` and everything in it.

- [ ] Tests, then code:
  - `strokes_added_on_both_sides_are_kept_and_erasing_wins`
  - `two_devices_can_start_the_same_drawing_file_offline`
  - `an_erased_stroke_does_not_return_after_sync`
  - `a_drawing_file_can_be_deleted_and_started_again`
  - `a_server_that_refuses_a_shared_identity_gets_an_ordinary_new_file`
- [ ] Commit.

### Task 4: Draw on Day and Week

**Files:** Create `ui/ink/layer.rs`, `ui/calendar/ink.rs`, `ui/calendar/ink/tests.rs`. Modify `ui/calendar.rs`, `calendar/{transition,phone}.rs`.

**Produces:**
- `ink::Frame { origin: Point<Pixels>, scale: (f64, f64), clip: Bounds<Pixels> }`
- `ink::Layer<P>` with `load`, `begin`, `extend`, `finish -> Option<DrawingChange>`, `undo`, `redo`, `paint`
- `calendar::ink::Pin { view, strip: Heading | AllDay | Hours | Cell, date }`

Sideways units are thousandths of the column width. In Hours, vertical units are minutes. Elsewhere they are pixels.

- [ ] Tests, then code:
  - `ink_returns_to_the_same_day_and_time_at_another_window_size`
  - `day_and_week_keep_their_own_ink`
  - `a_stroke_across_days_stays_whole_and_belongs_to_the_first`
  - `drawing_makes_no_event_and_ink_blocks_no_clicks_afterwards`
  - `moving_or_deleting_an_event_leaves_ink_where_it_was`
  - `undo_redo_and_erase_are_saved`
  - `changing_week_mid_save_keeps_the_stroke`
  - `hour_ink_scrolls_beneath_the_headings`
  - `turning_drawing_on_closes_an_open_event`
- [ ] Commit.

### Task 5: Draw on Month, touch and phone

**Files:** `calendar/{month,ink,phone}.rs`, tests as above.

- [ ] Tests, then code:
  - `month_ink_keeps_its_distance_from_the_top_when_cells_grow`
  - `a_day_at_a_month_edge_carries_its_ink_into_both_months`
  - `one_finger_draws_on_the_phone_calendar`
- [ ] Commit.

### Task 6: Draw on notes

**Files:** Create `ui/note_editor/ink.rs`, `note_editor/tests/ink.rs`. Modify `note_editor.rs`, `note_editor/{surface,session,touch}.rs`, `ui/mod.rs`.

**Produces:** `note_editor::ink::Pin::{Header, Text { block, cell, offset }, Block { block }}`. Live pins hold a `BlockId`. Saved pins hold the block's index.

- [ ] Tests, then code:
  - `an_underline_follows_its_word_when_the_page_gets_narrower`
  - `rewriting_words_leaves_the_ink`
  - `drawing_selects_no_text_and_does_not_edit_the_note`
  - `undo_steps_through_strokes_only_while_drawing`
  - `ink_on_the_title_and_on_an_image_returns_after_reopening`
  - `leaving_the_note_keeps_the_last_stroke`
- [ ] Commit.

### Task 7: Keep note ink with its paragraph

**Files:** `note_editor/{ink,session}.rs`, `note_editor.rs`.

- [ ] Tests, then code:
  - `a_paragraph_added_above_takes_the_ink_below_with_its_text`
  - `undoing_that_paragraph_moves_the_ink_back`
  - `deleting_a_paragraph_leaves_its_ink_in_that_place`
  - `an_outside_change_keeps_ink_on_unchanged_paragraphs`
- [ ] Commit.

### Task 8: Verify

- [ ] `cargo xtask check` passes.
- [ ] Draw in the real app on a copy of the example library: Week, Month, a note; restart; resize.
- [ ] Update `crates/castle_app/README.md` and `ARCHITECTURE.md`. Commit.
