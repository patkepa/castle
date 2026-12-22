# Note Editor Editing Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A note can be edited in the view it is read in: typing, selection, undo, formatting, lists and the clipboard, on top of `NoteDocument`.

**Architecture:** Everything an edit does lives in `EditorState`, which knows nothing about GPUI: it holds the document, the selection and the undo history, and every change goes through one reversible operation that swaps a run of blocks. `NoteEditor` is the GPUI view around it. It draws one row per block with GPUI Kit's `editor_host`, turns keys, mouse and composed text into `EditorState` calls, and paints the caret and selection.

**Tech Stack:** Rust 2024, `gpui` 0.3.0, `gpui-kit` 1.1.0 (`base::text::editor_host`), `unicode-segmentation`, `castle_core::NoteDocument`.

**Spec:** `docs/superpowers/specs/2026-12-22-unified-note-editor-design.md`, stage 3 of "Order of work". Builds on `2026-12-22-note-editor-foundation.md`.

## Global Constraints

- "The current editor stays in place until the last stage, so Castle is usable throughout." The new view shows only when Castle is started with `CASTLE_NOTE_EDITOR=1`. It does not save until stage 4, and says so in a line above the note.
- "Markdown typed into a note becomes formatting immediately, and its symbols disappear."
- "⌘Z straight after a conversion restores the typed symbols, which then stay as ordinary text. Another ⌘Z continues through earlier edits."
- "Nothing converts inside code."
- "Typing in a 10,000-line note never drops below 60 frames per second on a Mac in a release build."
- "The page keeps the current reader's fonts, sizes, colors, spacing."
- `AGENTS.md`: GPUI Kit for new standard controls, spacing from `self.metrics()`, behavior from `self.policy()`, no layout by platform, `snake_case`, behavior-named tests.
- `castle_app` uses `castle_core` only through `castle_runtime`.
- Re-read a shared file before editing it, change only the lines a task names, and never restore or reformat other files: another session edits this checkout. Format with `rustfmt --edition 2024` on this plan's files only, never on `lib.rs`, `ui/mod.rs` or `ui/notes.rs`.
- Run the app on a copy of `examples/Library.castle`.
- Commit each finished task, staging only this plan's own lines.

Out of scope, for later plans: saving, title and properties (stage 4); the insert menu, `[[` search, link editing, image insertion, table and code menus, find (stage 5); touch (stage 6).

## Review Focus

1. **Undo after a mix of typing, conversions and structure changes** returns to the opened file byte for byte. (Task 1, Task 4)
2. **Deleting a selection that covers something invisible**, such as a link definition, keeps it. (Task 2)
3. **Pasting a whole note copied from another app**, with frontmatter, Windows line endings and a trailing newline: nothing disappears and no stray empty block appears. (Task 6)
4. **Typing with an input method in the middle of bold text or right before a link** does not lose the formatting or trigger a conversion while composing. (Task 4, Task 8)
5. **An empty note** can be clicked and typed into. (Task 2, Task 8)

## Decisions this plan makes

- **Undo steps:** typing in one place forms one step until the caret moves, another kind of edit happens, or a second passes. Every conversion is its own step.
- **Enter** at the end of a heading starts a paragraph; inside a heading it splits it into two headings; at the start of a block with text it adds an empty block above. In code it keeps the line's indentation, and on an empty last line it leaves the block. In a table it moves to the cell below. A new checklist item is unchecked.
- **Enter on an empty nested item** moves it out one level. On a top-level one it becomes a paragraph.
- **Shift+Enter** in a heading or table cell acts like Enter, because Markdown has no line break there.
- **Backspace before a divider's follower** removes the divider. Before a block that cannot be joined (code, table, literal Markdown), it moves the caret into it, unless the current block is empty, which is then removed.
- **Tab** makes an item the child of the item before it, with everything in it. The first item of a list cannot be indented.
- **Numbered lists** that counted up keep counting up after an edit. Lists that repeat one number keep repeating it.
- **After a typed format closes**, such as `**bold**`, the next character is plain. Typing at the end of existing bold text stays bold.
- **Copy** gives Markdown for the selection. Part of one paragraph gives just that text with its formatting and no line ending.
- **Paste** joins a first and last pasted paragraph to the text around the caret and puts everything else between them, inside the same list item or quote.

