# Note Title and Properties Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A note's title, tags and other properties are edited at the top of the note, and Castle changes only the lines of the file that they stand on.

**Architecture:** `castle_core` reads the frontmatter into a list of properties that remember their lines, and changes one by replacing just those lines. `EditorState` holds the frontmatter and a first heading that repeats the title beside its blocks, so every change to them is an undo step like any other and is saved the same way. The view draws them in the header row with GPUI Kit inputs.

**Tech Stack:** Rust 2024, `serde_yaml`, `gpui` 0.3.0, `gpui-kit` 1.1.0 (`component::input`, `tag`, `popover`, `switch`).

**Spec:** `docs/superpowers/specs/2026-12-22-unified-note-editor-design.md`, "Title and properties", the second half of stage 4. Builds on `2026-12-22-note-editor-saving.md`.

## Global Constraints

- This stage used the editor preview. The unified editor is now the default for project Markdown notes.
- "A title can come from a `name` or `title` property, from the first heading, or from the file name. Editing it updates wherever it came from, and also updates a first heading that repeats it. If it came from the file name, Castle adds a `title` property. The file is never renamed."
- "Notes can link to each other by title. If other notes do, renaming adds the old title to this note's aliases so those links keep working."
- "`id`, `type` and `schema_version` are shown but locked. Nested values are shown as read-only text."
- "On people, tasks and events, the title and the properties that belong to their form are shown read-only, with a button that opens the form."
- "Editing a property changes only that property's lines. Order, comments and quoting elsewhere are kept. `set_field` in `structured_mutations.rs` already works this way and should be shared, not copied."
- `AGENTS.md`: GPUI Kit for new standard controls, spacing from `self.metrics()`, no layout by platform, behavior-named tests.
- Another session edits this checkout. Re-read a shared file before editing it, change only the lines a task names, and stage only this plan's own lines.

Out of scope: menus, link editing and find (stage 5); touch (stage 6); removing the old editor and its toolbar (stage 7).

## Review Focus

1. **Frontmatter that Castle did not write:** comments, blank lines, quoted keys, block and flow lists, multi-line strings, anchors, Windows line endings. Editing one property leaves every other byte alone.
2. **Frontmatter that is not valid YAML:** it is shown as text that cannot be edited here, and the body stays editable.
3. **Values that look like something else:** a title of `yes`, `12`, `2026-12-22`, `a: b`, `#tag` or `"x"` comes back as the same text.
4. **Undo across title, tags and body** goes back in the order things were done.
5. **A title emptied by accident** and left: the note keeps its last title.

## Decisions this plan makes

- **While the title is being typed,** each pause is saved like any edit. The old title becomes an alias with the first change, if another note links by it. Titles in between do not.
- **An empty title** is not written. Leaving the field empty puts the last title back.
- **Moving between title and body:** Enter and Down at the end of the title go to the body, Up on the first line of the body goes to the title, and Backspace at the start of the body does nothing to the title.
- **A first heading that repeats the title** is not shown in the body. It is still in the file. A first heading that says something else is an ordinary heading.
- **Tags** are written as they stand in the file: a flow list stays one, a block list stays one. New ones use `[a, b]`. A typed `#` is left out, and a comma or Enter ends a tag.
- **Kinds of values:** a value keeps its kind while it is edited. A new property is text. A text that reads as another kind is quoted.
- **Renaming a property** is done by removing it and adding another.
- **Which properties belong to a form:** those that the person, task and event forms write today.
- **A new note** opens with the cursor in its empty body.

## Files

| File | Responsibility |
| --- | --- |
| `crates/castle_core/src/properties.rs` | Reading and changing single properties of a frontmatter |
| `crates/castle_core/src/structured_mutations.rs` | Its line helpers, shared with `properties.rs` |
| `crates/castle_core/src/note_document/editing/header.rs` | Title and properties as undoable edits |
| `crates/castle_core/src/note_links.rs` | Whether other notes link to a title |
| `crates/castle_app/src/ui/note_editor/header.rs` | Title, word count line, tags, list of properties |
| `crates/castle_app/src/ui/note_editor/header/fields.rs` | One control per kind of value |

---

### Task 1: Change one property

**Files:** Create `crates/castle_core/src/properties.rs`; modify `structured_mutations.rs`, `lib.rs`.

**Interfaces:**

```rust
pub enum PropertyValue { Text(String), Number(String), Date(String), YesNo(bool), List(Vec<String>), Empty, Nested(String) }
pub struct Property { pub key: String, pub value: PropertyValue }

/// `None` when the frontmatter is not a list of properties.
pub fn read_properties(frontmatter: &str) -> Option<Vec<Property>>;
/// Changes only the lines of `key`. `None` removes it.
pub fn set_property(frontmatter: &str, key: &str, value: Option<&PropertyValue>) -> Result<String>;
```

