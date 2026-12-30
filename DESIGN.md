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
| Color | Use [theme tokens](crates/castle_app/src/theme.rs) for all components. `TEXT`, `QUIET` and `MUTED` establish hierarchy. Keep primary buttons gray. Reserve `DANGER` for errors and destructive actions. Preserve media and user colors. |
| Controls | Reuse [Castle controls](crates/castle_app/src/ui/controls.rs), [wrapping toolbars](crates/castle_app/src/ui/brick/course.rs) and [panels and menus](crates/castle_app/src/ui/panel.rs). Keep actions reachable without hover. |
| Details | Write [sentences](crates/castle_app/src/ui/sentence.rs) in gray. Brighten the words people can act on, as in “Due **Friday**. It should take **30 min**.” |
| Status | Combine labels and [marks](crates/castle_app/src/ui/tasks/stone.rs). Blocked tasks crack, late dates sit lower and [running work](crates/castle_app/src/ui/brick/mark.rs) shows a moving cut. Keep states legible without color or motion. |

## Motion and layout

The [white block](crates/castle_app/src/ui/brick/block.rs) travels in horizontal
strips, about 0.2 s between neighbors and 0.4 s across a window at the
default [Glitch](crates/castle_app/src/ui/brick/glitch.rs) setting.
Green and magenta appear only on moving edges. **Glitch Off** moves one piece.
**Reduce Motion** skips the trip. Inactive windows outline the selection.
Offline sync dims the light. Stop requesting frames when movement ends.

Use [`brick::heading`](crates/castle_app/src/ui/brick/flick.rs) for changing
inspector titles. Letters change weight briefly while keeping their positions
and line breaks. When a task becomes unblocked, its crack closes and the title
regains that space. Skip both effects with Glitch Off or Reduce Motion.

A [new task](crates/castle_app/src/ui/tasks/form/entry.rs) starts above the list
or board. Its caret takes the white. More opens the full editor on the same draft.

Mac and iPad share the top bar and sidebar. [iPhone](crates/castle_app/src/ui/phone/mod.rs)
uses the same theme with bottom tabs and per-tab history. Use
[`self.metrics()` and `self.policy()`](crates/castle_app/src/ui/form_factor.rs)
for device sizes and behavior.

In [Agents](crates/castle_app/src/ui/coding/transcript/message.rs), give each
message a full-width stone with the same body type and padding for both
speakers. Use a lighter stone for user messages and announce the sender to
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
together. Give touch users a visible action for selected lines. Show a
read-only patch when the text is incomplete. Keep draft comments and
[Castle items](crates/castle_app/src/ui/coding/attachments.rs) in the same
scrollable chip row. On touch screens, give the library picker the space
of the conversation and return to the same draft after a choice.

When an [approval](crates/castle_app/src/ui/coding/asks.rs) interrupts a
draft, leave all choices dark. Explain how to choose with the keyboard
and return focus to the draft after the decision. In the
[composer](crates/castle_app/src/ui/coding/composer.rs), show shortcuts
only when they apply. Preview the next queued message while running and
let the whole list scroll in place when paused.

## Touch navigation

- On iPhone, put a named Back button or the destination menu in the
  [header](crates/castle_app/src/ui/phone/top_bar.rs). Keep touch targets
  at least 44 pt high. Include a visible alternative for drag gestures.
- Keep the [action row](crates/castle_app/src/ui/phone/actions.rs) above
  the tabs on browsing screens. In landscape, move those actions to the
  header. Give the keyboard and bars their own space once. Keep the final
  list row and the text under the idle pencil readable.
- A [search opened from a browsing screen](crates/castle_app/src/ui/phone/search/return_path.rs)
  offers a way back to that screen. A hit returns to the same results with
  the keyboard dismissed. Keep the original route and save guards intact.
- Keep iPad on the shared desktop layout at every width. Below 800 pt the
  sidebar becomes an overlay. Dismissing it restores the prior focus.
  Reserve space for touch controls that are revealed on hover on Mac.

## Before merging

- Check narrow and wide layouts, empty, disabled and error states, keyboard focus, touch, VoiceOver and Reduce Motion.
- [Test selection and dismissal](crates/castle_app/src/ui/tasks/form/desktop_tests/brick.rs), including contrast on dark and white. Run `cargo xtask check-gpui` and include screenshots of affected layouts in the pull request.