## Files

| File | Responsibility |
| --- | --- |
| `crates/castle_core/src/note_document.rs` | Gains `splice`, `new_block`, `read_fragment` |
| `crates/castle_app/src/ui/note_editor.rs` | Module root: `NoteEditor`, its actions and key bindings |
| `ui/note_editor/state.rs` | `EditorState`, `Position`, `Selection`, text edits |
| `ui/note_editor/state/history.rs` | Undo steps |
| `ui/note_editor/state/structure.rs` | Enter, Backspace, Tab, block types, numbering |
| `ui/note_editor/state/conversions.rs` | Typed Markdown to formatting |
| `ui/note_editor/state/clipboard.rs` | Copying and pasting |
| `ui/note_editor/state/tests.rs` | All state tests |
| `ui/note_editor/blocks.rs` | One block to a drawn row |
| `ui/note_editor/surface.rs` | Caret, selection, geometry, input method |
| `ui/note_editor/proof.rs` | Deleted in Task 7 |

---

### Task 1: Reversible document changes

**Files:**
- Modify: `crates/castle_core/src/note_document.rs`, `note_document/read.rs`
- Test: `crates/castle_core/src/note_document/tests.rs`

**Interfaces:**
- Produces:

```rust
impl NoteDocument {
    /// A block that is not in the document yet.
    pub fn new_block(&mut self, containers: Vec<Container>, content: Content) -> Block;
    /// Swaps the blocks in `range` for `blocks` and returns what was there.
    /// Unlike `remove`, leaves the neighbors alone.
    pub fn splice(&mut self, range: Range<usize>, blocks: Vec<Block>) -> Vec<Block>;
    pub fn index_of(&self, id: BlockId) -> Option<usize>;
    /// Reads part of a note, so a leading `---` is a divider, not frontmatter.
    pub fn read_fragment(source: &str) -> Self;
}
impl Block {
    /// The text of a paragraph, heading or table cell.
    pub fn text_at(&self, cell: Option<(usize, usize)>) -> Option<&Text>;
    pub fn text_at_mut(&mut self, cell: Option<(usize, usize)>) -> Option<&mut Text>;
}
```

- [ ] **Step 1: Write the failing tests.**
  - `swapping_blocks_back_restores_the_file`, a proptest over `markdown_soup()`: clone the blocks in a random range, splice in `new_block(vec![], Paragraph("x"))`, splice the clones back, and `write()` equals the source.
  - `reads_a_fragment_that_starts_with_a_divider`: `read_fragment("---\na: 1\n---\n")` has a `Divider` first and `read(..)` has none.
  - `reads_text_from_a_table_cell`: `text_at(Some((1, 0)))` of `| a |\n|-|\n| b |\n` is `b`, and changing it through `text_at_mut` writes `| a |\n|-|\n| c |\n`.
- [ ] **Step 2: Run them.** `cargo test -p castle-core note_document` — expected: do not compile, the functions are missing.
- [ ] **Step 3: Implement.** `insert` becomes `new_block` plus `splice`. An index past the end panics, like `Vec::splice`.
- [ ] **Step 4: Run them again,** then 20,000 cases per property with `.superpowers/sdd/2026-12-22-note-editor-foundation/deep.sh 5000`. Expected: all pass.
- [ ] **Step 5: Commit** "Let note blocks be swapped and restored".

### Task 2: Selection, typing and undo

**Files:**
- Create: `ui/note_editor/state.rs`, `state/history.rs`, `state/tests.rs`
- Modify: `ui/note_editor.rs`, `castle_runtime/src/lib.rs` (re-exports, if any are missing)

