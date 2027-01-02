# Castle GPUI app

Castle uses the same Rust app on macOS, iPad and iPhone. The Mac and iPad
share a layout with a top bar for switching apps and a sidebar for each app. iPhone uses a tab bar and separate navigation histories.

For implementation and review, follow [Brick](../../DESIGN.md) for all app components.

Browse notes and folders in **Library** (**Documents** on iPhone). Open
**Tasks** (**Todo** on iPhone), **People**, or **Calendar** for their records.
The former Shortcuts collection is ignored. Its files remain in existing
projects and can be retrieved with `castle project export`.

On [Library Home](../../DESIGN.md#motion-and-layout), recently edited notes
appear above a grid of collections. Open a folder to browse its contents,
or choose **Collections** to see them all. On Mac and iPad you can filter
the full grid by name.

On Mac and iPad, choose **Add → New folder** on Library Home or in
**Collections** to create a collection. Inside a collection, the same
command creates a subfolder.
Use lowercase names like `field_notes`. Search finds empty folders too,
including folders saved under **Notes** by earlier versions.
If you edit an exported project, keep the hidden `.castle-collection.toml`
file in each custom collection so Castle recognizes it on import.

Click or tap a name in the path above a folder or note
to browse other items at that level. With a menu open, hover over another
name to switch levels. Choose **Open** to go up to that folder, or
**Shift-click** its name to go there directly. **Esc** closes the menu.

## Interface size on Mac

Press **⌘+** or **⌘−** to resize the [whole interface](../../DESIGN.md#motion-and-layout).
**⌘=** also zooms in. Press **⌘0** to return to 100%. While browsing, you
can use **+** and **−** on their own. Text fields, the terminal, sheet cells
and the People graph keep their usual keys.

You can also open the [project menu](../../docs/screenshots/zoom-menu.png) and use **−** and **+** beside
**Interface size**. Sizes range from 80% to 150% in steps of 10 percentage
points. Click the percentage to reset it. Castle remembers the size on
this Mac across projects.

## Dates, times and people

Click or tap a date to open the calendar. Choose the month or year at the top
to jump to a birthday or a distant deadline. For times, type the hour and
minutes or use the plus and minus buttons, then choose **Set time**. Use
**Clear** to remove an optional value. Setting a time on an undated task
gives it today's date.

For a task estimate, choose a preset or type a duration such as `1h 30m`.
The tag and group menus offer existing values. You can still type a new one.
Note properties keep direct typing alongside date, time and integer controls.

In a task or event, search **People** by name or alias. Tap a match or use
the arrow keys and Return to add it. Choose a selected name to remove it.
These [Brick controls](../../DESIGN.md) follow the form's usual save behavior.

## Browsing People

Choose **Only** beside a group to focus on its members. **Known from** and
**Relation** each remember which groups are visible as you switch views.
On Mac and iPad, use **↑** and **↓** to browse the visible rows, or **Home**
and **End** to jump to either end. In the tree, **←** collapses a group or
moves to its parent. **→** expands a group or enters it. In the graph, arrow
keys visit people by name and center the selection.

To remove someone, open their profile and choose the trash button or use
**Remove person** in the context menu. Confirm **Move to Trash**. You can
restore the profile from the project’s Trash.

## iPad controls

- Swipe left with three fingers anywhere in the workspace to open the next
  app in the top bar. Swipe right for the previous app. Drag back before
  lifting to cancel. The first and last apps wrap around.
- Swipe left or right across the app names to switch apps. In a narrow window
  where the icons scroll, swipe to reveal more icons and tap one to switch.
- To [browse several apps](../../DESIGN.md#touch-navigation), touch and hold
  an app in the top bar and slide across the names or icons. Lift your finger
  to stay in the last app you reached.
- Swipe left on the sidebar to hide it. Swipe in from the leading edge to bring
  it back. With the sidebar beside the page, the same edge gesture goes back
  in your history.
- Swipe across the calendar to move by a day, week, month or year, depending
  on the view. Drawing mode keeps the grid available for ink.
- Swipe a task right to complete or reopen it. Swipe left for **Edit** and
  **Trash**. Tap **Trash**, then **Confirm** to remove the task.
- Point at app buttons, sidebar rows and library tiles with a mouse, trackpad
  or a hover-capable Apple Pencil to lift them. With **Reduce Motion** enabled
  in iPad Settings, the highlight stays in place.

## Document tabs

On Mac and iPad, drag the toolbar above a note, person, canvas or project
sheet to **Drop to add tab** between the app buttons and search. You can
also drag the selected app button. Opening other items leaves your tabs
in place. Switching projects clears them.

In **Agents**, drag a chat from the sidebar or drag the header above the
conversation to open it in a tab. Closing the tab keeps the chat and its draft
in Agents.

In **Calendar**, drag the date heading to keep a day, week, month or year
in a tab. Each tab returns to that period and view. Click **Calendar** to
return to the date you were browsing before opening a tab.

Click **Canvas** to browse or create boards when the current board has a
tab. Click the tab to return to that board. **People** and **Library**
also let you browse without reopening a tabbed profile or note.

Click a tab to return to its item, drag it to reorder, or click **×** to
close it. **Control-Tab** and **Control-Shift-Tab** cycle through tabs.
Outside text fields, **⌘⇧←** and **⌘⇧→** also cycle through tabs.
On Mac, **⌘W** archives the selected Agents thread. Elsewhere, it closes the current tab when the item has one. Otherwise
it closes the window.

## Steam Controller on macOS

Connect the 2026 Steam Controller by USB, pair it in Bluetooth settings, or
plug in its paired Puck. Castle detects the hardware automatically. Open a
project, open Settings (⌘,) and select the
[**Controller** tab](../../docs/screenshots/steam-controller.png).
Turn on **Use Steam Controller** and allow Castle in
**System Settings → Privacy & Security → Input Monitoring**.
Reopen Castle if macOS asks. This choice stays on this Mac.

**Puck detected** means the receiver is present. Wake the controller to see
**Connected**. If another app has the controller open, quit that app and
choose **Retry**. Castle reads the controller directly. Steam can stay closed.

| Control | Action |
| --- | --- |
| D-pad or left stick | Browse Library, tasks or search results. Up and down scroll a note. |
| A | Open the selected Library item or search result |
| B | Dismiss search or settings, leave a text field, or go back |
| X / Y | Toggle the sidebar or search |
| L1 / R1 | Switch to the previous or next app |
| Right trackpad | Move the pointer inside Castle. Press to click. |
| Left trackpad or right stick | Scroll at the controller pointer, or scroll the open note without moving the caret |

While the Castle window is active, Castle takes exclusive input from the
controller so its desktop shortcuts don't also type or click. Switching away
or turning the setting off releases it. Castle does not change the controller's
firmware or mappings. The pointer works inside Castle's GPUI views. Use a
mouse or keyboard for system dialogs and embedded web views.

## Dictation

On macOS 26, iOS 26 and later, focus a text field and press **Control-Shift-D**
to start dictation. Wait for **Listening**, then speak. Press the shortcut again
or **Return** to insert the text. You can also hold the shortcut while speaking
and release to finish. **Escape** or the × button discards the recording.
On Mac, **Edit → Toggle Dictation** also works. The Agents composer and the
note toolbar above the software keyboard both have microphone buttons.

On iPadOS 26 or later with Apple Pencil Pro, focus a text field outside drawing
mode. Squeeze once, then squeeze again within half a second and hold. Wait for
**Listening**, speak, and release to insert the text. The shortcut respects
**Off** and **Run Shortcut** in the system Pencil squeeze settings.

Castle shows a live preview and replaces the selection once when you finish.
Undo restores the original text. Review dictated prompts in Agents before sending.
Changing fields, switching documents or leaving the window cancels dictation.
If the selection or text changed, Castle skips insertion. Masked fields and
invitation codes are excluded.

**Settings → Dictation** cycles between the system language, English (US)
and Polish. On Mac and iPad you can switch to **Control-Shift-R**. Castle saves
these preferences on this device. It automatically removes common English
fillers such as “um” and “uh” from dictated Agents prompts.

Castle requests microphone access on first use. Apple's Speech framework
recognizes speech on the device and may download a language model first.
Castle keeps audio in memory only. Finished text follows the same save, sync
and send behavior as typing. Language support varies by device. If a model
is unavailable, or on earlier macOS versions, use the system Dictation
shortcut or the keyboard microphone where available.

## Agents

On iPad and iPhone, [Remote Agents](../../docs/remote-agents.md) connects to
a Mac running Castle’s Iroh host. Paired devices can control Agents and
respond to approval requests by default. Open **Agents** on iPad or
**More → Agents** on iPhone. To limit a device, select it under
**Sync & devices** on the Mac.

The Agents tab works with Codex, Claude or both. Install the
[Codex CLI](https://developers.openai.com/codex/cli/) or
[Claude Code](https://code.claude.com/docs/en/setup) on your Mac and open
**Agents** in the top bar. Your plan’s limits apply. There is no API-key
fallback.

- For Codex, Castle uses the CLI’s ChatGPT sign-in. If prompted, choose
  **Sign in with ChatGPT** and finish in the browser.
- For Claude, run `claude auth login` in Terminal and use your Claude
  subscription. Castle never signs in to Claude itself.

The first time you open Agents, choose the **Default folder** that holds your
projects. Your first chat starts there. Click **+** beside **Search** at the
top of the sidebar to start a thread in the selected chat’s project. You can
switch projects in the composer until you send the first message. You can
send while the agent is still connecting.

The model menu in a new thread lists Codex and Claude models together, each
with its agent’s icon. It starts on the model set in the CLI’s own
configuration, unless you save another one under **Agent settings**. Choosing a
model also chooses the agent. After the first message the thread keeps its
agent and project, and the menu lists only that agent’s models. Threads with
different agents can run at once.

After sign-in, **Usage** at the bottom of the thread list shows the limit
with the lowest percentage left for the selected thread’s agent. Hover over
it to see your plan, the remaining percentage for each limit and automatic
reset times.
When Codex reports available resets, the same panel shows how many you
have and when they expire. All times use your local time zone.

Select **Terminal** beside **Usage** to open a shell below the conversation.
Press **⌘J** or **Control + backtick** to show or hide the terminal.
Drag the divider to resize it. Hiding the panel leaves commands running.
The trash button ends the session.
Chats in the same checkout share a shell within a window. Each worktree has
its own. Castle keeps the input and output out of the chat.

The sidebar lists your open chats by project. Click a project’s name to hide or
show its chats. Other projects are in the composer’s project menu. Change the
default folder under **Agent settings**.

A chat works in its project’s folder, on the branch checked out there. If the
agent moves to a Git worktree of that project, the chat follows. The header
marks the branch **worktree**. The sidebar shows branch names when they
help distinguish chats in a project.
**Changes** includes everything done there since it branched off, committed
or not. When the worktree is gone, the chat shows the project’s folder again.

On Mac, choose **Open in** at the top of a chat to open its current folder
or worktree in an installed editor, Terminal or Finder. Choose **Other
application…** to pick another app.

Hover over a row for its **…** menu, or right-click it:

- **Archive thread** hides a thread and deletes nothing. Restore it from
  **Archived** at the end of the sidebar.
- **Remove worktree…** is there when the chat works in one. It deletes the
  worktree’s folder after asking. Its branch stays. Castle says first if
  uncommitted changes would be lost.

Choose trusted folders. In the default folder, an agent can edit every project
in it. Ask for a plan, a review or a change in the same thread. The agent can
edit files, run commands and send source and command output to OpenAI or
Anthropic. Inspect requests for additional access before choosing **Allow once**.

Right-click the chat header or open the selected thread’s **…** menu in
the sidebar to reach **Agent settings**.
Set the model and reasoning effort for the current agent’s new threads, or
change **This thread** here or from the composer. The effort menu appears
for models that offer reasoning choices. **Refresh** reloads available
models and usage.
Turn off **Send with Return** to write multiple lines with Return. In that
case, ⌘Return sends an idle draft and **Queue for later** schedules a
follow-up. While a turn runs, **Steer now** sends a correction immediately.
If an approval interrupts your draft, click a choice or use Tab and Return.

| Shortcut | Action |
| --- | --- |
| Return / Shift-Return | Send or queue by default / insert a line break |
| ⌘Return / ⌘. | Steer the running turn / stop it |
| ↑ / ↓ in an empty composer | Recall earlier prompts or return to an empty draft |
| ⇧↑ / ⇧↓ or ⇧→ | Move to the previous (⇧↑) or next (⇧↓ or ⇧→) open chat in sidebar order, skipping collapsed projects. In the composer, place the cursor at the end of the draft. |
| ↑ / ↓, then Return or Tab | Choose an `@` category, attach an item or select a `$` skill |
| ⌘F / Escape | Search loaded messages and threads / close suggestions, a comment or the panel |
| ⌘N or ⌘⇧N | Start a thread in the current project |
| ⌘W | Archive the selected thread when idle and free of drafts |
| ⌘⇧[ / ⌘⇧] | Select the previous or next open thread |

Type `@` and choose **Files**, **Tasks**, **Canvas**, **Notes**, **Events**
or **People**. Type to filter the list, then click a result or press Return.
Escape goes back one level. The **+** menu offers the same choices along
with folders and images. Type `$` for skills.

Try attaching a task and a Canvas board, then ask “Implement this task
using the attached architecture.” Select an attachment to preview it or
click **×** to remove it. Castle sends a copy of each selected library item
with that message. Pick an item again to refresh the copy. A Canvas
selection includes cards inside selected groups and the connections
between included cards. Attach any linked notes you want the agent to read
separately. You can also drop a note, person or Canvas tab onto the composer.

Save reusable text under **Project context** in Agent settings.
Try `/diff`, `/model` or `/compact`.

Click the line counts in the header to open **Changes** beside the
conversation. In a narrow window, the panel takes the conversation’s
place. Comment on lines or whole files. Comments wait in the composer
until you send them together, with or without a note. Select one there to
edit or delete it.
**Stop** leaves applied edits in place and pauses the queue. Review, edit
or remove individual messages before resuming.
Select the title to rename the thread. Use the pin and archive icons on the
right to organize it. Right-click the header to fork or compact a thread
or start a worktree from a local branch or HEAD. In a new thread, this
menu also offers **Projects…** to recover local text drafts.
See [coding sessions](../../docs/gpui-agent-panel.md#agents) for permissions,
storage and undo limits.

## Canvas

Choose **New canvas** in the sidebar, enter a title, then press **Return**
or choose **Create canvas**. Castle saves the board in the current project.
Select its title in the sidebar to return to it.

Double-click empty space and start typing, or right-click to place a card.
Press **F** to place a note, then search by title. Use the
arrow keys to highlight a result and **Return** to add it. **Esc** clears
the selection and returns focus to the board. It also cancels placement
or reverts an unapplied inspector edit.

The [white highlight](../../DESIGN.md#motion-and-layout) dissolves in place
when you select the first card or clear the selection. Select a different
card directly and the highlight moves across the board to it.
See the dissolve on [Mac](../../docs/screenshots/canvas-dissolve.png),
in a [narrow window](../../docs/screenshots/canvas-dissolve-narrow.png)
and on [iPad](../../docs/screenshots/canvas-dissolve-tablet.png).

Double-click a text card to edit it in place. Markdown turns into formatting as
you type, just as it does in Notes. In **Card properties**, choose **Apply** to
commit a draft or **Revert field** to restore the card.

Double-click the title in the toolbar to rename the board. **Return** or a
click elsewhere saves the new title, and **Esc** keeps the old one. Castle
updates links to this board in notes and other boards.

Press **⌘V** to add a copied image at the center of the
view, or right-click empty space and choose **Paste image** to place it there.
You can also choose **Paste image** from the board menu. While you edit a
text card, pasting inserts the image at the cursor.

- **⌘F** finds cards on the current board. **Return** or **↓** moves to the
  next match, **↑** to the previous one.
- **Shift+1** fits the board. **Shift+2** fits the selection.
- Arrow keys move selected cards by one board unit. Hold **Shift** to move
  ten units. Dragging a group moves cards fully inside its frame when the
  drag begins. Resizing the frame leaves its contents in place.

The [element and drawing palettes](../../DESIGN.md) float on the board.
Drag an element such as **Pinned location** from the palette and release
it where you want it. The outline shows its size and position. You can
also click or tap a tool, then click or tap the board to place it, or
drag on the board to set its size.

On Mac, drag the dotted handle to any edge, or **Option-drag** anywhere on
the palette. On iPad, touch and hold either palette, then drag it to an edge.
Pinch to zoom. You can also click or tap the handle to move to the next edge.
An outline shows where the palette will land. Drop it on the other palette
to swap their positions.

Use **×** to hide either palette. To bring it back, open **Canvas actions**
(**…**) and choose **Show element tools** or **Show drawing tools**.
Each project remembers which palettes are visible and where they sit.

To draw over the board, choose **Pen (P)**, **Highlighter (H)** or
**Arrow**, then drag across empty space, cards or connections. While
drawing, press **A** to switch to arrows. The [drawing tools](#drawing-tools)
also work in notes and Calendar.
Press **V** or **Esc** to return to selection.

Click **Eraser** to choose a mode. **Object** (the default) removes a whole
stroke. **Partial** erases only the ink under the tip. Choose a diameter of
4, 8, 16, 32 or 64 px in the eraser menu. The eraser
keeps its own size. Press **E** to return to the last eraser mode.

Each stroke or eraser swipe undoes in one step. If you cut a stroke into
pieces, **Object** still removes those pieces together. Older Castle versions
preserve partially erased strokes in the project but cannot display them.

Tap the active drawing tool again to choose one of five widths. Each tool,
including each shape, remembers its own color and size. These choices follow you between Canvas, notes and
Calendar and come back when you reopen the project.

Click the color dot to [choose a swatch](../../docs/screenshots/canvas-tools.png) or open **Color wheel**. Drag around
the wheel to change hue, toward the center to soften the color, and along
the bar below to change brightness. **Save** adds the current color to the
project's swatches on Canvas, in notes and on the calendar. To remove one,
select it in the wheel and click **Remove**. Existing strokes keep their color.

Start and finish a stroke on the same card to attach it. The drawing moves,
copies and deletes with that card. Where cards overlap, the front card
takes the stroke. If either end lands on empty canvas or the ends land on
different cards, the stroke stays on the board above the cards.

- Underline a paragraph on a note or text card. Hold **Option** while
  scrolling to read the rest of the card. The underline follows the
  paragraph as you scroll. The source note stays unchanged.
- Choose **Pinned location** to search for an address or enter coordinates.
  Draw a route on the map, then press **V**, select the map and drag inside
  it. The route follows the same geographic locations as you pan and zoom.
  Use **+** and **−** to zoom the map or drag **Move card** to move it.

Hold **Space** and drag to pan the board while drawing. By default, draw
with one finger and use two fingers to pan or zoom. With **Only Draw with
Apple Pencil** on iPad, one finger pans instead. **Shift+1** fits
the board. Castle saves ink with the board or the card it belongs to.

Select a card to resize it. Drag one of its corners, or any point along a
side. Hold **Shift** on a corner to keep the card's proportions. **Esc**
abandons the resize. On iPhone and iPad, drag a corner.

Bring the pointer near the middle of a card's side and a point appears just
outside it. Drag from the point to another card to draw an arrow, or to
empty space to add a connected card. Groups have points too.

Press **K** to place a task. Edit the task directly on the card.

- Click the status to change it, or the square mark to finish or reopen the task.
- Click the date or the estimate to set it. The date also takes a time, and
  an estimate can be typed, such as `45m` or `1h 30m`.
- Double-click the title to rename the task. Tick checklist items on the
  card, and make the card taller to list more of them.
- Point at the card to add a sub-task or open the task's details.

A solid arrow connects a blocker to the task waiting on it. A dashed arrow
connects a parent to its subtask. A dotted line joins related tasks.
Click a connection to change the relation, swap its direction or remove it.
Castle saves relations in the tasks, so every canvas that shows both tasks
draws the same connection.

Press **M** or drop a PDF onto a board to read it in Canvas. On Mac
and iPad, pages fit the card's width. Select the card and scroll over the
pages, drag the scrollbar, or use the arrows beside the page number.
**Page Up** and **Page Down** move by one screen with a little overlap.
**Home** and **End** jump to the beginning and end of the document.
**Option-scroll** works without selecting the card. On iPad, swipe inside
the selected PDF to scroll and drag its header to move it. Ink follows the
document as you scroll. Double-click the card to open the original file.

Use **+** or press **A** in selection mode to search for an element and add
it at the center of the view. To connect it to another card, drag a connector into empty
space and choose **Add element**. Right-clicking empty space also lets
you place an element there.

- **Map** starts with no locations. Use **Drop pin** and click the map,
  or choose **Coordinates** to enter a label, latitude and longitude.
  Drag a marker to move it. **Pins** lets you focus, edit or remove a
  location. **⌘F** searches pin labels. The active map requests background
  tiles as needed. Pins and coordinates remain available offline.
  **Anyone with access to the project can see the exact coordinates.**
- **Field tally** uses the bundled declarative widget example. **Add**
  and **Subtract** change its count. A duplicate keeps an independent count.

Choose **Interact** or double-click to use a widget. Drag its header to move
the card. **Done** keeps the card selected. **Esc** leaves the widget and
clears the selection, even during a drag. If a pin form is open, **Esc**
closes the form first. Change the caption through **Card properties**.
Panning and zooming the **Map** widget leave the document and its undo
history unchanged.

On desktop, press **L** to place a web link. Double-click a link card or
choose **Browse in Canvas** in its inspector to interact with the page.
Up to four cards can browse independently. Use the header to move a card
and the arrows to navigate. **Close** returns to the saved preview.
Navigation is temporary. To change the saved link, edit its URL in the
inspector and click **Apply**. Changing the link or leaving the board ends
the session. **Open link** still opens the saved URL externally.

On macOS, draw on a web page at its current scroll position. Castle shows
a still of the page while drawing when one is available. Press **V** to
browse again. Ink follows the page as you scroll. It hides when you
navigate to another page and returns when you go back. Links to sections
of the same page share ink. Castle keeps the ink outside the website.

Note and page drawings use positions within the content. Text that
rewraps, a changed page layout or a separate scrolling pane can move
content away from the ink. A board stroke crossing a browser still hides
the live page until you erase it or move the card clear.

The browser uses Wry with the system WebView. The desktop backends target
macOS WebKit, Windows WebView2, and Linux X11 with GTK 3 and WebKitGTK 4.1.
The iOS app keeps opening web links externally.

Castle saves changes automatically. When you switch boards, Castle remembers
your position and zoom for the rest of the session.

## Calendar events

Open an event and edit it in place. Castle saves choices immediately and
text when you pause typing or close the editor. For a new event, choose
**New event**, fill in the details and choose **Create event**.

The trash button moves the event to Trash immediately. Choose
[**Undo**](../../docs/screenshots/calendar-phone-undo.png) to bring it back.
Editing or deleting a weekly event affects the whole series.

Pick a [color](../../DESIGN.md#calendar-colors) to use it for every
occurrence. The first swatch, **Default**, clears the color.

See the color picker on [Mac](../../docs/screenshots/calendar-mac.png)
and [iPhone](../../docs/screenshots/calendar-phone.png).

Castle saves the color in a YAML comment so earlier format 5 clients can open
the project and show the event in its default color. Removing comments in
another Markdown editor also clears the color.

### External calendars

In **Calendar**, open **Calendars** on Mac or iPad, or tap the link icon on
iPhone. Select **Choose calendars** and allow Full Access when prompted.
[Apple requires this permission](https://developer.apple.com/documentation/eventkit/accessing-the-event-store)
to read events. Castle only reads events from calendars you check in
the [Brick picker](../../DESIGN.md#calendar-colors).

For [Microsoft Teams meetings](https://support.microsoft.com/en-us/teams/meetings/schedule-a-meeting-in-microsoft-teams),
select the Outlook calendar for the account you use in Teams. If your
account is missing, choose **Add account**.
On Mac, open **Internet Accounts** in System Settings. On iPhone or iPad,
go to **Settings → Apps → Calendar → Calendar Accounts → Add Account**.
Choose **Microsoft Exchange**, sign in and turn on **Calendars**.
Your organization must allow the account to sync with Apple Calendar.
Google, iCloud, CalDAV and subscribed calendars in Apple Calendar work too.

Return to Castle and refresh the list. Open a meeting to see its time,
calendar and location. A **Join** button appears for recognized Teams,
Google Meet and Zoom links. Make changes in the original calendar.

To hide events temporarily, press the [calendar’s row](../../docs/screenshots/calendar-visibility.png)
below the mini-month on Mac or iPad. On any device, open **External calendars** and press the eye
beside a connected calendar. The crossed-out eye means the calendar is
hidden. Press it again to bring the events back. Uncheck the calendar to
disconnect it, or use **Disconnect all**. Device accounts stay intact.

If Castle loses access, the [status above the grid](../../docs/screenshots/calendar-health-phone.png)
offers a way to restore permission, retry the read or
[review unavailable calendars](../../docs/screenshots/calendar-unavailable-phone.png).
Check that the account still has Calendars enabled and refresh
before forgetting a missing calendar. Other calendars stay connected.

Castle remembers connected and hidden calendar IDs for this project on this
device. It reads events only for visible calendars and refreshes while open
and when you return. Events stay out of the project, search index and Castle sync.

Preview the picker on [Mac](../../docs/screenshots/calendar-external-mac.png),
[iPad](../../docs/screenshots/calendar-external-ipad.png) and
[iPhone](../../docs/screenshots/calendar-external-phone.png), or see
[Teams meeting details](../../docs/screenshots/calendar-teams.png).

### Adjusting hour spacing

In **Day** or **Week**, pinch two fingers together over the hours to see
more of the day. Spread them apart for more detail. On a trackpad, place
the pointer over the time you want to keep in view. Both views share the
[hour spacing](../../DESIGN.md#motion-and-layout).

### Moving calendar events by touch

On iPhone and iPad, tap an event to edit it or hold it until the handles
appear. Drag the middle to move it. You can lift your finger and drag again
while the event stays selected. Tap empty space to clear the selection.

In **Day** and **Week**, drag the top handle to change the start or the
bottom handle to change the end. You can also hold either edge and drag
in one gesture. Times move in 15-minute steps. Pause
near the top or bottom while dragging to scroll through more hours.

On iPad, drag between Week columns to change days. In Month, drag between
dates or use the left and right handles to adjust the start and end dates.
Release inside the grid to save or outside it to cancel. Moving or resizing
a repeating event changes the series.

## Drawing tools

The [drawing palette](../../DESIGN.md#motion-and-layout) works on Canvas,
in notes and on the calendar. Shortcuts work while the drawing surface has
focus.

- Tap the active **Pen** again or choose **… → Pens** for a textured
  **Pencil**, a **Fountain** pen or a broad **Marker**.
- Open **Shapes** and choose **Outline** or **Filled**. Pick a rectangle,
  ellipse, triangle or diamond, then drag to draw it. The icons preview the
  style, which stays selected for the next shape. Lines have their own
  width. Drag a nearly square ellipse for a circle. **S** selects a rectangle.
- With the regular pen, draw a line, box or oval, pause at the end for about
  half a second and lift to straighten it.
- Choose **Lasso (Q)** and tap a stroke or loop around several. Drag inside
  the dashed outline to move them. In Calendar, the lasso only selects and
  moves ink.

On Canvas and in notes, selecting ink also opens an action menu. Tap
**Lasso** again to reopen it.

- You can duplicate, rotate by 90°, resize or delete the selection.
  Choose **Fill shape** or **Outline** to change an existing shape.
  To change its color, pick a swatch, then choose **Lasso → Recolor**.
- Choose **Link to…** on selected ink to attach a note, task, person or
  canvas. Select the ink again for **Open link** or **Unlink**.
- Choose **New task** on selected handwriting. On Mac, iPhone and iPad,
  Castle uses Apple Vision on the device to read just the selected ink.
  Review or enter the title in the task draft before saving.
- Choose **Save stamp** to reuse selected ink as a single-color stamp.
  **Shapes → Stamps** also includes a check, star, cross and question mark.
  Tap to place one or drag to size it.

Open **…** on the drawing palette for more tools.

| Tool | How to use it |
| --- | --- |
| Laser (Z) | Choose a color and width, then point or draw a trail. Each trail fades away over 1.5 seconds after you lift. Collaborators see the fade on shared canvases. |
| Eyedropper | Tap ink to sample its color. On Canvas you can also sample an image card, a card color or the board background. |
| Fill | Choose a color for Fill, then tap inside a closed stroke. |

## Drawing on the calendar and notes

Click **Draw**, the pencil on the right edge of a note or any calendar view.
While drawing, you can still scroll the page. **⌘Z** and **⇧⌘Z** step
through ink edits. Press **Esc** or click **×** to stop.

- In notes, choose **… → Text highlight** and drag over words in one
  paragraph. The highlight follows the words when text wraps. Undo removes
  the whole highlight in one step.
- In Calendar, stop drawing and choose **New event** to start a draft.
  Drawing leaves events alone.

On iPad, touch and hold the pencil or the open toolbar, then drag it to
any edge. On desktop, hold **Alt** (**Option** on Mac) while dragging.
Alt-click to cycle through right, bottom, left and top. The **…**
menu also lets you move the tools, hide them or show them again. Hiding them
stops drawing and leaves existing ink visible. Each project remembers these
choices separately for Notes and Calendar.

Castle keeps each stroke attached to its original place as the page changes.

- **Calendar** keeps separate drawings for Day, Week, Month and Year. Ink
  stays with the date and time or cell where the stroke starts, even when
  you move or delete an event. It scales with the width of the day. In
  [Year](../../DESIGN.md#motion-and-layout), your marks follow their dates
  when months wrap onto different rows.
- In **Notes**, ink belongs to the character nearest its center, and an
  underline to the line above it. It moves with that place when lines wrap
  differently or you add a paragraph above. Use the lasso to reposition ink.
  If you delete the paragraph, its ink stays with the one that takes its place.

Moving a note to Trash takes its ink along, and restoring it brings the ink
back. Markdown files stay unchanged. Castle saves ink as JSON in the project's
`castle-drawings` folder, and syncs it stroke by stroke.

## Apple Pencil on iPad

In Canvas, hover Apple Pencil over the board to resume the
[last drawing tool](../../DESIGN.md#motion-and-layout) you used in this
project. The first time, Castle selects **Pen**. If hover is unavailable
or turned off, the first Pencil touch selects the tool and starts the
stroke. In notes and Calendar, tap **Draw** first.

On supported models, press harder with **Pen** for a wider line.
Tilt **Pencil** to shade and vary pressure for a lighter or heavier
stroke. With **Highlighter**, roll the barrel to turn the chisel tip
and tilt the Pencil for a wider mark. Hover to preview the tip or
eraser before touching the page.

Castle follows **Settings → Apple Pencil** while drawing.

- With **Show Tool Palette** selected, squeeze to open the tools near the
  tip. Outside hover range, they open in the middle of the page. Squeeze
  again to dismiss them.
- Set double-tap or squeeze to switch to the eraser and back, return to
  the last tool, or open the color palette or stroke sizes. Disabled gestures
  and system shortcuts stay with iPadOS.
- Turn on **Only Draw with Apple Pencil** to scroll a note or Calendar
  with one finger while drawing. You can still tap the toolbar with a finger.

Reopening the project on another device keeps the stroke's shape. Versions of
Castle without pressure support show uncut Pencil strokes at a uniform width.

## Develop on macOS

Install Xcode 26 or newer and rustup. In the repository root, rustup selects the version
in `rust-toolchain.toml`. The app uses the workspace toolchain for desktop,
packaging and iOS builds.

```sh
cargo xtask dev
cargo xtask dev -- --library /absolute/path/to/Journal.castle
cargo xtask build
cargo xtask check-gpui
```

`cargo xtask dev` opens `examples/Library.castle` by default. Editing a note
saves changes to that project. Use `-- --library` with a copy to experiment.
At launch, the Dock and the app read `resources/app-icons/castle.png` from
the current checkout. Packaged builds embed the artwork.

Click the project name or icon in the top bar to open the project menu.
Choose **Sync & devices** to [check sync and see who’s connected](../../docs/cloud-sync.md#see-whos-connected).
Choose **Settings** or press **⌘,** to open Settings.
Choose **Project icon** to change the icon saved with this project. The default is **Castle**.
Projects saved with the former Book default now show Castle. Select **Book** to keep using it.
Choose **Switch project** to open or create a project.
The [CLI](../README.md) can import a Markdown folder.
Use **⌘N** to create a note in the current folder or in Notes.
Press **⌥⌘←** or **⌥⌘→** to move to the previous or next app in the top bar.
The shortcuts wrap between Library and the last available app. Switching tabs keeps your place.
Select Library again to return to its home page.

Press **⌘K** or **Ctrl+K** to [switch apps](../../DESIGN.md#motion-and-layout),
run a command or search the current project. Apps appear first. Type **t**
for Tasks or **l** for Library, then press **Return**. For Calendar and
Canvas, type **cal** or **can**, or use the arrow keys to choose.
Castle uses basic search results while the index is unavailable.

## Package for macOS

The package command creates and verifies an ad-hoc-signed app bundle.

```sh
cargo xtask package
# Also create target/castle-package/Castle-macOS.zip:
cargo xtask package --make
```

Pass `--identity "Developer ID Application: …"` to sign with a distribution
identity. The default `-` identity is appropriate for local smoke testing.

On first launch the bundled app opens the project chooser. On later launches
it reopens the most recently used project if it is available. Double-clicking
a `.castle` file in Finder opens that project through the same project switcher.
Castle also opens ODS spreadsheets. To bring in external Markdown files,
use [`castle project import`](../README.md).
Rebuild the app bundle with `cargo xtask package` to update its file associations.
The bundle stores its desktop state and caches under `~/Library/Application Support/Castle/castle_data`.
Use `--cache` or the absolute `CASTLE_DESKTOP_DATA_ROOT` environment variable
to select a different data directory.

GPUI Kit enables runtime Metal shaders for macOS builds.

## iPhone and iPad devices

On a Mac with Xcode, its Metal Toolchain component, XcodeGen, and an Apple
Developer team configured in Xcode, connect and unlock a device with Developer
Mode enabled. Run the following commands from the repository root.

```sh
rustup target add aarch64-apple-ios
cargo xtask mobile flash
```

Enter the number of your iPhone or iPad, or press `q` to cancel. The picker
includes USB devices and paired devices known to Xcode, which may be offline.
Use `--device NAME_OR_UDID` to skip the prompt. The family-specific commands
`cargo xtask ios mobile flash` (iPhone) and `cargo xtask ios tablet flash`
(iPad) still prefer USB.

Device builds and simulator packaging use the [parallel build helper](../../README.md#parallel-builds)
for the Rust step. Keep the default target directory to reuse dependencies
separately for the host, simulator and device.

The command builds, signs, installs, and launches Castle. Use
`--team TEAM_ID` when Xcode has multiple Apple Developer teams configured.
The iPhone and iPad builds use separate bundle IDs.
It installs an optimized build, since an unoptimized one stutters while
scrolling and animating. Pass `--debug` for a faster compile when frame rate
does not matter.

On iPhone, the [bottom bar](../../DESIGN.md#touch-navigation) starts with
**Todo**, **Calendar**, **Documents** and **People**. Tap **More (•••)** for
Agents, Canvas, Search and Settings. Choose **More → Edit** or
**Settings → Arrange Tabs** to see the button labels. Drag a handle or tap
the arrows to choose the four pinned tabs. Each tab remembers where you
left it. Tap the active tab again to return to its start.

Pull past either end of a list or note to stretch the page. It springs back
when you lift your finger, even when the whole page fits on screen. With
Reduce Motion enabled, it returns immediately.

- Tap **+** above the tabs to create a task, event, note or person.
  On Todo, **Add** or Return saves and leaves the sheet
  open for another task. **Done** closes it. Use **View** to open a new task
  hidden by the current filters. In a task, tap the status or a phrase to
  change it, or use **Edit all fields**.
- Tap the magnifying glass above the tabs to search the project.
  Open a match, tap **Results**
  to return to the same list, then use the named Back button to return to
  your starting screen. The filter icon at the top of Todo only changes
  the task list.
- The pencil in a note’s header opens the drawing tools. Under
  **Connections**, tap the arrow beside a source to read the mentions.
- In **Settings → Motion**, choose how the white selection moves. The
  system’s Reduce Motion setting takes precedence.

On iPad the top bar, sidebar and inspectors stay available at every width.
Below 800 pt the sidebar overlays the page. Tap outside it to return focus
to the document. For sample screens and test steps see the
[Brick migration plan](../../docs/brick-ios-plan.md).

In **Switch Project**, **Open a copy from Files** imports a project into
Castle’s Documents folder. New and recovered projects also live there.
Reopen a local project from recents to keep editing the same copy. **Save a copy**
and **Export pending edits** let you choose a destination in Files.

### Checking energy use on iPad

Compare optimized builds on the same iPad with the same project, brightness,
network and power settings. Use Instruments’ [Power Profiler](https://developer.apple.com/documentation/xcode/measuring-your-app-s-power-use-with-power-profiler)
and record CPU, GPU and network activity for equal intervals.

1. Leave a local note open for a minute with no insertion caret or playing
   media. Check that the display link pauses when the page settles. Scroll,
   type and use Pencil to check that each wakes the page immediately.
2. Draw on a note, Calendar and a large Canvas. Compare the first stroke and
   a sustained series. Undo and redo, then reopen the project to check ink.
3. Use a synced project alone, then join from a second device. Check idle
   traffic, live cursors and propagation of a saved stroke. Background the
   iPad, edit on the other device, then return and confirm both edits arrive.
4. Toggle Low Power Mode. Check the [Brick motion rules](../../DESIGN.md#motion-and-layout)
   and confirm the saved Glitch setting survives.

### Developing phone screens

Desktop and iPad share the shell in `src/ui/top_bar.rs` and `src/ui/sidebar.rs`.
The sidebar and its button in the top bar slide together, driven by `src/ui/sidebar/motion.rs`.
Each app supplies its sidebar's contents from its own `sidebar` module. The iPhone shell in `src/ui/phone/`
owns the bottom tabs, their route histories, and document navigation. Each
route maps explicitly to a phone tab in `phone/navigation.rs`.

Change the Todo screen in `src/ui/tasks/phone.rs`, the Calendar screen in
`src/ui/calendar/phone.rs`, and the People contact book and graph in
`src/ui/people/phone.rs`. Each composes its own layout and calls the shared
feature's state and edit commands. For example, a phone agenda can replace the
day grid there while continuing to use the calendar event editor and save path.

## iPhone and iPad simulators

Build the GPUI app on Apple silicon with Xcode, the Metal
Toolchain component, an iOS 26+ simulator runtime, and the pinned Rust toolchain.

```sh
rustup target add aarch64-apple-ios-sim
bash crates/castle_app/platform/ios/package-simulator.sh mobile
xcrun simctl install "$IPHONE_SIMULATOR_UDID" target/castle-iphone-simulator/Castle.app
xcrun simctl launch "$IPHONE_SIMULATOR_UDID" app.castle.iphone
```

Use the UDID of a booted iPhone from `xcrun simctl list devices booted`.
For iPad, pass `tablet` to the packager, install `castle-ipad-simulator/Castle.app`
on a booted iPad, and launch `app.castle.ipad`.

The app copies `examples/Library.castle` into its sandbox on first launch. Reinstalling
over an existing installation preserves edits to that copy.

## Editing notes

Markdown notes open in place on Mac, iPhone and iPad. Click or tap the text to
edit it. A new note opens with the cursor in the body. Castle saves automatically.
Use ⌘S to save immediately. Built-in help and MDX files open in the reader.

Choose **Note actions → Edit source** or press **⇧⌘E** to edit the Markdown
directly. Castle saves pending edits before opening the source. Press **⌘S**
to save and **⇧⌘E** to return to the note. In the formatted note, **⌘E**
toggles inline code.

Task and event descriptions and profile notes use the same formatting tools.
Select text to format it, type `/` to insert a block or `[[` to link a note.
Save the form to keep your changes. Task notes on iPhone save automatically.

In **People**, choose **Edit profile** and scroll to **Profile notes**.
Choose **Expand** for more room to write or **Collapse** to see the other
fields again. Edit the person's name in **Name**. **Save changes** saves
the note and profile together.

Choose **Copy Image** in a browser, then press **⌘V** or tap **Paste** in the
editor. Castle saves the image in the project so you can view it offline.
Use **Copy Image Address** to paste just the URL.

### Testing note input on iPhone and iPad

Use a copy of a project on each device.

- Type near the end of a long note. Rotate the device and check the cursor stays above the keyboard. Try a hardware keyboard too.
- Enter accents and Japanese text. Move the cursor while composing, accept a candidate, press Backspace at a paragraph boundary, undo and reopen the saved note.
- Double-tap a word, drag a selection across paragraphs and use Cut, Copy and Paste. Tap and hold links with the keyboard hidden.
- Check reading order, body text and control names with VoiceOver.
