# Unified note editor

Approved on 2026-12-22. The desktop editor and stage 6 touch controls are available with `CASTLE_NOTE_EDITOR=1`. The iPhone input check is still open. Keep the existing editor as the default until it passes.

Items marked **(call)** are choices made while writing this document, not something Patryk asked for.

## Intent

Opening a note in Castle shows a reader. Changing it means switching to a separate source editor: a boxed, monospace view of the raw file with its own Save and Read buttons. Patryk finds it ugly and wants reading and editing to happen in the same place, as in Obsidian or Linear.

Given the choice between the two, Patryk picked Linear's behavior: Markdown symbols turn into formatting as you type and then never show.

## Goals

- A note has one view. You click into the text you are reading and type.
- Markdown typed into a note becomes formatting immediately, and its symbols disappear.
- Files stay plain Markdown. Castle changes only the parts you edit.
- Saving is automatic.
- Tags and properties can be seen and edited without the raw file.
- Mac, iPad and iPhone use the same editor.

## Non-goals

- A raw Markdown view. Patryk confirmed it is not needed.
- Editing where notes appear inside something else: People profiles, playlist panels and canvas cards. They keep today's reader, and "Open note" leads to the new view.
- Changing the People, Task and Calendar forms.
- Several people editing one note at once, comments, or AI writing tools.
- Drag handles for moving blocks.

It fails if it loses or reformats text you did not touch, if typing lags or formatting flickers, if notes look worse to read than today, or if anything the source editor could reach becomes unreachable.

## Constraints

- Follow `AGENTS.md`: GPUI Kit for new standard controls, spacing through `metrics()`, behavior through `policy()`, and no choosing a layout by platform.
- Saves go through `save_source` with the revision that was read, so changes made elsewhere are always detected.
- The reader shows a compiled copy of the note, with the frontmatter and duplicate title removed and wiki links rewritten. The editor has to show the file itself, so it needs its own way to resolve links and must map positions between the two.
- `docs/gpui-desktop-architecture.md` lists release requirements for the note editor: long documents, composed text input, Unicode movement, clipboard, undo, find, unsaved-change prompts, accessible focus and conflict recovery. They still apply. Its "Read, Source, and split Edit/Preview modes" do not.

## Approaches

1. **Native editor on GPUI Kit's Markdown renderer (chosen).** Castle holds the note as blocks with formatting attached, and the Kit draws them and reports where each character sits. One editor for all three devices, today's look, and better line wrapping than the current reader. It is the most work: typing, selection, undo, touch and writing Markdown are Castle's to build.
2. **Native editor over raw Markdown with hidden symbols.** Less to build, and files stay exact by default. But `**bold **` with a trailing space is not bold in Markdown, so formatting would flicker while typing, and empty lines have no representation. It suits Obsidian's behavior, not Linear's.
3. **Embedded web editor.** The fastest route to rich editing, but Castle embeds web views only on the Mac. It would need new work for iPhone and iPad, a second version of link previews, playback and styling, and JavaScript in an app that has just moved entirely to GPUI.

## The page

```
[panel] ‹ ›  Journal / Harbor walk            42%  [pin] [move] [···] [details]

JOURNAL
Harbor walk                                         ← editable title
412 words · 2 min read · 2026/harbor_walk.md
#journal  #fieldwork  +                Properties ▸

Alex and Sofia walked to the pocket garden.
☐ Send photos
```

- The page keeps the current reader's fonts, sizes, colors, spacing, outline and connections.
- The READ and SOURCE tabs, the pencil and the Save button are removed. Reading progress, pin, move and note actions stay, and are available at all times.
- "Edit" in the note menu, and "Edit Markdown" on people and events, are removed. "Open note" already does the job.
- Opening a note does not place a cursor, so shell shortcuts and arrow keys work as they do now. Clicking text places the cursor. Escape closes an open menu first, then leaves the text.
- **(call)** A new note opens with the cursor in its empty body.
- **(call)** The status is quiet: nothing while saved, a small "Saving…" only when a save takes more than a second, and a bar above the note when something needs a decision.

## Typing and formatting

These convert as soon as they are complete:

| Typed | Becomes |
| --- | --- |
| `# ` to `###### ` at the start of a line | Heading |
| `- `, `* ` or `1. ` at the start of a line | List |
| `[ ] ` or `[x] ` at the start of a line or list item | Checklist item |
| `> ` at the start of a line | Quote |
| Three backticks, then Enter | Code block |
| `---`, then Enter | Divider |
| `**bold**`, `*italic*`, `~~strike~~`, `` `code` `` | Formatting |
| `[label](address)` | Link |
| `[[` | Note search. Choosing one inserts a link |
| `/` at the start of a line or after a space | Insert menu |

