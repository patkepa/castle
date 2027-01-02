# Brick

Brick is Castle’s only UI design standard. Apply it to every new or changed
component on Mac, iPad and iPhone. When a pattern is missing, extend this
guide and the shared component together.

## What turns white?

**One solid white shape marks where you are.** In Tasks, the selected row is
white. The app tab, group and view stay gray. Close the task and the white
returns to the group.

![Tasks with a white selection, cracked waiting tasks and editable details on the right](docs/images/brick-tasks.png)

On Mac and iPad, give the white to the first applicable target in this order.

1. In **Search**, highlight what Return will open, or the caret with no results.
   In **Settings**, highlight the open section.
2. On the **page**, highlight the caret, selected item or current action.
   Home uses the castle. Calendar uses today when visible and nothing is
   selected. Agents marks work in progress when the composer is empty.
   On Canvas, highlight one card and outline groups or multiple selections.
3. Fall back to the selected **sidebar row**, then the **active tab**.
   With no target, leave the white out.

Use the window’s [Brick](crates/castle_app/src/ui/brick.rs). Give the current
item a stable `Place` via `stone(Some(place))` or `spot`. The last offer in
prepaint wins.
Use `brick.inks(&place)` so text and icons change contrast as the white moves.
Use a tint for hover and a ring for keyboard focus. Keep drag previews dark.

On iPhone, the [tabs](crates/castle_app/src/ui/phone/tab_bar.rs) offer the
fallback first. The current task group, selected date, profile, edit caret or
search result can take the white. A covered screen stays passive during a
push or a swipe. A modal clears the page’s offer before making its own.
Always give the foreground layer the last opportunity to claim the white.

## Building components

| Element | Rule |
| --- | --- |
| Surfaces | A stone is a dark block on black. Separate stones with 3 px black gaps (`brick::GAP`). Use 4 px corners and 10 px at window corners. Only the white [lights nearby stones](crates/castle_app/src/ui/brick/light.rs). Omit decorative dividers and shadows. |
| Type | Castle Sans 13.5/20 px for UI, Castle Head for headings, Castle Title for titles and Castle Mono for code. Use 16/27 px for [note text](crates/castle_app/src/ui/reading.rs) and `.figures()` for changing numbers. |
| Color | Use [theme tokens](crates/castle_app/src/theme.rs) for all components. `TEXT`, `QUIET` and `MUTED` establish hierarchy. Keep primary buttons gray. Preserve media and user colors. |
| Controls | Reuse [Castle controls](crates/castle_app/src/ui/controls.rs), [wrapping toolbars](crates/castle_app/src/ui/brick/course.rs) and [panels and menus](crates/castle_app/src/ui/panel.rs). Keep actions reachable without hover. |
| Details | Write [sentences](crates/castle_app/src/ui/sentence.rs) in gray. Brighten the words people can act on, as in “Due **Friday**. It should take **30 min**.” |
| Status | Combine labels and [marks](crates/castle_app/src/ui/tasks/stone.rs). Blocked tasks crack, late dates sit lower and [running work](crates/castle_app/src/ui/brick/mark.rs) shows a moving cut. Keep states legible without color or motion. |

## Status color

Color the mark and the short phrase that explains it. Keep titles, branch
names, counts beside headings and surrounding text neutral. Use
[`StatusTone::ink(on_white)`](crates/castle_app/src/theme.rs) wherever the
white can move. Choose the shade for the surface directly behind the mark.
An overdue date on a card keeps its own dark background even on white.

| Color | Meaning |
| --- | --- |
| Blue | In progress, working or syncing |
| Violet | In review |
| Amber | Blocked, waiting for input or offline |
| Green | Done, connected or synced |
| Red | Failed, overdue, conflicted or destructive |
| Slate | Stopped or cancelled |
| Gray | To do, draft or unknown |

Use the same [task marks](crates/castle_app/src/ui/tasks/stone.rs) in
lists, menus, Calendar and Canvas. In code changes, pair green and red
with the addition and deletion signs.

Use [dropdown rows](crates/castle_app/src/ui/controls/dropdown.rs) for choices.
Use the shared menu row height, keep checks on the right and give counts a separate
column. Let long menus scroll within the safe area above the keyboard.

## Calendar colors

Tint the [event](crates/castle_app/src/ui/calendar/entry.rs) and keep a
solid strip of its chosen color along the left edge. Darken the strip on
white so the color survives selection. Keep the title neutral and name
the color in the event's accessible label. In the [color picker](crates/castle_app/src/ui/calendar/color.rs),
check the selected swatch and put **Default** first to clear the color.

