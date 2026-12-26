# Drawing on the calendar and notes: design

Approved 25 December 2026.

## Intent

Underline words, circle things and make small drawings on calendar days and notes, as with a pen on a paper planner. Castle remembers the drawings.

A drawing stays where it was put. When a word or event under it changes, the user erases the drawing and makes it again.

## Goals

- **Same tools as Canvas:** pen, highlighter, arrow, eraser, colors and thickness. A pencil button in the calendar and in a note turns drawing on and shows them.
- **Calendar:** draw on Day, Week and Month, including the day headings and the all-day row.
- **Notes:** draw anywhere on the page, including the title and margins.
- **Remembered:** every stroke saves by itself, survives a restart, and travels with the project through copies, export and sync.
- **Castle never erases or re-aims a drawing.** Only the eraser and Undo remove one.

## Non-goals

- Following an event that moves, or words that are rewritten.
- Year, the event form and details, tasks, people and other pages.
- Pen pressure, Apple Pencil features and handwriting recognition.
- Showing drawings in published snapshots, search or the MCP tools.
- Changing how Canvas stores or anchors its own drawings.

## Approaches

1. **Pin to the spot underneath (picked).** Ink is stored against a day and time, or a place in the text. It stays right when the window or device changes.
2. **Pin to the page.** Less work, but resizing the window or opening a note on iPhone puts an underline beneath another word.
3. **Follow the content.** Ink chases moved events and edited words. Ruled out: that is the user's job.

## Where a drawing stays

A whole stroke is pinned once and never splits. Line thickness never scales.

| Place | Pinned to | Sideways | Up and down |
|---|---|---|---|
| Day, Week: hours | the date where it starts | share of the day column's width | time of day |
| Day, Week: headings, all-day row | the date where it starts | share of the column's width | distance from the row's top |
| Month | the date where it starts | share of the cell's width | distance from the cell's top |
| Note text | the character nearest the stroke's center | distance from it | distance from it |
| Note title, properties, images, dividers | that block's top left corner | distance from it | distance from it |

- Day, Week and Month each keep their own ink.
- Ink in the hours scrolls beneath the headings.
- A day shown at the edge of a neighboring month carries its ink there too.

| When | The drawing |
|---|---|
| An event moves or is deleted | stays |
| Words in the paragraph change | stays at the same character position |
| A paragraph is added or removed above | moves with its own paragraph |
| Its paragraph is deleted | stays, pinned to the paragraph now in that place, or the last one |
| The note is renamed or moved | stays with the note |
| The note goes to Trash | goes with it, and returns when the note is restored |

## Drawing mode

- While it is on, dragging draws. It does not create events or select text. The trackpad and wheel still scroll.
- P, H, A and E pick tools, as in Canvas. Cmd-Z and Shift-Cmd-Z step through strokes. Escape or the pencil button ends the mode.
- While it is off, ink shows but ignores the pointer, so events, links and text work as before. Undo in a note affects only text.
- On iPad and iPhone one finger draws and two fingers scroll.

## Storage

- `castle-drawings/calendar/2026-12.json` holds one month of calendar ink, by the date each stroke is pinned to.
- `castle-drawings/notes/<hash of the note's ID>.json` holds one note's ink and names the note's ID. IDs can contain characters that file names cannot. Markdown files are never changed.
- Strokes use the Canvas stroke format plus their pin. Unknown kinds and versions are kept in the file but not drawn.
- When editing moves a paragraph, the text and its ink save in the same commit.
- Sync merges these files stroke by stroke, by ID. New strokes from both devices are kept, and erasing wins over a change to the same stroke. The merge also runs on Castle Server, so the server needs updating. Until then, two devices drawing in the same file offline produce a conflict to review.
- Sync gives a new file a random identity, so two devices starting the same file would always collide. A drawing file's identity comes from its path instead. If an older server refuses that, the app sends the file again as an ordinary new one.

## Parts

1. **Shared ink.** Move strokes, styles, toolbar and erasing out of `ui/canvas/drawing` into `ui/ink`. Canvas uses it with no change in behavior or file format.
2. **Drawing files.** Reading, saving and Trash in `castle_core`, commands in `castle_runtime`, and the merge rule in `castle_sync`.
3. **Calendar.** Day and Week first, then Month.
4. **Notes.**

Parts 1 to 3 are useful by themselves and ship first.

## Constraints

- Existing Canvas drawing tests must pass unchanged.
- iPad has no pointer, so nothing may appear only on hover. The iPhone calendar shows Day only.
- The folder is named `castle-drawings` because a collection's name cannot contain a hyphen. It can never clash with, or be trashed along with, a collection called `drawings`.

## Known limits

- A circle around several lines can sit slightly off when those lines wrap differently.
- Day columns change width, so handwriting on the calendar stretches or narrows with them, most of all between Mac and iPhone.
- Paragraphs added outside the note editor, such as in the source editor or another app, can shift a note's ink. If the note is open, the editor matches unchanged paragraphs and keeps their ink in place.

## Tests

- Ink returns to the same time, day and word after a reload, at a different window size and on the phone layout.
- Moving or deleting an event, rewriting words and deleting a paragraph never remove ink.
- Adding a paragraph above moves the ink below with its text, and Undo moves it back.
- With drawing on, a drag creates no event and selects no text. With it off, ink blocks no clicks.
- Strokes added on two offline devices both survive a sync, and an erased stroke does not return.
- Trashing and restoring a note keeps its ink. A new note with the same name starts clean.

## Calls made while writing this

- **(call)** Calendar ink stretches sideways with its column, so a circle still surrounds the event it was drawn around. Keeping its shape would suit handwriting better but leave circles too small or too wide.
- **(call)** In Month, height does not stretch, because entries keep their size and distance from the top of the cell.
- **(call)** Drawing works on iPhone too, since Canvas drawing already does.
- **(check early)** Two-finger scrolling while one finger draws has to be tried on a real iPad. If it does not work, scrolling there means leaving drawing mode first.