- ⌘Z straight after a conversion restores the typed symbols, which then stay as ordinary text. Another ⌘Z continues through earlier edits.
- Nothing converts inside code.
- **Enter** starts a new paragraph or list item. On an empty list item or quote line it leaves the list or quote. **Shift+Enter** adds a line break.
- **Backspace** at the start of a heading, list item or quote turns it into a paragraph first, and joins it to the previous block second.
- **Tab** and **Shift+Tab** indent and outdent list items, move between table cells, and insert or remove indentation in code.
- **Selecting text** shows a toolbar: bold, italic, strikethrough, code, link, and a menu for paragraph, headings, lists and quote.
- **The insert menu** offers heading 1 to 3, bulleted, numbered and check lists, quote, code block, table, divider, image and link to note. Typing filters it.
- **Shortcuts:** ⌘B, ⌘I, ⌘Z, ⇧⌘Z, plus **(call)** ⇧⌘X for strikethrough and ⌘E for inline code. ⌘E loses its current job, switching modes.
- **(call)** ⌘K opens the search palette today. While text is selected or the cursor is in a link, it edits the link instead. Otherwise it still opens the palette.
- ⌘F keeps opening library search. **(call)** While the cursor is in a note, it opens a find bar for that note instead, with ⌘G and ⇧⌘G to step through matches. This replaces the source editor's find bar.

### Links, images and other content

- Clicking a link follows it, and hovering shows today's preview with an added Edit button for its text and address. On touch, tapping follows it and holding offers Edit.
- **(call)** A link to a note moves and deletes as a single unit. Its label is changed through Edit. The text of an ordinary link can be edited in place.
- Clicking a checkbox toggles it without placing the cursor.
- Images can be added from the insert menu, pasted or dropped. They are stored through the existing `add_media` call. Clicking one selects it, and its caption is editable. Audio and video play as they do now.
- Tables: cells are editable in place, and a menu on the table adds, removes and aligns columns and adds and removes rows. **(call)** Cells hold a single line, as Markdown requires.
- Code blocks: the text is editable in place, and the language label can be changed.
- Footnotes keep today's numbering and jumps, and their text is editable where it is shown. **(call)** There is no command for adding one, but typing `[^1]` for an existing footnote works.
- **(call)** Anything the editor does not model, such as HTML, comments and link definitions, is never dropped. What shows as literal text today stays editable as literal text. What is hidden today stays hidden and stays in the file.

### Clipboard

- Copying puts Markdown on the clipboard as plain text. Copying from inside one code block copies just the code.
- Pasted text is read as Markdown. ⇧⌘V pastes it literally. Pasting a web address over selected text links that text.

## Title and properties

- The title is edited in place. Enter moves to the body.
- A title can come from a `name` or `title` property, from the first heading, or from the file name. Editing it updates wherever it came from, and also updates a first heading that repeats it. **(call)** If it came from the file name, Castle adds a `title` property. The file is never renamed.
- **(call)** Notes can link to each other by title. If other notes do, renaming adds the old title to this note's aliases so those links keep working.
- Tags are chips with a remove button. The + button suggests tags already used in the library.
- "Properties" expands to list everything else in the frontmatter, and is collapsed by default. Text, numbers, dates, yes/no values and lists are editable, and properties can be added and removed.
- **(call)** `id`, `type` and `schema_version` are shown but locked, because changing them breaks links and records. Nested values are shown as read-only text.
- **(call)** On people, tasks and events, the title and the properties that belong to their form are shown read-only, with a button that opens the form. The body and any other properties are editable in the note.
- Editing a property changes only that property's lines. Order, comments and quoting elsewhere are kept. `set_field` in `structured_mutations.rs` already works this way and should be shared, not copied.

## Writing files

This is the part that must not go wrong.

- Opening a note and leaving it writes nothing.
- An edit rewrites only the smallest unit it touches: a paragraph, heading, list item, table row, code block or property. Everything else is written back byte for byte, including blank lines, line endings, list markers, table spacing and a byte order mark. Adding or removing a numbered item may renumber the items after it.
- A rewritten unit keeps the style it had: its list marker, code fence, and `*` or `_` for emphasis. New content uses `-` lists, `*italic*`, `**bold**`, `#` headings and backtick fences.
- What you see is what you get back. Reading a saved file must produce the same document that was on screen, with these exceptions: empty paragraphs are not kept, and spaces at the edges of formatted text move outside it.
- Symbols that are meant literally are escaped, so they do not become formatting when the note is reopened. Web and email addresses are not escaped and become links. **(call)**
- What is written is read back before it is saved. If it would not look the same, which takes an unusual mix of blocks, the bar says so and the last good file stays until you choose to save anyway. **(call)**
- A single line break in the file shows as a line break, as it does today, and is saved as one.

