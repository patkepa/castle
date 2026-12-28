# Brick on iPhone and iPad

Migration plan for `feat/brick` · 28 December 2026

**Make it easy to capture something with one hand, find it again, and get back to what you were doing.** Rebuild all eight iPhone destinations around those journeys. On iPad, refine touch, window resizing and input within the existing layout. Follow [Brick](../DESIGN.md) and use the [Tasks reference](images/brick-tasks.png) as the visual baseline.

## Implementation and review

The phone shell now uses Brick across the eight destinations. The iPad changes keep the desktop navigation, restore focus after sidebar dismissal, and make touch controls easier to reach. The [app guide](../crates/castle_app/README.md#iphone-and-ipad-devices) explains the new actions. Checked items below describe implemented work. Open items include broader device and release checks.

**Simulator captures** use the sample project on an iPhone 18 Pro and an 11-inch iPad Pro. These are separate from the design sketches below.

| Start | Find and return | Keep your place |
| --- | --- | --- |
| [![Todo list](images/brick-ios/phone.png)](images/brick-ios/phone.png) | [![Notes search restored to Listening Garden](images/brick-ios/results.png)](images/brick-ios/results.png) | [![Listening Garden with the Results button](images/brick-ios/note.png)](images/brick-ios/note.png) |

| Browse | Work with a record | Other destinations |
| --- | --- | --- |
| [Calendar](images/brick-ios/calendar.png) | [Task details](images/brick-ios/detail.png) | [Canvas](images/brick-ios/canvas.png) |
| [Documents](images/brick-ios/docs.png) | [Expanded mentions](images/brick-ios/mentions.png) | [Agents before pairing](images/brick-ios/agents.png) |
| [People profile](images/brick-ios/profile.png) | [iPad task board and sidebar](images/brick-ios/ipad.png) | [Motion settings](images/brick-ios/motion.png) |

**Verification on `feat/brick-mobile`** used `feat/brick` at `ed20dfd`. Formatting and `cargo xtask check-gpui` passed, with 1,122 tests passing and ten ignored by the normal run. Both phone scrolling probes ran separately in the debug build. Their timings include concurrent compilation and cannot establish release performance. The iPhone and iPad preview builds used separate simulator identifiers and sample data.

- The simulator journey starts at Todo, searches for “garden”, selects Notes, opens Listening Garden, and returns via Results to Todo. The query, scope and selected note survive the return. Opening the arrow beside Leo Park shows the passage that links to the note without navigating away.
- The [phone tests](../crates/castle_app/src/ui/top_bar/tests/phone.rs) check narrow action rows, selection, keyboard navigation, cancelled Back, Motion and arranging tabs without dragging. The [task tests](../crates/castle_app/src/ui/tasks/phone/toast/saving_tests.rs) also reopen a project after filtered capture to check that the new task exists once.
- The [tablet tests](../crates/castle_app/src/ui/top_bar/tests/tablet.rs) cover the 799, 800 and 801 pt breakpoint, focus after dismissal, toolbar reachability and gestures.
- Physical-device frame times, Pencil, VoiceOver, live pairing, dictation and the full restore and conflict matrix still need a device review.

## Scope by device

| Device | Planned work | What stays |
| --- | --- | --- |
| iPhone | Redesign the shell and all eight destinations in phases 1–5. The nine sketches below apply to iPhone. | Four pinned tabs plus More, saved tab order, per-tab history and phone editing behavior. |
| iPad | In [phase 6](#6-polish-the-existing-ipad-layout), fix gaps in touch access, resizing, focus and Brick feedback. Verify Pencil, keyboard and gesture support. | The shared Mac and iPad top bar, sidebar, document tabs and inspectors, including in narrow Split View. |
| Mac | Check shared changes for regressions. | Existing layout, shortcuts and pointer behavior. |

Keep bottom tabs, the action row and the new Results return path exclusive to `FormFactor::Phone`. A narrow iPad window still uses `FormFactor::Tablet`. Preserve the Rust and GPUI application, project format, save paths, sync protocol, permissions, Markdown reader, source editor and Canvas interactions.

## What it should feel like

![Three proposed phone layouts. Today is white on the task list, the Listening Garden result is white in Search, and the caret is white in the open note.](images/brick-ios-flow.png)

*The nine screens in this plan are design sketches based on the sample project, with illustrative data. The middle screen shows results after the keyboard has been dismissed. The last shows editing with a hardware keyboard.*

- **Capture.** From Today, tap **New task**, type a title with a date and tag, then tap **Add**. Show the interpreted fields before submission. After a successful Add, clear the title and keep focus ready for another task. **Done** returns to the list. On failure keep everything typed, with Retry within reach. If the task falls outside the current filter, say where it went and offer **View**. Never silently change the filter.
- **Find and return.** From Today, tap **Search project**, type “garden” and choose **Notes**. Open **Listening Garden**, edit a line, then tap **Results**. Restore the query, scope, highlighted result and scroll position with the keyboard down. **Back to Todo** returns to the same part of Today. A cancelled edge swipe changes nothing.
- **Plan a day.** Tap a task, change its due date in the sentence, open Calendar and inspect that day. Move an event by touch or change its time via Edit. Switch back to Todo. The open task still shows the revised date. Complete it and tap **Undo** while the save is pending. The task returns once, in the right group.

![Task details with editable phrases, a selected event with resize handles and a person’s profile with linked records.](images/brick-ios-workspaces.png)

## The iPhone layout

| Area | Proposed behavior |
| --- | --- |
| Header | One row of stones at least 44 pt high. Menu at the root opens all eight destinations and shows the project and sync state. Pushed screens name the Back destination. Use the middle for the current screen or path and the trailing edge for local actions. Keep the full title in the page when it needs to wrap. |
| Content | One scrolling column. A task row has a separate completion target, up to two title lines, one useful detail and a date. A detail page has a compact status, title, editable sentences and the record’s content. Offer less common fields through **Edit all fields**. Preserve each list’s scroll anchor by item ID. |
| Reachable actions | On the four main browsing screens, place **Search project** and a gray **New task**, **New event**, **New note** or **New person** directly above the tabs. Local **Filter** affects only the current list. Keep creation available inside eligible folders. Hide unavailable actions, and give detail views the extra space. |
| Tabs | Five fixed stones. Default to Todo, Calendar, Documents, People and More. Keep saved order, four pinned slots, the due count and each tab’s own stack. More opens the remaining destinations, initially Agents, Canvas, Search and Settings. Name the active destination in the header and mark it in More. Use short visible labels such as Docs and full accessibility names. When labels no longer fit, keep all five icons and name the current destination in the header. |
| Landscape | Keep the existing physical edge and slot order in both rotations. Use a side column for the five tabs. Move the two browsing actions to the header, combining secondary actions under the menu when needed. Preserve the full working height for the grid, editor and board. |
| Keyboard and sheets | Reserve space once for the safe area, dock, actions or keyboard. Hide the tabs and browsing actions under the software keyboard. Keep the focused line, picker, Add, Save, Send and Done visible. A compact picker opens next to its field or above the keyboard. Long forms get a full screen. Allow scrolling inside short sheets. |

**Keep the last row usable.** Lay the page between the bars. Retire the floating capsule and circular add button together with the hard-coded 96 px bottom clearance. Give feedback a measured place above the actions. When the keyboard opens, keep any active Undo above it and pause its timeout while assistive focus is on it. Checkpoint errors and draft conflicts stay available after any short notice disappears.

**Keep gestures predictable.** A tap switches tabs. Tapping the active tab returns to its root through the existing edit guards, then scrolls to the top when already there. Scrubbing switches between pinned tabs without activating More or starting creation. Allow drag, **Move earlier** and **Move later** in Arrange Tabs. Preserve the active destination when its slot changes. Keep edge Back for pushed screens, row swipes for tasks and inner gestures for the board, graph, calendar and drawing. The gesture that first claims the touch keeps it until release or cancellation. Give every gesture a visible action.

**Return to the right place.** Opening Search from a browsing action records its origin. Opening a result goes through the owning tab and records the destination ID and depth. Back first dismisses a picker or child editor, then returns from that result to Search. Use the normal save and discard checks before leaving. Direct tab selection ends this temporary return path. Entering Search from its tab uses ordinary tab behavior. Project switches clear return targets, queries, results and stale callbacks. Avoid a second navigation stack.

## Where the white goes on iPhone

Use the window’s existing [Brick](../crates/castle_app/src/ui/brick.rs). Only the foremost interactive screen participates. Choose the first applicable target below. If none is visible, show no white. A selected tab or filter that loses the white stays identifiable in gray and in accessibility state.

| Priority | Target |
| --- | --- |
| 1. Frontmost menu, sheet, picker or command palette | The current choice, the result Return opens, or the editing caret. A confirmation without a selection has no white. Never default to a destructive action. |
| 2. Search screen | The visible result Return opens. With no valid result, use the focused query caret. Clear stale selections while a new query is pending. |
| 3. Editing | The focused text caret or text selection. Keep the normal insertion and composition behavior. Avoid a second white cursor or a trip across the screen on each keystroke. |
| 4. Current item | A selected task’s status stone, event, person, single card, spreadsheet cell or open settings section. The active field or picker supersedes it. Outline multiple cards and groups. Running agent work can take the white when the composer is empty and unfocused. |
| 5. Current context | Today or the chosen Todo group, today’s date when visible in Calendar, the castle on Documents home or project opening, then the active tab or More. An unobstructed full-screen player has no app selection. |

A press gets immediate feedback without changing selection on touch-down. During a swipe, move the existing mark with its surface. Keep the screen beneath passive, including copies of the same item. Transfer the white once when a swipe finishes. Cancellation keeps it with the original screen. Track the finger during a tab scrub, then settle on the destination. Never wait for animation before accepting another tap.

Use `stone`, `spot`, stable `Place` identities and `brick.inks`. Keep 3 px black gaps, 4 px stone corners and 10 px outer corners. Use Castle Sans 13.5/20 for interface text, Head and Title for hierarchy, Mono for code, 16/27 for reading and tabular digits for counts. Keep user colors and media intact. Use words and marks together for blocked, late, working and offline states. Reserve `DANGER` for errors and destructive actions.

Allow about 0.2 seconds to move between neighbors and 0.4 seconds across the screen. Green and magenta belong only on the traveling edges. Glitch Off keeps one piece. Reduce Motion skips travel, bounce, rotation and flicker, retaining the saved Glitch choice. Inactivity outlines the selection. Offline sync dims the light and shows a readable status. A settled, idle screen stops requesting animation frames.

![A single selected Canvas card, work in progress in a Remote Agents thread, and the Motion section of Settings.](images/brick-ios-more.png)

## Delivery order

Code paths below are relative to [the UI module](../crates/castle_app/src/ui/) unless otherwise indicated. Each step should leave the branch usable. Build the first two journeys end to end before converting the remaining screens. Document new patterns in [DESIGN.md](../DESIGN.md) alongside their helpers. Keep phone and tablet changes independently reviewable.

### 1. Establish the baseline and connect Brick

- [ ] Capture existing iPhone screens and matching iPad views using a disposable project. Include a narrow iPad window and a full-width one for comparison in phase 6. Cover startup, all eight phone destinations, active input, a failed save, a modal and rotation. Record scroll and animation timings. Verify VoiceOver can navigate and activate a row on both devices.
- [x] Initialize the existing device-local Glitch setting for the phone in `mod.rs`. In `shell.rs`, extend the existing iPad Reduce Motion refresh to iPhone. Keep Pencil setup tablet-specific. Update the light and schedule the final paint pass from the phone shell without duplicating the iPad pass.
- [x] In `phone/mod.rs`, account for the existing `brick.flight()` call in `search_palette/view.rs` when the palette is open. Skip the phone shell’s own pass in that case. Run one pass after all eligible offers, including deferred overlays. The last offer wins during prepaint. Put the fallback tab first, then content and finally the topmost overlay. Ensure a dock painted last cannot override a selected item. Suppress covered layers and reset stale targets during project changes and fullscreen playback.
- [ ] Test an active tab, a selected item, a picker over it and a cancelled Back swipe. Verify the same ID on two layers cannot paint twice. Exercise dismissal, removal of an offscreen item, contrast, background and resume, and idle frames. Add these cases beside the iPhone tests in `phone/`.

### 2. Rebuild the shell and Todo

- [x] Keep the iPhone sizing and behavior in `PHONE_METRICS` and `PHONE_POLICY` in `form_factor.rs`. Read them through `self.metrics()` and `self.policy()`. Keep shell tabs in `phone/` and extract distinct screens beside their features. Reuse `../theme.rs`, `controls.rs`, `brick/course.rs`, `panel.rs`, `sentence.rs` and accessible GPUI Kit controls. Keep feature state and actions in each feature. Use platform conditionals only for native APIs.
- [x] Rebuild `phone/{top_bar,tab_bar,more_menu,dock,mod}.rs`. Preserve the behavior of `phone/navigation.rs` and `phone/stack.rs`, saved tab keys, focus and deep links. Replace `phone/orb.rs` placement with the action row. Update `tab_bar_clearance`, `TopBar::over` and toast placement together. Check the phone inset used by `scroll_clearance`, `ink/dock.rs` and `calendar/resize/touch.rs`. Test bottom and side hit regions, including the final item.
- [x] Keep the virtualized `tasks/phone/list.rs` and Today default with no automatic first selection. Open group selection from the current group’s name. Reuse `tasks/stone.rs` for progress, cracks on blocked tasks and lowered dates on late tasks. Keep counts, filters, collapsible Completed, touch feedback, swipes and [Undo and recovery](tasks.md).
- [x] Rework `tasks/form/quick.rs`, `tasks/phone.rs` and `tasks/phone/{detail_view,pickers,toast}.rs`. Use a compact status selector, editable title and notes, then sentences such as “Due **Friday**. It should take **30 min**.” Keep all statuses, checklist, relations, dates, deadlines, reminders, repeat, people, groups and tags reachable. Expand capture into the full form with its draft intact. Preserve autosave, explicit form Save, retry, discard and conflict review.
- [ ] **First review.** On a small phone, capture two tasks, expand one draft, change a due date, complete and undo during a save, leave and return. Verify no lost text, unexpected jumps, duplicate saves, covered rows or second white shape. Review this flow before applying the pattern elsewhere.

### 3. Connect Search, Documents and editing

- [x] In `phone/search.rs`, retain recents, scoped groups, See All, index fallback, debounce and stale-reply rejection. Keep the existing search backend in `phone/search/find.rs`. Replace tinted tiles and inset separators with stones. Give results a stable identity. Arrows move the highlight. Tap and Return open the same target. In `text_input.rs`, handle Return for phone Search without changing other uses of `TextInputKind::Search`. Keep local filter fields and command-palette actions independent.
- [ ] Exercise the temporary Results path in `phone/search/return_path.rs`, `phone/navigation.rs` and `phone/stack.rs`. Handle a deleted target, a result already open, a declined navigation and a changed project. Include the temporary return in the edge gesture even when the destination normally has zero stack depth. Support `castle://` links and notification entry without fabricating a Results path.
- [x] Build a compact Documents home in `phone/documents.rs` with a small castle, project name, recent notes and visible collections. Reuse `library/home.rs` data and `library/view.rs` lists. Keep folders one column wide. Include new note, placement, context actions, Trash and per-folder scroll restoration. Shorten the introduction on small screens so the first collection stays visible.
- [x] In `notes.rs` and `note_editor/session.rs`, connect the phone editor’s pen to the shared Brick and offer backlinks through **Connections**. Keep long text on one reading surface. Retain Markdown, source mode, links, selection handles, formatting, paste, dictation and drawing. Reuse `TextInput::with_cursor` for custom fields and the existing GPUI Kit caret helper for compatible inputs. Keep composition, selection and undo intact.
- [ ] Verify spreadsheet browsing and cell editing from Documents, plus playlists, attachments, previews, playback and fullscreen return. Adapt their phone containers where necessary. Respect dirty cell and source guards. On conflict, leave the draft copyable. A pending checkpoint means the edit was saved. Retry only the checkpoint.
- [ ] **Second review.** Reproduce the illustrated journey with touch and hardware keys. Repeat with a long note, accented and Japanese input, keyboard rotation, another tab’s draft and a missing result. Verify Back restores the same visible result without reopening the keyboard.

### 4. Finish Calendar, People, Canvas and Remote Agents

| Area and code | Work and acceptance |
| --- | --- |
| Calendar · `calendar/phone.rs` | Start on Day. Give the date, Previous, Today and Next real touch targets. Keep the time grid, all-day tasks, event details and edit screens. Tap to open or hold to move or resize. Use a time picker when overlapping or short events leave too little room for independent handles. Test overlapping events, repeat scope, undo, end-of-day scrolling and one-finger ink. Drawing must never create an event. |
| People · `people/phone.rs` | Keep Contacts and Graph as explicit choices. Show searchable alphabetical rows with real photos or initials. Use a single profile with tappable relationships and editing. Return to the originating letter or graph position. Cover no matches, missing photos, graph filters and unsaved edits. |
| Canvas · `phone/canvas_tab.rs` | Offer a Boards picker with existing open and create commands, including from an open board. Keep tools compact, with Find, Fit, undo, drawing and inspector actions reachable. Test pan, pinch, single and multi-selection, connections, card editing, live presence, saved viewport and unsaved navigation. |
| [Remote Agents](remote-agents.md) · `remote_agents/view.rs` | Use Brick thread rows, a work mark and a compact composer in the phone view. Open a thread from the list, then show Changes or a request on demand. Keep host, access level and request preview explicit. Check unpaired, connecting, offline, view-only, control, approval, revoked and reconnect states. Keep drafts, Stop and read-only diffs. Never replay an uncertain send or approve by default. |

### 5. Finish settings, startup and recovery

- [x] Rebuild `phone/settings.rs` using the shared project, motion and dictation controls in `view_settings/`. Include Arrange Tabs, Markdown Help and version. Keep Switch Project, Trash and Sync & devices easy to find. Route the settings shortcut to the same phone experience. Expose Off, Low, Medium and High, explaining when Reduce Motion overrides them.
- [ ] On iPhone, verify launch into the last available project or sample, opening, missing project, empty recents, Files import as a copy, create, export, recovery archive, pairing, offline changes, conflict review and restore. Keep project identity visible during consequential actions. Preserve system Files and permission dialogs.
- [ ] Finish menus, contextual actions, keyboard accessories, dictation, save feedback, empty, loading, read-only, disabled, retry and unavailable states in every workspace. A useful empty state offers one relevant action, such as **Clear filter** when tasks are hidden. Keep errors close to the affected item with a recovery action. Remove obsolete phone-only colors, shadows, dividers and animation paths.

### 6. Polish the existing iPad layout

Start from the iPad captures in phase 1. Keep the existing interaction wherever it passes the checks below. Reproduce each issue, add a focused regression test, then make the smallest change that resolves it. Use `TABLET_METRICS` and `TABLET_POLICY` for tablet differences.

- [ ] **Resizing and toolbars.** In `top_bar.rs` and the feature toolbars, check long project names, multiple document tabs and an open inspector. Keep Search and the sidebar toggle reachable. Let app icons scroll in a narrow window and move lower-priority actions into a menu before controls overlap. Preserve the active document, selection, draft and scroll position across rotation and resizing.
- [ ] **Sidebar and focus.** Exercise the existing 800 pt sidebar breakpoint in `sidebar.rs` at 799, 800 and 801 pt. Open the overlay from the leading edge, cancel halfway, dismiss by tapping outside, then choose an item. Cancellation preserves the route and draft. Dismissal restores focus without triggering the control underneath. Choosing an item moves focus to the new content.
- [ ] **Touch and selection.** Verify that a finger can reach the same actions as a pointer across Library, Tasks, Calendar, People, Canvas and Agents. Enlarge small hit areas without crowding adjacent controls. Preserve task swipe confirmation, document tab drag and the split task inspector. Check that the white follows the selected item, transfers to Search or Settings and returns on dismissal. Verify contrast, offline dimming, Reduce Motion and idle frames.
- [ ] **Remote Agents.** In `remote_agents/view.rs`, check the existing tablet thread list, progress mark and composer with the sidebar beside the thread and over it. Keep the access level, approval preview, Stop and Send reachable with the keyboard open. Switching between a thread and Changes must preserve its draft.
- [ ] **Input.** Verify three-finger app switching and cancellation in `tablet.rs`, sidebar gestures, calendar swipes, pointer hover, keyboard shortcuts and focus return. On supported hardware, test Pencil strokes, erasing, tool movement and dictation in their existing contexts. Drawing in Calendar must leave events unchanged.
- [ ] **Review.** Extend `top_bar/tests/tablet.rs` and `remote_agents/tests.rs` for uncovered cases. Capture narrow and full-width results for each iPad fix. Compare shared renderers on Mac at the same width and check that the iPhone redesign remains isolated.

## Release checklist

- [ ] **Usability.** Hand someone an unfamiliar sample project. Ask them to add a task for tomorrow, find and edit a note, get back to the original results, and undo a completion. Observe without naming the controls. Record where they hesitate, backtrack or lose their place. Correct those screens and repeat the same tasks.
- [ ] **Touch and reading.** Check 320 × 640, 390 × 844 and 430 × 932 pt iPhone viewports in portrait and both landscape directions. Check iPad in portrait, landscape and Split View. Use at least 44 × 44 pt independent action targets. Expand the hit area around small glyphs without overlapping neighbors. Test long names, large text, wrapping and a visible fallback for crowded sentence links. Preserve title and action names even when they truncate visually.
- [ ] **Accessibility.** Verify VoiceOver order, names, values, selected and disabled states, actionable alternatives to swipes and drag, and focus returning to the trigger. Read an error and complete a recovery without sight. Check contrast on gray, white and moving edges, keyboard focus rings, Reduce Motion changed while backgrounded and Glitch Off independently.
- [ ] **Data and lifecycle.** Test saved tab order on upgrade, the first pinned tab at launch, dirty navigation guards, switching projects mid-search, suspension during save, reconnect and restoration after relaunch. Check that edits survive under the correct project and no old project data appears.
- [ ] **Regression tests.** Use `FormFactor::Phone` fixtures for navigation, Search, library context, task drafts, calendar touch, note input, Canvas and Remote Agents. Update geometry assertions tied to the old orb or ten fixed rows to check reachability and behavior. Retain save, undo and hit-area assertions. Use separate `FormFactor::Tablet` fixtures for the phase 6 checks.
- [ ] **Performance.** Compare release measurements with the baseline on each device. Measure scrolling 1,000 tasks and 5,000 notes, rapid tab scrubbing, typing and drawing. Run the separate `phone_library_scroll_draw_times` probe for Documents. Use `CASTLE_FRAME_TIMES=1` for Brick moves. Aim for 95% of draws within a refresh interval, about 16.7 ms at 60 Hz and 8.3 ms at 120 Hz. Investigate regressions and confirm idle frames stop. Simulator timings alone cannot establish device performance.
- [ ] **Evidence.** Capture before and after images for every changed layout plus keyboard, menu, empty and error states. Record the two review journeys, a cancelled swipe and Reduce Motion. Include the iPad resizing and focus checks. Update the iPhone and iPad instructions in [the app guide](../crates/castle_app/README.md) and complete the [Brick review](../DESIGN.md#before-merging).

Run these checks from the worktree root. The two ignored release probes report draw times for the test fixture. Use a disposable project and isolated simulator data for each device.

```sh
cargo xtask format --check
cargo xtask check-gpui
cargo test --locked --release -p castle-app --bin castle-app phone_scroll_draw_times -- --ignored --nocapture
cargo test --locked --release -p castle-app --bin castle-app phone_library_scroll_draw_times -- --ignored --nocapture
bash crates/castle_app/platform/ios/package-simulator.sh mobile
bash crates/castle_app/platform/ios/package-simulator.sh tablet
cargo xtask check
```

Follow [the app guide](../crates/castle_app/README.md#iphone-and-ipad-simulators) to install and launch each build on its matching simulator.

| Device | Simulator bundle | App identifier |
| --- | --- | --- |
| iPhone | `target/castle-iphone-simulator/Castle.app` | `app.castle.iphone` |
| iPad | `target/castle-ipad-simulator/Castle.app` | `app.castle.ipad` |

Verify touch, typing, motion and performance on optimized device builds. Record physical Pencil checks separately from simulator results.
