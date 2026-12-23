# Top bar shell: implementation plan

**Goal:** Replace the global sidebar with a top bar, and give each of the five apps a sidebar in a shared frame.

**Spec:** `docs/superpowers/specs/2026-12-22-top-bar-shell-design.md` (binding)

**Architecture:** `ui/top_bar.rs` switches apps. `ui/sidebar.rs` owns the frame, shared rows and visibility, and asks the current app for its contents. Each app's contents live in its own `sidebar.rs`.

**Constraints:** iPhone screens do not change. Old settings files keep loading. Leave the work uncommitted.

1. **Saved visibility** (`castle_runtime/src/view_preferences.rs`)
   - Add `sidebar_hidden_apps: Vec<String>` and `UpdateViewPreference::ToggleAppSidebar(String)`. Remove `ToggleSidebar` and `ToggleNavigationTab`.
   - Tests: a missing key with `sidebar_collapsed = true` hides all five apps; toggling one app leaves the others alone; toggling after that migration shows only that app.
2. **Frame** (`ui/sidebar.rs`)
   - Add `SidebarApp`, mapped from `Route`, plus visibility, toggle button, shared rows, auto-hide and focus.
   - Tests: the app for each route; auto-hide bounds, including the top bar.
3. **Top bar and settings** (`ui/top_bar.rs`, `ui/view_settings.rs`, `main.rs`)
   - Add the bar, the merged title bar, and Trash and Cloud rows. Delete the old sidebar and navbar.
   - Tests: clicking app names switches route; settings opens Trash.
4. **Library, Tasks, People and Canvas sidebars**, with their toolbars slimmed to match the spec.
5. **Calendar sidebar**
   - Add `upcoming` to `calendar/model.rs`, plus the mini month.
   - Tests: repeating events, 7-day window, 10-item limit, events already finished today, empty.
6. **Documentation and checks:** READMEs, architecture document, `cargo xtask check`, screenshots.

**Review focus:** a hidden sidebar that leaves no way back on iPad; unsaved drafts when switching from a sidebar; the narrow layout; search focus with the sidebar hidden; iPhone sharing the People filters and calendar.