**Interfaces:**
- Consumes: Task 1.
- Produces:

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position { pub block: BlockId, pub cell: Option<(usize, usize)>, pub offset: usize }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection { pub anchor: Position, pub head: Position }

pub struct EditorState { /* document, selection, history, pending marks */ }
impl EditorState {
    pub fn new(document: NoteDocument) -> Self;
    pub fn document(&self) -> &NoteDocument;
    pub fn selection(&self) -> Selection;
    pub fn select(&mut self, selection: Selection);       // ends the undo step
    pub fn select_all(&mut self);
    pub fn text_of(&self, position: Position) -> &str;    // also code and literal blocks
    /// Start and end in document order.
    pub fn range(&self) -> (Position, Position);
    pub fn insert(&mut self, text: &str, now: Instant);   // replaces the selection
    pub fn delete(&mut self, to: Position);               // from the caret, or the selection
    pub fn undo(&mut self) -> bool;
    pub fn redo(&mut self) -> bool;
    /// Blocks changed since the last call, as index ranges before and after.
    pub fn take_changes(&mut self) -> Vec<(Range<usize>, usize)>;
    /// Stops at the same characters, words and blocks as the caret does.
    pub fn next(&self, from: Position, unit: Unit, forward: bool) -> Position;
}
pub enum Unit { Character, Word, Block, Document }
```

- [ ] **Step 1: Write the failing tests.** Use a helper `state(source_with_|)` that reads a note and puts the caret at `|`, or the selection between two `|`, and `show(&state)` that writes it back with the marks. Tests:
  - `typing_replaces_the_selection`: `a |b| c` + `x` → `a x| c`.
  - `deleting_across_blocks_joins_what_is_left`: `# He|ad\n\ntext\n\nmo|re` → `# He|re`.
  - `deleting_keeps_hidden_blocks`: `a|a\n\n[foo]: /y\n\nb|b` → the definition is still in the written note.
  - `typing_becomes_one_undo_step_until_it_pauses`: `ab` typed at once, `c` 1.5 s later: two undos, `ab` then empty.
  - `undo_restores_the_selection_and_the_file`: a random sequence of 1 to 20 inserts, deletes and selections over `markdown_soup()`, then undo until it returns `false`: `write()` equals the source. Redo to the end gives the last state again.
  - `moves_by_characters_words_and_blocks`: `a👩‍👩‍👧é b` by character, `one two, three` by word, across a divider and a hidden block by character.
  - `types_into_an_empty_note`: `NoteDocument::read("")` accepts `x` and writes `x\n`.
  - `reports_which_blocks_changed`.
- [ ] **Step 2: Run them.** `cargo test -p castle-app note_editor::state` — expected: do not compile.
- [ ] **Step 3: Implement.** Every change is `apply(range, blocks, selection)`, which splices, pushes a `Step { index, removed, inserted, before, after }` and records the change. An empty document gets one empty paragraph that `write()` drops. An atom (`U+FFFC`) counts as one character and is deleted whole.
- [ ] **Step 4: Run them again.** Expected: pass.
- [ ] **Step 5: Commit** "Edit note text with selection and undo".

### Task 3: Enter, Backspace, Delete and Tab

**Files:**
- Create: `state/structure.rs`

**Interfaces:**
- Produces:

```rust
impl EditorState {
    pub fn enter(&mut self);
    pub fn line_break(&mut self);
    pub fn backspace(&mut self, unit: Unit);
    pub fn delete_forward(&mut self, unit: Unit);
    /// `false` when Tab has nothing to do here.
    pub fn indent(&mut self, outdent: bool) -> bool;
    pub fn set_block(&mut self, kind: BlockKind);         // every selected block
    pub fn toggle_checked(&mut self, block: BlockId);
}
pub enum BlockKind { Paragraph, Heading(u8), Bullets, Numbers, Checklist, Quote, Code }
```