- [ ] **Step 1: Write the failing tests:** `reads_every_kind_of_value`; `changing_one_property_keeps_every_other_byte` (the inputs of Review Focus 1); `text_that_looks_like_something_else_comes_back_as_text` (Review Focus 3); `lists_keep_their_form`; `invalid_yaml_is_not_a_list_of_properties`; `removing_the_last_property_leaves_an_empty_frontmatter`. Property test: for random lists of properties and one random change, reading back gives exactly that change, and all lines outside the changed property are the same.
- [ ] **Step 2: Run them.** `cargo test -p castle-core properties`. Expected: fail to compile.
- [ ] **Step 3: Implement** on `set_field`'s way of finding a property's lines. Share that function instead of copying it, and make it keep Windows line endings and comments behind values. Check every change by reading it back, and return an error if it is not what was asked for.
- [ ] **Step 4: Run them again,** and the existing `structured_mutations` tests. Expected: pass.
- [ ] **Step 5: Commit** "Change single properties of a note".

### Task 2: Title and properties as edits

**Files:** Create `note_document/editing/header.rs`; modify `note_document.rs`, `read.rs`, `write.rs`, `editing/versions.rs`, `note_links.rs`.

**Interfaces:**

```rust
pub enum TitleSource { Property(&'static str), Heading, FileName }
impl EditorState {
    pub fn for_note(source: &str, file_name: &str) -> Self;   // lifts a first heading that repeats the title out of the blocks
    pub fn title(&self) -> (&str, TitleSource);
    pub fn set_title(&mut self, title: &str, alias: Option<&str>, now: Instant);
    pub fn properties(&self) -> Option<Vec<Property>>;
    pub fn set_property(&mut self, key: &str, value: Option<PropertyValue>);
}
impl AppSnapshot { pub fn is_linked_by_title(&self, note_id: &str) -> bool; }
```

- [ ] **Step 1: Write the failing tests:** `finds_the_title_where_the_compiler_does` (every example note agrees with its `CatalogNote::title`); `a_repeated_heading_is_not_among_the_blocks_and_is_written_back`; `renaming_changes_the_property_and_the_repeated_heading`; `a_title_from_the_file_name_becomes_a_property`; `typing_a_title_is_one_undo_step`; `undo_goes_through_title_tags_and_body_in_order`; `the_old_title_becomes_an_alias_once`; `another_version_with_another_title_can_be_taken_in`. The existing property tests also run with a title.
- [ ] **Step 2: Run them.** Expected: fail to compile.
- [ ] **Step 3: Implement.** The lifted heading and the frontmatter are part of `Frame`, which undo steps already swap. Writing puts the heading back before the first block.
- [ ] **Step 4: Run them again,** all `note_` tests, and 60,000 release cases of `every_structure`, `any_version` and `undo_restores`. Expected: pass.
- [ ] **Step 5: Commit** "Edit a note's title and properties".

### Task 3: The title in the page

**Files:** Create `ui/note_editor/header.rs`; modify `ui/note_editor.rs`, `movement.rs`, `session.rs`, `ui/library_creation.rs` (one line).

- [ ] **Step 1: Write the failing GPUI tests:** `the_title_shows_once`; `editing_the_title_saves_it_where_it_came_from`; `enter_and_down_go_to_the_body_and_up_comes_back`; `an_empty_title_comes_back_when_it_is_left`; `renaming_keeps_links_by_title_working` (another note links by title and still resolves after the save); `undo_in_the_body_undoes_the_title_too`; `a_long_title_wraps`; `a_new_note_opens_with_the_cursor_in_its_body`.
- [ ] **Step 2: Run them.** Expected: fail.
- [ ] **Step 3: Implement** with a multi-line Kit input without a frame, in the reader's title size. Its undo keys go to the note.
- [ ] **Step 4: Run them again.** Expected: pass.
- [ ] **Step 5: Commit** "Edit the title in the note".

### Task 4: Tags and properties in the page

**Files:** Create `ui/note_editor/header/fields.rs`; modify `ui/note_editor/header.rs`.

- [ ] **Step 1: Write the failing GPUI tests:** `tags_can_be_added_and_removed`; `suggests_tags_used_in_the_library`; `properties_are_collapsed_until_asked_for`; `each_kind_of_value_can_be_edited`; `properties_can_be_added_and_removed`; `identity_is_locked`; `nested_values_are_read_only`; `invalid_frontmatter_is_shown_and_the_body_stays_editable`; `every_control_has_a_label_and_can_be_reached_with_tab`.
- [ ] **Step 2: Run them.** Expected: fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them again.** Expected: pass.
- [ ] **Step 5: Commit** "Edit tags and properties in the note".

### Task 5: People, tasks and events

**Files:** Modify `ui/note_editor/header.rs`; one public list of keys beside each form's writer in `castle_core`.

- [ ] **Step 1: Write the failing GPUI tests:** `form_fields_are_read_only_in_the_note`; `the_button_opens_the_form` for a person, a task and an event, after saving the note; `other_properties_and_the_body_stay_editable`; `saving_the_form_updates_the_open_note_without_a_question`.
- [ ] **Step 2: Run them.** Expected: fail.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them again,** then `cargo xtask test native` and `cargo xtask check-gpui`. Expected: pass.
- [ ] **Step 5: Commit** "Keep record fields in their forms".

### Task 6: Look and review

- [ ] **Step 1: Look at it** beside today's reader: a plain note, one with ten properties, a person, a note without frontmatter; wide and at phone width.
- [ ] **Step 2: Write "Title and properties result"** in the spec and commit.
- [ ] **Step 3: Final review** by one fresh reviewer, one fix pass, then report to Patryk.