Keep the [event editor](crates/castle_app/src/ui/calendar/form.rs) open
and preserve keyboard focus while edits save. Preview changes on the grid.
Reserve **Create event** for new drafts. Move a deleted event straight to
Trash and offer **Undo** beside the event name.

Use the [calendar picker](crates/castle_app/src/ui/calendar/external/view.rs)
to connect calendars from this device. Group calendars by account. The
checkbox and name toggle the connection. For connected calendars, keep
the [eye button](crates/castle_app/src/ui/calendar/external/visibility.rs)
in a separate stone. The same eye sits at the end of each sidebar row.
Press anywhere on that row to show or hide its events. Keep the calendar
color visible and cross out the eye when hidden. Leave the white off.

Show [access problems](crates/castle_app/src/ui/calendar/external/health.rs)
above the grid, with a mark, a short status and a recovery action. Keep the
status visible while checking again, including on iPhone.

In the grid, give a selected external event the same white and color strip
as a Castle event. Show its calendar, read-only status and meeting link in
the inspector. Omit edit and drag controls.

## Motion and layout

The [white block](crates/castle_app/src/ui/brick/block.rs) travels in horizontal
strips, about 0.2 s between neighbors and 0.4 s across a window at the
default [Glitch](crates/castle_app/src/ui/brick/glitch.rs) setting.
Reserve neon green and magenta for moving edges. **Glitch Off** moves one piece.
**Reduce Motion** skips the trip. Inactive windows outline the selection.
Offline sync dims the light. Stop requesting frames when movement ends.
On iPhone and iPad, use **Glitch Off** effects during Low Power Mode or
serious or critical thermal pressure. Keep the saved choice in Settings and
restore its effects automatically. Reduce Motion still takes precedence.

On Canvas, [dissolve the white in place](crates/castle_app/src/ui/brick/dissolve.rs)
when the first card is selected or the selection clears. Let the strips
break into short fragments and fade before they reappear at the card,
sidebar row or tab. Keep the fragments behind the words. Switching directly
between cards still sends the strips across the board. With **Glitch Off**,
fade in one piece. With **Reduce Motion**, change the highlight immediately.
Place `brick.selection_fallback()` before the collection and give each
`brick.selectable(place, selected)` a stable identity even after deselection.

When a keyboard shortcut moves a [task card](crates/castle_app/src/ui/tasks/board.rs),
keep the white, text and focus together. Use a [travel layer](crates/castle_app/src/ui/motion/travel.rs)
inside the board so the card can cross column edges as its neighbors make
room. Start a second move from the card's current position. **Reduce Motion**
places every card in its new slot immediately.

In the [task inspector](crates/castle_app/src/ui/tasks/form/inspector.rs),
keep the surface and action buttons steady. Show only the selected task.
Keep the title in Castle Head and [fade in](crates/castle_app/src/ui/motion.rs)
the status, title and details together over 150 ms. Rapid selections share
one fade. **Reduce Motion** shows the new details immediately.

Use [`brick::heading`](crates/castle_app/src/ui/brick/flick.rs) for Calendar
and People inspector titles. Letters change weight briefly while keeping
their positions and line breaks. When a task becomes unblocked, its crack
closes and the title regains that space. Skip both effects with Glitch Off
or Reduce Motion.

On Mac and iPad, compose a [new task](crates/castle_app/src/ui/tasks/form/entry.rs)
in a centered [dialog](crates/castle_app/src/ui/panel.rs). Keep the list or
board in place beneath the dimmer. The title caret takes the white. Keep focus
inside the dialog and scroll the fields between the header and actions. **More**
expands the same draft. Return focus to the task browser on dismissal.
Use the same centered dialog for new notes and folders on Mac and iPad.
Show the destination beside the heading and keep the name field above
the actions at every width.

Edit an existing task’s [title](crates/castle_app/src/ui/tasks/form/inspector.rs)
in its heading. Keep the same type and position, with **Save** and **Cancel**
in the inspector header.

Keep the [Canvas palettes](crates/castle_app/src/ui/canvas/toolbars.rs)
on the board at every width. Put a grip and a close button at opposite ends.
During a [drag](crates/castle_app/src/ui/ink/dock/drag.rs), keep the palette
dark, outline it and change the grip to a move icon. Use a thinner outline on
the other palette when the two would swap places. Clear both outlines on
release or cancellation.

When someone [drags an element](crates/castle_app/src/ui/canvas/toolbars/placement.rs)
from the palette, show a dark preview at its default size. Center the tool
icon in the preview and snap the outline to the board grid. Place it only
on release over the board. A click or tap still selects the tool so the
next click can place the element or a drag on the board can size it.