- [ ] **Step 1: Write the failing tests,** table-driven as `(before, after)`, one test per key:
  - `enter_continues_the_block_it_is_in`: `a|b` → `a\n\n|b`; `# a|` → `# a\n\n|`; `# a|b` → `# a\n\n# |b`; `- [x] a|` → `- [x] a\n- [ ] |`; `1. a|\n2. b` → `1. a\n2. |\n3. b`; `1. a|\n1. b` → `1. a\n1. |\n1. b`; `> a|` → `> a\n>\n> |`; `|a` → `\n\n|a` with the caret still before `a`.
  - `enter_on_an_empty_line_leaves_the_list_or_quote`: `- a\n- |` → `- a\n\n|`; `- a\n  - |` → `- a\n- |`; `> a\n>\n> |` → `> a\n\n|`.
  - `enter_in_code_keeps_the_indentation_and_leaves_from_an_empty_last_line`.
  - `backspace_first_removes_the_formatting_then_joins`: `# |a` → `|a`; `- |a` → `|a`; `> |a` → `|a`; `b\n\n|a` → `b|a`; `- b\n- |a` → `- b\n\n|a`, then `- b|a`; `a\n\n---\n\n|b` → `a\n\n|b`; `` ```\nx\n```\n\n|b `` leaves the text and puts the caret after `x`.
  - `tab_moves_an_item_with_everything_in_it`: `- a\n- |b\n  - c` → `- a\n  - |b\n    - c`, and Shift+Tab reverses it to the same bytes; `- |a` → unchanged and `false`; a selection over three items moves all three.
  - `shift_enter_adds_a_line_break`, `changes_the_type_of_every_selected_block`, `ticks_a_box_without_moving_the_caret`.
  - `every_structure_change_can_be_undone`: 1 to 20 random calls of all public edits over `markdown_soup()`, undo all, `write()` equals the source; and after the edits, reading what was written gives the same document, apart from empty paragraphs.
- [ ] **Step 2: Run them.** Expected: do not compile.
- [ ] **Step 3: Implement.** The blocks inside an item are the run after it whose containers continue it. Fix `first` flags with the same rule as `NoteDocument::remove`. Renumber only the list that was touched.
- [ ] **Step 4: Run them again.** Expected: pass.
- [ ] **Step 5: Commit** "Handle Enter, Backspace and Tab in every note block".

### Task 4: Typed Markdown becomes formatting

**Files:**
- Create: `state/conversions.rs`

**Interfaces:**
- Consumes: `EditorState::insert`, `set_block`.
- Produces: `EditorState::typed(&mut self, text: &str, now: Instant)`, which inserts and then converts. Pasting and composing call `insert`, which never converts. `EditorState::enter` converts a line of three backticks or `---` first.

