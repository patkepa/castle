# Brick, first step: the white block and its light

**Goal:** Find out whether the moving white block and its light run smoothly in the real app, before anything else is restyled.

**Spec:** `docs/design/brick/README.md` on branch `design/brick`, rules 1 and 2. Port the motion from `src/engine.js` next to it (`B.aim`, `B.tick`, `B.paint`, `L.from`, `L.cast`), with the values for Glitch at Medium.

**What you will see:** In Tasks, the selected row is solid white with black words. In every other section, the current tab is. When you open Tasks, pick another task or press an arrow key, the white breaks into strips, crosses the window and closes up again. Rows and tabs near it get brighter. Everything else keeps today's look, so the app will look half-finished.

**Architecture:** Each task row and tab gets a painted background, called a stone. GPUI measures the whole window before it paints any of it. The stones report where they are while they are measured, then the block takes its next step, and then everything is painted. That way the stones, the light and the strips always agree. The tab highlight in `ui/motion.rs` already works like this. The springs are GPUI's own `SpringConfig::step`.

**Start from:** a new local branch `feat/brick` off `feat/agents`, in its own worktree, `../castle-brick`. `feat/agents` already rewrote the tab highlight that the block replaces, so that it follows the three-finger swipe on iPad.

**Constraints:**

- iPhone screens do not change.
- With Reduce Motion on, the white jumps and nothing else moves.
- Once the white has landed, the window asks for no more frames.
- 95% of frames take 8 ms or less to draw in a release build. The note editor had the same limit.
- No new dependencies. Leave the work uncommitted and push nothing.

## Files

All paths are in `crates/castle_app/src/ui/`.

| File | What it holds |
| --- | --- |
| `brick/light.rs` (new) | How bright a stone is |
| `brick/block.rs` (new) | Where the white block is, its strips and their springs |
| `brick.rs` (new) | `Brick`, a shared handle kept on `CastleApp`, and all painting |
| `top_bar.rs`, `tasks/browser.rs`, `shell.rs` | Tabs, task rows and the window use it |
| `tasks/form/desktop_tests/brick.rs` (new) | Window tests, beside `browsing.rs` and `drag.rs` |

```rust
// brick/light.rs
pub(super) fn light(stone: Bounds<Pixels>, white: Bounds<Pixels>) -> f32; // 0 to 1
pub(super) fn gray(base: f32, light: f32) -> u8;

// brick/block.rs
impl Block {
    /// Keeps the block at `place` or sends it there. True if it needs another frame.
    pub(super) fn step(&mut self, place: Option<(Place, Bounds<Pixels>)>, now: Instant, jump: bool) -> bool;
    pub(super) fn strips(&self) -> Vec<Strip>;              // bounds, corners and color edge; empty at rest
    pub(super) fn outline(&self) -> Option<Bounds<Pixels>>; // where the light comes from
    pub(super) fn is_on(&self, place: &Place) -> bool;      // whether the words there are black
}

// brick.rs
pub(super) enum Place { App(usize), Task(SharedString) }
impl Brick {
    pub(super) fn stone(&self, base: f32, place: Option<Place>) -> impl IntoElement;
    pub(super) fn offer(&self, place: Place, bounds: Bounds<Pixels>);
    pub(super) fn flight(&self) -> impl IntoElement;
    pub(super) fn is_on(&self, place: &Place) -> bool;
}
```

## Steps

1. **Measure today's Tasks list** (`tasks/form/desktop_tests.rs`)
   - This is the main risk. Every frame of a move draws the whole window again, and the list builds every row, even those out of view.
   - Add an ignored test, `task_list_draw_times`, like `large_library_draw_times`: 50, 500 and 1,000 tasks in a 1440 × 900 window, 120 redraws each. Print the median, the 95th percentile and the slowest.
   - If 50 tasks take more than 8 ms, stop and report. If only 500 or more do, go on. The iPhone list already builds just the rows in view with `gpui::list`, and the desktop list can do the same before release.