Use the same [drawing controls](crates/castle_app/src/ui/ink/tools.rs) on
Canvas, Calendar and notes. Wrap the rail before shrinking tap targets.
Keep pen tips, shape choices and secondary tools in [menus](crates/castle_app/src/ui/ink/tools/menu.rs)
beside the rail. Pair each label with an icon and use the same icon on the
rail when that tool is active. Give the button an accessible name. Put
**Outline** and **Filled** above the shapes and preview the chosen style
in the shape icons. Page long lists within the available space. Show the
active tool’s [color](crates/castle_app/src/ui/ink/tools/styles.rs)
on the rail. Tap the active tool again to choose a width alongside its
options. Remember the color and width per tool across all three surfaces in
the project. Keep event creation in Calendar’s own controls.
Preview wheel adjustments during the drag and save the choice on release.

On iPad, resume the project's last Canvas drawing tool when Apple Pencil
[hovers over the board](crates/castle_app/src/ui/ink/pencil.rs). If there
is no hover, start with the first touch, including its pressure and tilt.
Use **Pen** the first time. Keep finger and trackpad selection available
until drawing starts. Leave controls, editors and placement gestures alone.

Outline selected ink with a dashed line. In Calendar, use the lasso only to
select and move ink. On Canvas and in notes, open actions on selection and
let the lasso button bring them back. Keep the laser and selection out of saved
drawings and undo history. Fade each [laser trail](crates/castle_app/src/ui/ink/mark/laser.rs)
in place on release, including on shared canvases. Stop requesting frames
when the last trail disappears. Require an explicit choice to start an event
draft. Let the user review recognized handwriting in the regular task form
before saving.

In Calendar's **Day** and **Week** views, [pinching the hours](crates/castle_app/src/ui/calendar/pinch.rs)
changes their vertical spacing. Keep the time under the pointer or between
the fingers as long as the ends of the day allow. Keep headings and all-day
entries fixed. Timed entries, ink and quarter-hour targets scale together.

In Calendar's [Year view](crates/castle_app/src/ui/calendar/year.rs), keep
the grid and its drawing surface clear of the [pencil](crates/castle_app/src/ui/ink/dock.rs).
Reserve the same space along the chosen edge when the tools open or close
so the dates stay in place. Give the space back when the tools are hidden.

Use the shared [date and time pickers](crates/castle_app/src/ui/controls/picker.rs)
for schedules and birthdays. Show the value beside its icon. Choose a day or
confirm a time to change the field. Offer **Clear** for optional values.
In [People fields](crates/castle_app/src/ui/controls/people.rs), keep selected
names visible above the search box. Return adds the highlighted match and
leaves the form open.

Use the [Notes editor](crates/castle_app/src/ui/note_editor/field.rs) for the
body of a [person’s profile](crates/castle_app/src/ui/people/editor.rs). Keep
the name in its own field. **Expand** and **Collapse** resize the same editor
so the selection, formatting and undo history stay with the draft.

In [Agents](crates/castle_app/src/ui/coding/transcript/message.rs), give each
message a full-width stone with the same body type and padding for both
speakers. Keep conversation text bright and use the quieter gray for tool
commands and filenames. Color only the running verb and status mark.
Use a lighter stone for user messages and announce the sender to
screen readers. Start directly with the text. Leave 6 px above and below
each message in addition to the 3 px gap between stones. Tint only the
message under the pointer. Reserve room beside the text for **Copy** so it
stays in view as a long message scrolls. Reveal it on hover or keyboard focus
and keep it visible on touch screens.

[Remote Agents](docs/remote-agents.md) uses the desktop
[conversation layout](crates/castle_app/src/ui/coding/view.rs), turn renderer
and composer frame. Keep the latest message beside the composer and preserve
the reader’s position when they scroll back. From 860 pt of page width,
show Changes beside the chat. Below that width, replace the transcript with
Changes and keep the composer available. Return to the request preview before
offering an approval. Keep the iPhone thread list one Back action away.

Use the [shared review editor](crates/castle_app/src/ui/coding/review.rs)
for a complete patch. Keep the file title, change counts and comment action
together. Keep the comment button inside the gutter so a selection can
start at the first character. Leave line numbers and signs out of copied
text. Give touch users a visible action for selected lines. Show a
selectable, read-only patch when the text is incomplete. Fit a new or
changed image beneath its file header. Keep draft comments and
[Castle items](crates/castle_app/src/ui/coding/attachments.rs) in the same
scrollable chip row. On touch screens, give the library picker the space
of the conversation and return to the same draft after a choice.

When an [approval](crates/castle_app/src/ui/coding/asks.rs) interrupts a
draft, leave all choices dark. Explain how to choose with the keyboard
and return focus to the draft after the decision. In the
[composer](crates/castle_app/src/ui/coding/composer.rs), show shortcuts
only when they apply. Preview the next queued message while running and
let the whole list scroll in place when paused.