- [ ] **Step 1: Write the failing tests:**
  - `converts_block_markdown_after_its_space`: `# `, `###### `, `- `, `* `, `1. `, `3. `, `[ ] `, `[x] `, `> ` at the start of a paragraph; `[ ] ` inside a list item; and none of them after other text or in a heading.
  - `converts_a_fence_and_a_divider_on_enter`: ```` ```rust ```` → code with language `rust`; `---` → divider and an empty paragraph with the caret.
  - `converts_inline_markdown_when_it_closes`: `**b**`, `*i*`, `_i_`, `~~s~~`, `` `c` ``, `[a](/x)`. Not `2 * 3 *`, `snake_case_`, `** b**`, or `**` alone.
  - `text_after_a_conversion_is_plain`: `**b**c` → `b` bold, `c` not.
  - `undo_restores_the_typed_symbols_and_does_not_convert_them_again`: for every row above, one undo gives the literal text, and typing `x` after it leaves it literal.
  - `nothing_converts_in_code`: in a code block and inside a `` `code` `` mark.
  - `typing_a_footnote_that_exists_links_to_it`: `[^1]` with and without `[^1]: x` in the note.
- [ ] **Step 2: Run them.** Expected: fail.
- [ ] **Step 3: Implement.** Look only at the text from the block's start to the caret, and only when the typed character can complete something. An opening symbol needs a non-space after it, a closing one a non-space before it, and `_` needs a word edge outside.
- [ ] **Step 4: Run them again,** then add `typed` to `every_structure_change_can_be_undone` and run that too. Expected: pass.
- [ ] **Step 5: Commit** "Turn typed Markdown into formatting".

### Task 5: Formatting commands

**Files:**
- Modify: `state.rs`

**Interfaces:**
- Produces:

```rust
impl EditorState {
    /// Without a selection, applies to what is typed next.
    pub fn toggle(&mut self, kind: MarkKind);
    pub fn is_on(&self, kind: &MarkKind) -> bool;
    pub fn link(&mut self, address: &str);
}
```

- [ ] **Step 1: Write the failing tests:**
  - `toggling_covers_the_whole_selection_first`: `a **b|c** d|` + bold → all of `c d` bold, again → none of it.
  - `toggling_works_across_blocks_and_skips_code`.
  - `toggling_without_a_selection_applies_to_the_next_text`: ⌘B, `x` → bold `x`; moving the caret in between cancels it.
  - `inline_code_keeps_links_out`: code over part of a link removes the link there, because Markdown cannot nest them.
- [ ] **Step 2: Run them.** Expected: do not compile.
- [ ] **Step 3: Implement** with `Text::normalize`.
- [ ] **Step 4: Run them again.** Expected: pass.
- [ ] **Step 5: Commit** "Toggle formatting in notes".

### Task 6: Clipboard

**Files:**
- Create: `state/clipboard.rs`

**Interfaces:**
- Consumes: `NoteDocument::read_fragment`.
- Produces: `EditorState::{copy(&self) -> Option<String>, cut(&mut self) -> Option<String>, paste(&mut self, text: &str), paste_literal(&mut self, text: &str)}`

- [ ] **Step 1: Write the failing tests:**
  - `copies_markdown_for_the_selection`: part of a bold word → `**ol**`; two items → `- a\n- b\n`; inside one code block → just the code.
  - `pastes_markdown_as_formatting`: `a|b` + `**x**` → `a**x**b`; `a|b` + `one\n\n- two\n\nthree` → `aone\n\n- two\n\nthreeb`.
  - `pastes_inside_the_item_or_quote_it_is_in`: `- a|` + `x\n\ny` → `- ax\n\n  y`.
  - `pasting_an_address_over_text_links_it`: `|text|` + `https://e.com` → `[text](https://e.com)`; the address alone at a caret stays text.
  - `pastes_a_whole_file`: `---\r\ntitle: A\r\n---\r\n\r\n# A\r\n` keeps `title: A` visible and adds no empty block.
  - `pastes_literally`: `# a\n**b**` stays literal, blank lines separate paragraphs.
  - `pastes_into_code_and_cells_as_plain_text`: in a cell, line breaks become spaces.
  - `cut_then_paste_restores_the_note`: a proptest over whole-block selections in `markdown_soup()`, comparing documents.
- [ ] **Step 2: Run them.** Expected: do not compile.
- [ ] **Step 3: Implement.** Copying builds a document from the selected blocks and writes it.
- [ ] **Step 4: Run them again.** Expected: pass.
- [ ] **Step 5: Commit** "Copy and paste Markdown in notes".

### Task 7: Draw the note

**Files:**
- Create: `ui/note_editor/blocks.rs`
- Modify: `ui/note_editor.rs`, `ui/notes.rs` (the proof's branch becomes the editor's)
- Delete: `ui/note_editor/proof.rs`

**Interfaces:**
- Consumes: `EditorState`, `AppSnapshot::resolve_note_link`, `NoteAssetKind`, `local_markdown_image`.
- Produces: `NoteEditor::new(source: &str, source_file: String, snapshot: Arc<AppSnapshot>, cx) -> Self`; `blocks::row(state, index, …) -> AnyElement`; `blocks::leaf_key(index: usize, cell: Option<(usize, usize)>) -> u64`.