## Saving

- **(call)** Castle saves one second after you stop typing, and at least every ten seconds during continuous typing. Every save recompiles the note, commits the project and may queue a sync, so saving on each keystroke would be wasteful.
- It also saves at once on ⌘S, leaving the note, switching libraries, closing the window, quitting, and when the app moves to the background on iPhone and iPad.
- Typing continues during a save. Edits made meanwhile go into the next one.
- Leaving a note no longer asks about unsaved changes. Navigation waits for the save, and stays on the note only if the save fails.
- Moving a note, deleting it and opening its menu used to be blocked while editing. They now save first, then proceed.
- **If a save fails,** the text stays on screen, and the bar gives the reason with Try again. Closing the window with unsaved text still asks first, as it does now.

### When the file changes elsewhere

Sync, agents, other editors and Castle's own forms can change an open note.

- With no unsaved edits, the new version appears in place. The scroll position and cursor stay as close as possible to where they were.
- **(call)** Taking in another version, automatically or by choice, counts as one edit, so ⌘Z brings back what you had.
- With unsaved edits, autosave pauses and the bar offers three choices: **Keep mine**, **Use the other version**, and **Keep both**, which saves yours as a new note beside it.
- If the note was deleted elsewhere, the bar offers to save your version as a new note.
- Castle's own saves come back as change events too. They must not reset the cursor, selection or undo history.

## Notes that stay read-only

- **(call)** The built-in Markdown help page stays read-only and gains a "Customize" button, which makes the editable copy that choosing Edit makes today. The page's own text needs updating to match.
- **(call)** `.mdx` notes open read-only, since the source editor could not save them either.

## iPhone and iPad

- The view is the same. Tapping text places the cursor and raises the keyboard. Scrolling and tapping links do not.
- Selection uses the system's usual gestures: double-tap for a word, handles to extend, and hold to place the cursor.
- **(call)** On-screen keyboards have no Tab or ⌘ keys, so a bar above the keyboard offers formatting, list, checklist, indent, outdent, insert, undo and hide keyboard. It is hidden when a hardware keyboard is in use.
- The cursor stays visible above the keyboard and bar.
- The phone's Edit button is removed. Its note actions button stays.

## Structure

- `castle_core` gains the document model: blocks with inline formatting, reading from Markdown, and writing back with unchanged parts preserved. It has no GPUI dependency, so it can be tested alone. It also exposes link resolution, which is currently private to the compiler, so the editor and compiler always agree on where a link goes.
- `ui/note_editor/` in `castle_app` holds the editor: state and edits, rendering, input, menus, and properties. Touch controls live in their own submodule.
- Edits are operations on the document that can be reversed, which gives undo and redo. **(call)** Undo history is kept until you leave the note.
- Blocks are drawn with the Kit's `gpui_kit::base::text::editor_host`. It draws blocks and reports character positions only. Focus, input, moving between lines, drawing only the visible blocks, and Unicode offset conversion are Castle's.
- Heading and link positions from the compiled copy, used by the outline, backlinks and search, are matched to the editor's by order: the nth heading and the nth link.
- Deleted when the new view takes over: `ui/editor.rs` as it stands, the code that only the source editor used in `text_input.rs`, the Read and Source controls, `ToggleEdit`, and the `editor_*` metrics. `TextInputKind::Editor` stays, because chat and forms use it. The reader's block renderer stays for the embedded places listed under Non-goals.

## Order of work

The current editor stays in place until the last stage, so Castle is usable throughout.

1. **Prove the risky parts.** One long note drawn with the Kit's blocks, with a cursor, typing, up and down movement, and accented and Japanese input, on a Mac and an iPhone. If this does not work well, stop and bring it back to Patryk instead of working around it.
2. **Document model:** reading and writing Markdown, with no interface.
3. **Editing:** selection, undo, clipboard, conversions, lists.
4. **Saving,** external changes, title and properties.
5. **Menus, links, tables, images, code and find.**
6. **Touch.**
7. **Take over:** switch notes to the new view, delete the old editor, update the documentation.

## Stage 1 result

Checked on a Mac on 2026-12-22 with a throwaway editor in a release build and a note of 10,032 lines.