In the Agents sidebar, clicking the project name expands or collapses its
chats. Put terminal tabs inside their own drawer, above the active shell.
Keep local commands clearly labeled beside the draft before submission.

Open [chat file previews](crates/castle_app/src/ui/coding/media_preview/view.rs)
in the same right panel as Changes. Keep the conversation usable beside
the preview. At narrow widths, replace the transcript and keep the composer
below. Show the filename and a visible close button above the preview.
For [Markdown files](crates/castle_app/src/ui/coding/source.rs), keep
**Preview** and **Source** in the header. Start in **Preview** unless
the link specifies a line. Keep both views selectable and preserve each
view’s position when switching.
Fit images and video without cropping. Let audio controls determine the
height of their panel. Keep HTML inside the panel and below Castle menus.

Mac and iPad share the top bar and sidebar. [iPhone](crates/castle_app/src/ui/phone/mod.rs)
uses the same theme with bottom tabs and per-tab history. Use
[`self.metrics()` and `self.policy()`](crates/castle_app/src/ui/form_factor.rs)
for device sizes and behavior.

On [Library Home](crates/castle_app/src/ui/library/home.rs), put recently
edited notes above the [collection folders](crates/castle_app/src/ui/library/collections.rs).
Use equal-width tiles for folders, with the note count opposite the folder icon.
Give the **Collections** heading a chevron and make the whole row open the
full grid. Keep the heading between the notes and folders in arrow-key order.
Inside a collection, respect the saved list or grid view.

Open [Search](crates/castle_app/src/ui/search_palette/view.rs) from the exact
bounds of its top bar stone. Keep the top right corner fixed and reveal any
extra width over the neighboring stones as the results unfold. Keep results
at their final width throughout. **Reduce Motion** shows the full panel at once.

List apps first in top bar order, with the same icons and names. Highlight
the first matching app as soon as someone types the start of its name.
Keep the keyboard selection steady when project results arrive. Return
opens the highlighted item.

On desktop, [interface zoom](crates/castle_app/src/ui/zoom.rs) scales the
whole layout. Keep Brick measurements in logical pixels and use
`window.viewport_size()` for breakpoints. Convert bounds to native window
points with `zoom::native_bounds` when positioning an embedded view.
In the project menu, put the current percentage between the minus and
plus buttons. Press the percentage to return to 100%.

## Touch navigation

- Start each iPhone tab with its content. Fit local controls into one
  [row](crates/castle_app/src/ui/phone/top_bar.rs) and omit the row when
  empty. Leave the tab name and destination menu out of the header.
  Keep named Back buttons and titles on pushed screens. Give touch targets
  at least 44 pt and include a visible alternative for drag gestures.
- Use icons for the bottom buttons. Keep the due count and full accessible
  names. Show button labels only while [editing the tabs](crates/castle_app/src/ui/phone/more_menu.rs).
  Keep the preview visible as the list scrolls above it.
- Keep the [action row](crates/castle_app/src/ui/phone/actions.rs) above
  the tabs on browsing screens. In landscape, move those actions to the
  header. Give the keyboard and bars their own space once. Keep the final
  list row and the text under the idle pencil readable.
- Use [elastic scrolling](crates/castle_app/src/ui/elastic.rs) for vertical
  touch lists, forms and readers. Let the content follow a pull past either
  end with resistance, even on a short page. Keep navigation fixed and the
  scroll position at the edge. Spring back on release, or return immediately
  with Reduce Motion. Preserve horizontal swipes, drawing and sheet dismissal.
- A [search opened from a browsing screen](crates/castle_app/src/ui/phone/search/return_path.rs)
  offers a way back to that screen. A hit returns to the same results with
  the keyboard dismissed. Keep the original route and save guards intact.
- Keep iPad on the shared desktop layout at every width. Below 800 pt the
  sidebar becomes an overlay. Dismissing it restores the prior focus.
  Reserve space for touch controls that are revealed on hover on Mac.
- On iPad, [hold an app and slide](crates/castle_app/src/ui/top_bar/scrub.rs)
  across the top bar to switch as the finger reaches each app. Lifting
  keeps the last app open. A quick swipe still steps one app or scrolls
  the strip when the icons don't fit.

## Before merging

- Check narrow and wide layouts, empty, disabled and error states, keyboard focus, touch, VoiceOver and Reduce Motion.
- [Test selection and dismissal](crates/castle_app/src/ui/tasks/form/desktop_tests/brick.rs), including contrast on dark and white. Run `cargo xtask check-gpui` and include screenshots of affected layouts in the pull request.
