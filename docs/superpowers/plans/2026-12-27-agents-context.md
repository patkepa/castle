# Attach Castle items to an agent message

The user can ask Codex or Claude to implement a task using an architecture
diagram. They pick both items in the same draft. Castle supplies a snapshot
of each selection with the message. The agent gets no additional tools or
library permissions.

## What the user does

1. Type `@` in the Agents composer. The menu shows **Files**, **Tasks**,
   **Canvas**, **Notes**, **Events** and **People**, each with an icon and
   a chevron. Typing filters these categories.
2. Choose **Tasks**. The same menu now lists tasks. Type part of a title,
   such as `auth flow`, and choose the task. Its title appears in a
   removable chip. The cursor returns to the original position in the draft.
3. Type `@` again and choose **Canvas**. Pick a board or the current
   selection on that board. Preview each attachment by selecting its chip.
4. Send “Implement the task using the attached architecture.” The prompt
   stays short. The attachments travel with this message, including if it
   waits in the queue.

Arrow keys move the highlight. Return, Tab and click choose a category or
attach the highlighted item. A back button or Escape returns to categories.
Escape at the top dismisses the picker. While a list is empty or loading,
Return never submits the draft. An email address stays ordinary text.

## What travels with the message

| Category | Picker detail | Agent context |
| --- | --- | --- |
| Files | Project-relative path | Existing project file or folder attachment |
| Tasks | Status and due date | Title, description, Markdown body with the checklist and completion state, status, deadline, assigned names and direct dependencies |
| Canvas | Folder or selected card count | Card text and titles, spatial groups, positions, labelled connections with their actual arrow directions and a diagram image |
| Notes | Collection and folder | Title and Markdown body |
| Events | Date and time | Title, schedule, recurrence, description and participant names |
| People | Company or department | Name, company and department by default |

Show the scope in the preview. Keep linked documents as references unless
the user attaches them too. For a selected group, include the cards fully
inside it and the connections between included cards. Exclude unrelated
board drawings, private widget data and external file contents. A diagram
image can supplement the text for handwritten or spatial designs. If an
attachment is too large, ask for a smaller selection before sending.

## Implementation order

- [x] Extend the [composer suggestions](../../../crates/castle_app/src/ui/coding/suggestions.rs)
  with a category and the range from the triggering `@` to the cursor.
  Keep the picker in the current thread. Route only **Files** queries to
  the CLI. Keep `$` skills and slash commands working independently.
- [x] Use the active library snapshot for notes, tasks, events and people.
  Load the Canvas catalog asynchronously, including when the user has
  never opened Canvas. Ignore results from another thread, library session
  or query. Use source identities to distinguish duplicate titles.
- [x] Unify the [task action and tab drops](../../../crates/castle_app/src/ui/coding/library.rs)
  with picker attachments. For an open board, use its current contents and
  the same group membership rules as [moving a selection](../../../crates/castle_app/src/ui/canvas/selection.rs).
  Preserve every connection between included cards.
- [x] Build one previewable snapshot for both CLI adapters. Keep it separate
  from editable prompt text. A queued or steered message keeps the selected
  version. Review local draft recovery, restored CLI history and Remote
  Agents transcript display so private context is never silently reattached.
- [x] Exercise the picker in GPUI and both adapters with recorded requests.
  Run `cargo xtask check-gpui`. Keep Castle chat and mobile remote-control
  permissions unchanged.

## Acceptance check

Attach [Prepare the Atlas open studio](../../../examples/library/tasks/prepare_open_studio.md)
and [Atlas project map](../../../examples/library/canvas/atlas_project_map.canvas)
to a single draft. Verify that both agents receive all four checklist items,
the labelled connections and only the requested content. Repeat with a
selected group, with the board removed before sending, and with an edited
source after queuing. Verify that choosing a category, backing out, switching
threads and receiving a late file result never send or attach anything.