2. **Light** (`brick/light.rs`)
   - `light` is `e^(−gap ÷ (64 + 0.6 × √(area of the white)))`. `gray` is `14 + base + 23 × light`, never below 6.
   - Test beside a white of 832 × 53: 37 at a gap of 3, 22 at a gap of 190, 14 far away, and 57 at a gap of 3 with base 20.
3. **Block** (`brick/block.rs`)
   - A new place starts a move from wherever the strips are. If the same place moves, because of scrolling, resizing or a swipe, the block goes along without strips.
   - It is put down at once if `jump` is set, if it had no place before, or if the new place is out of view.
   - Tests at 60 and 120 frames a second: it reaches the next row within 0.2 s and the far end of the window within 0.4 s. A new place halfway through moves no strip at that moment. `jump` leaves no strips.
4. **Painting** (`brick.rs`, `shell.rs`)
   - `stone` is the first child of a row or tab. It paints its gray, a 1 px lighter edge facing the white, and the white itself once the block rests there. A stone with a place offers the part of itself that is in view. The last offer in a frame wins, so a selected row beats the current tab.
   - `flight` is the last child of the column in `shell.rs`, so menus and dialogs stay above it. It takes the block's step before anything is painted, then paints the strips in `#ff2d9b`, `#1fff95` and white.
   - Words change color in the frame after `is_on` changes, so `step` asks for that frame too.
5. **Tabs and task rows** (`top_bar.rs`, `tasks/browser.rs`)
   - Both sit on black, and stones have 4 px corners. Task rows stay 56 px high with a stone 3 px shorter, which leaves the gap.
   - Tabs have base 20 when selected and 0 otherwise. The selected tab offers the position from `preview_app`, so the white follows a three-finger swipe.
   - Rows lose the blue edge, the gray fill and the divider lines, and have base 0. Hover adds 5% white. On the white, the title is `#000000`, and the second line, the date and the checkbox are `#565656`.
   - Board view and a list with no selected task leave the white on the tab. While a document tab is selected or the project chooser is open there is no white, and today's highlight stays.
   - Tests: the five below, plus `the_white_flies_from_the_tab_to_the_selected_task`, `the_white_stays_on_the_tab_without_a_selected_task`, `reduced_motion_moves_the_white_at_once` and `a_landed_block_asks_for_no_more_frames`. The existing `the_tab_background_moves_between_stationary_buttons` has to look for the white instead of today's gray.
6. **Frame times and checks**
   - Built with `CASTLE_FRAME_TIMES=1`, the app shows its last move at the bottom left: number of frames, 95th percentile and slowest, from the start of `render` to the end of painting. Read it with `option_env!`, since an iPad can only get it at build time.
   - `cargo xtask format --check` and `cargo xtask check-gpui`.

**Review focus**, each with its test:

- The selected row is half hidden under the toolbar: `strips_stay_out_of_the_toolbar`.
- The selected task is finished, filtered out or deleted during a move: `the_white_moves_on_when_its_task_disappears`.
- Someone holds the down arrow: `repeated_arrows_turn_the_white_without_a_jump`.
- The selected task is dragged, so its copy is not on the white: `a_dragged_task_keeps_light_words`.
- The selected row is swiped sideways on iPad: `a_swiped_row_takes_the_white_along`.

## Try it

```sh
# Mac, on a copy of the sample project
SCRATCH=$(mktemp -d) && cp examples/Library.castle "$SCRATCH/brick.castle"
CASTLE_FRAME_TIMES=1 cargo run --locked --release -p castle-app -- --library "$SCRATCH/brick.castle"

# iPad, connected and unlocked
CASTLE_FRAME_TIMES=1 cargo xtask ios tablet flash
```

| Check | Passes when |
| --- | --- |
| Frame times on Mac and iPad | 95% of the frames in a move take 8 ms or less |
| Holding the down arrow for 5 seconds | The white keeps up and never jumps |
| Clicking another task during a move | The white turns there from where it is |
| Next to the mockup | It feels the same to you |

Then stop, whatever the result. The rest of the redesign gets its own plan once you say this works.

## Not in this step

The castle and the home screen, the other sections, fonts and colors, sentences, cracks and crooked dates, a Glitch setting, the light while offline or behind another app, and iPhone.