| Check | Result |
| --- | --- |
| Typing in the long note | Passes. Half of all edits took 1.2 ms or less, 95% took 2.7 ms or less, and the slowest took 7.1 ms. The limit was 8 ms for 95%. |
| Opening the long note | 255 ms |
| Moving down 100 times | Passes. No line was skipped, and the caret moved sideways by 3.9 px at most. |
| Clicking in bold, italic, linked and wrapped text | Passes for every character of a test paragraph. |
| Emoji and combined accents | Passes. One key press moves over or deletes the whole character. |
| Accent popup and Japanese input | The editor marks composed text and gives macOS the right caret position. The popups themselves have not been tried. |
| Reading quality beside today's reader | Not looked at yet. |
| VoiceOver | Not tried. The Kit leaves accessibility of editable text to the app, so the editor has to describe its own text, selection and caret. That belongs to stage 3. |
| iPhone | Waiting until the end, as Patryk asked. |

Nothing measured so far speaks against GPUI Kit. The numbers leave out the time macOS takes to deliver a key.

## Stage 3 result

Checked on a Mac on 2026-12-22. Start Castle with `CASTLE_NOTE_EDITOR=1` to open notes in the new view.

Times are from the key press to the end of layout and drawing commands, in a release build and a note of 10,004 lines. They leave out the GPU and the time macOS takes to deliver a key.

| Check | Result |
| --- | --- |
| Typing in the middle of the long note | Passes. Half of all keys took 0.75 ms or less, 95% took 0.81 ms or less, and the slowest took 1.3 ms. The limit was 8 ms for 95%. |
| Moving down 100 times | 95% took 1.7 ms or less |
| Pasting 200 paragraphs, ⌘A, ⌘Z | Under 5 ms each. The limit was 100 ms. |
| Copying the whole long note | 170 ms |
| Opening the long note | 154 ms |
| Random keys, text and clicks | 10,000 steps with four seeds: the view never fell out of step with the note. |
| Reading quality beside today's reader | Two notes compared side by side and two more looked at, all rendered off-screen. Fonts, sizes, colors and spacing match, and lines wrap through links and bold text instead of around them. |
| Accent popup, Japanese input | Marked text, its caret and the replaced letter pass in tests. The popups themselves have not been tried. |
| VoiceOver | Not tried. Each block has a role and its text as label. The caret and selection are not described yet. |

Not in the new view yet: the outline and connections, scrolling to the heading a link names, reading progress, the title and properties (stage 4), menus and find (stage 5). Until the title is editable, a first heading that repeats it shows twice.

## Saving result

Built on 2026-12-22, the first half of stage 4. Times are from a release build with a note of 10,008 lines.

| Check | Result |
| --- | --- |
| What a save takes from typing (main thread) | 0.7 ms to hand it over, and 2.4 ms in all to take the changed library in and draw it |
| Writing, checking and storing the note (background) | 280 ms at most, in a library with only that note |
| Typing during a save, failure, each choice in the bar, deletion elsewhere, moving, leaving, closing, quitting | Pass in tests with a real library in a temporary folder |
| Thirty quick switches between two notes with typing in each | Each file holds only its own text. |
| The bar | Looked at two of its five forms, on a wide window and at phone width, rendered off-screen. |

Castle does not watch its files. It hears about sync and its own forms, and the open note is also read again whenever Castle's window becomes active. A change by another program that nobody noticed is found by the next save, which then asks instead of overwriting it.

## Title and properties result

The second half of stage 4 is available with `CASTLE_NOTE_EDITOR=1`. The regular reader is still the default. Use a copy of a project when trying the editor. It writes changes to the open project.

- A matching first heading appears once. Editing the title updates its original source and any matching heading. Castle adds a title property when the name came from the file or Markdown formatting would change the name on reopening. An incoming wiki link by title keeps working through an alias.
- The title, tags, properties and body share one undo history. Enter moves from the title into the body. A new note starts there. Tab visits the header controls. A number or date that is still incomplete leaves the last valid value in the document.
- Properties start collapsed. The note can edit text, dates, numbers, switches and individual list items. Nested values, record identity and fields managed by a form are read only. When the YAML cannot be read, the editor shows its source. Library validation can still prevent a save until the source is repaired.
- Edit person, Edit task and Edit event save the note before opening the corresponding form. A conflict keeps the note open. A task form waits for the saved revision. Calendar edits retain a separate note body when the event description is stored as a property.

The saving review covered overlapping reads and writes, quitting during a save, retries, deletion, and keeping a second copy of a record. The editor tests use temporary projects. The three release checks for document structure, taking in another version and undo each passed 60,000 randomized cases.