- [ ] **Step 1: Write the failing GPUI tests:**
  - `draws_every_block_of_the_example_notes`: every note in `examples/library` and `fixtures/markdown` renders, and every text leaf reports geometry with the length of its text.
  - `lines_wrap_through_bold_text_and_links`: a long paragraph at 400 px has fewer lines than the reader's boxed runs.
  - `the_new_view_shows_only_when_asked_for`: without `CASTLE_NOTE_EDITOR` the reader renders.
- [ ] **Step 2: Run them.** Expected: fail.
- [ ] **Step 3: Implement.** One virtual list row per block. Containers become the row's left side: 2 px accent bar for quotes, marker or checkbox and indentation for items, number for footnotes. Text uses the reader's values from `render_reader_block`: paragraphs 16/28 px with 20 px above; headings 32/38, 26/32, 21/26 and 17/26 px with 38 or 28 px above; code in a bordered panel, 14/22 px, language label 9 px; tables with 1 px borders. An atom is a Kit inline object: note links and footnotes as links, images as images. Hidden blocks draw nothing. Each row has an accessibility role and its text as label.
- [ ] **Step 4: Run them again.** Expected: pass.
- [ ] **Step 5: Commit** "Draw notes from editable blocks".

### Task 8: Keys, mouse and composed text

**Files:**
- Create: `ui/note_editor/surface.rs`
- Modify: `ui/note_editor.rs`, `ui/mod.rs` (one line in `bind_keys`)

**Interfaces:**
- Consumes: everything above, and the actions in `ui/text_input.rs`.
- Produces: `note_editor::bind_keys(cx)`, key context `CastleNoteEditor`.

- [ ] **Step 1: Write the failing GPUI tests:**
  - The proof's tests, moved: clicking every character of a wrapped formatted paragraph, up and down returning to the same character, composed text staying marked, whole characters, caret position for the input method.
  - `dragging_selects_across_blocks`, `double_click_selects_a_word`, `triple_click_selects_a_block`, `shift_click_extends`.
  - `every_shortcut_does_its_job`: arrows; ⌥ and ⌘ with left, right, up, down, with and without Shift; ⌥⌫ and ⌘⌫; ⌘A, ⌘B, ⌘I, ⇧⌘X, ⌘E, ⌘Z, ⇧⌘Z, ⌘C, ⌘X, ⌘V, ⇧⌘V; Tab, Shift+Tab, Shift+Enter.
  - `composing_does_not_convert_until_it_is_committed`, and composing inside bold text stays bold.
  - `clicking_a_checkbox_ticks_it_and_keeps_the_caret`, `clicking_a_link_follows_it`.
  - `opening_a_note_does_not_take_the_keyboard`, `escape_leaves_the_text`, `clicking_below_the_text_types_at_the_end`, `an_empty_note_can_be_clicked_and_typed_into`.
- [ ] **Step 2: Run them.** Expected: fail.
- [ ] **Step 3: Implement.** Selection and composed text are decorations given to `collect_leaf_geometry`. Only rows named by `take_changes` are measured again. While the pointer is held outside the view, the list scrolls and the selection follows.
- [ ] **Step 4: Run them again,** then `cargo xtask check-gpui`. Expected: pass, apart from failures in files this plan did not touch, which are reported.
- [ ] **Step 5: Commit** "Edit notes with keyboard, mouse and input methods".

### Task 9: Measure and look

**Files:**
- Modify: the spec ("Stage 3 result")

- [ ] **Step 1: Measure** a release build on a 10,032-line note with the proof's method: 480 typed characters in the middle, 100 moves down, one ⌘A and one 200-line paste. Passes when the 95th percentile of typing is 8 ms or less and no other step takes over 100 ms.
- [ ] **Step 2: Look at it** on a Mac beside today's reader: three example notes in both views, the accent popup, Japanese input, and VoiceOver reading a paragraph.
- [ ] **Step 3: Write "Stage 3 result"** in the spec, run `cargo xtask test native` and `cargo xtask check-gpui`, and commit.
- [ ] **Step 4: Final review** by one fresh reviewer, one fix pass, then report to Patryk.
