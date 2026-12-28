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

## Before merging

- Check narrow and wide layouts, empty, disabled and error states, keyboard focus, touch, VoiceOver and Reduce Motion.
- [Test selection and dismissal](crates/castle_app/src/ui/tasks/form/desktop_tests/brick.rs), including contrast on dark and white. Run `cargo xtask check-gpui` and include screenshots of affected layouts in the pull request.