The plain note, expanded properties, person and filename title were compared with the reader at widths of 960 and 390 pixels. The offscreen check used GPUI layout, Apple text and a temporary software renderer. It covered wrapping and alignment. The layout at 390 pixels was the desktop view in a narrow window. Device layouts, the macOS accent popup, Japanese input and VoiceOver still need hands-on checks.

## Menus, links and find result

The desktop changes landed on 2026-12-23. The editor still saves to the open project. Use a copy when trying it.

- Type `/` at the start of a line or after a space to insert a block, image or note link. Type `[[` to look up a note by name, alias or path. The arrow keys move through choices. Enter or Tab accepts one. Escape keeps the text you typed.
- Select text to format it. Use ⌘K on a selection or in a link to edit the label and destination. Hovering over a link also offers Edit. Outside a selection or link, ⌘K still opens the palette.
- With the cursor in the body, ⌘F searches the body, including code, table cells, note link labels and image captions. ⌘G and ⇧⌘G move between matches. The title and properties stay outside this search.
- The table menu adds and removes rows and columns and changes alignment. Tab scrolls a wide table to the active cell. Click a code block's language to change it.
- Insert, paste or drop an image to store it in the project. If you type while an image is being imported, Castle offers to insert it at the cursor and keeps the new text.

The 18 new GPUI scenarios cover keyboard and pointer commands, link previews, heading and backlink jumps, search, tables, code languages and image imports. The structure and undo test passed 60,000 randomized cases with the new commands. The menus, selection toolbar, link form, table and find bar were checked offscreen at desktop widths of 820 and 390 pixels. The narrow check used desktop input.

## Touch result

The shared note view now handles taps, double taps, selection handles and long presses. Hold text to move the cursor, or hold a link to preview or edit it. A pan scrolls the page. The phone keeps its note actions and drops Edit for notes that open in the new view.

The bar above the software keyboard scrolls sideways. Tap Aa for formatting and links, or + to insert something. Type to filter the insert menu. The down arrow stays in reach when the bar scrolls. A short strip of keyboard shortcuts alone leaves the bar hidden. The editor uses the visible height reported by the window to make that decision.

GPUI tests drive the touch events, keyboard controls, viewport changes and UTF-16 input calls. They include composing Japanese text after an emoji and deleting a selection across paragraphs. Offscreen layouts cover phone widths of 320 and 390 points and the tablet layout at 820 points.

## Accessibility result

The accessibility tree keeps the note's headings, paragraphs, code and tables. Its labels include note link names, image descriptions and footnote numbers. While editing, the active paragraph or table cell exposes its text, caret and selection to AccessKit. A selection that spans several paragraphs reports the part in the active one.

GPUI tests check the focused field, link and image labels, combined characters, reversed selections, long lines and changing table cells. VoiceOver itself still needs a hands-on check.

## Device checks before switching

Before switching the default, check the following on iPhone and iPad with a copy of a project.

- Scroll a long note, tap near the bottom and type. Check that the cursor stays above the keyboard after rotation. Try a hardware keyboard too.
- Enter accents and Japanese text with the system keyboard. Move the cursor while composing, accept a candidate and press Backspace at a paragraph boundary. Undo and reopen the saved note.
- Double-tap a word, drag a handle across paragraphs and use Cut, Copy and Paste. Tap a link and hold a link while the keyboard is down.
- Check the reading order, body text and button names with VoiceOver.

## Checks

- **Files:** for every note in `examples/library` and `fixtures/markdown`, opening and writing without edits gives identical bytes. Randomized edits show that reading back a written file gives the same document, and that untouched units keep their bytes.
- **Behavior:** GPUI tests for each conversion and its undo, Enter, Backspace and Tab in each block type, selection across blocks, clipboard, and checkbox clicks.
- **Input:** composed text, emoji, combining accents and right-to-left text.
- **Saving:** timing, typing during a save, failure, each conflict choice, deletion elsewhere, navigation, window close and moving to the background.
- **Properties:** each value type, untouched comments and order, locked fields, and renaming a note that others link to by title.
- **Speed:** typing in a 10,000-line note never drops below 60 frames per second on a Mac in a release build.
- **Accessibility:** every control can be reached by keyboard and has a label, and VoiceOver reads the note's text.
- `cargo xtask check`, then screenshots of the same notes before and after on Mac, iPad and iPhone.
- Update `docs/gpui-desktop-architecture.md` and the Markdown help page. The READMEs do not describe the note editor.

## Left to the builder

Menu and toolbar styling within Castle's palette, icons, wording of labels and messages, keyboard behavior inside menus, how undo groups typing, internal data structures, and how each stage is split into tasks.
