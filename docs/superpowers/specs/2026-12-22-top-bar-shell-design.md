# Top bar and app sidebars

Status: approved and built.

Items marked **(call)** are choices made while writing this document, not something Patryk asked for.

## Intent

Castle's sidebar does two jobs: it switches between apps, and it holds content that belongs to only some of them. Moving app switching into a top bar leaves the sidebar to whichever app is open, so each app has more freedom in how it uses the space.

The result should feel minimal, sophisticated and well designed.

## Goals

- One top bar switches between Library, People, Tasks, Calendar and Canvas, and highlights the current one.
- Each of the five apps has its own sidebar, in one shared frame.
- Everything reachable from the current sidebar and navbar stays reachable, apart from the removals listed below.

## Non-goals

- iPhone changes. It keeps its tab bar and screens.
- New app features beyond the Calendar sidebar's mini month and upcoming events.
- Reworking the People map's own Locations panel, the note outline, or the Tasks and Calendar detail panels.
- New keyboard shortcuts for switching apps.

It fails if it looks busier than today, if the five sidebars look unrelated, or if something becomes unreachable on an iPad without a keyboard.

## Constraints

- macOS and iPad share this layout. Follow `AGENTS.md`: spacing through `metrics()`, behavior through `policy()`, and GPUI Kit for new standard controls.
- `render_people_filters` and the task and calendar state are shared with iPhone, whose screens must not change.
- Existing settings files must keep loading.

## Approaches

1. **Shared frame, filled by each app (chosen).** The shell owns width, styling, visibility and focus. Apps supply contents. Consistent and cheap to extend, but every sidebar is on the left at one width.
2. **Each app builds its own.** The most freedom, but visibility, focus and styling would be built five times and drift apart.
3. **Floating panels.** Good over Canvas and the People graph, but they would cover lists in Library and Tasks.

## Top bar

```
[icon]  Library  People  Tasks  Calendar  Canvas               [chat] [search]
```

- 48px tall, full width, `NAV` background, one hairline below. The height is one shared constant, also used to position the chat and settings overlays.
- App names are text only, 13px. The current app has `TEXT` on a rounded `ACTIVE` pill. Others are `MUTED` and brighten on hover. No accent color.
- The Castle icon is the app icon's TC mark, drawn in a 26px bordered square because the black icon file disappears against the bar. It opens settings.
- Chat and Search are icon buttons with tooltips. They open the existing chat panel and search palette. The chat icon is highlighted while chat is open.
- Clicking an app opens its start page, as the sidebar does today.
- Every item can be reached with Tab, shows focus, and has an accessibility label.
- **(call)** Notes, Stash, Sheets and Knowledge Insights highlight Library. The full-page Agents Chat highlights the chat icon and no app.
- **(call)** On macOS the bar merges with the window's title bar, with the traffic lights to the left of the Castle icon. Empty space in the bar drags the window, and double-clicking it zooms. In full screen the space for the traffic lights closes up. Without this, there would be two bars stacked.
- **(call)** Below 640px, as in iPad Split View, app names become icons with tooltips.

While no library is open, app names, Chat and Search are disabled. While the library chooser, Trash or Cloud is open, no app is highlighted and no sidebar shows. Clicking an app closes that screen.

## Settings panel

The existing View settings panel opens below the Castle icon, on the left, titled "Settings". It contains:

- **Library:** Switch library, Cloud projects with its current status, Knowledge Insights, Trash.
- **Interface:** Show sidebar (for the current app), Auto-hide sidebar.
- **Notes, Help and Shortcuts:** as today.

Trash is hidden when no library is open, as it is now.

Removed: the "Sidebar tabs" section, because the top bar is fixed. Saved `hidden_navigation_tabs` values are ignored.

## Sidebar frame

- On the left below the top bar, 240px wide **(call; 260px today)**, with a scrolling body and a hairline on its right edge.
- Shared parts: section label, row (optional icon, label, optional count, selected state) and an optional action row fixed at the top. All five sidebars use these.
- A hidden sidebar takes no space. There is no icon strip.
- Visibility is saved per app. All five start visible.
- A panel button at the left of each app's toolbar shows or hides the sidebar. ⌘B, the View menu, the settings row and the search palette command do the same, for the current app.
- Auto-hide stays one setting for all apps. When on, it overrides the saved visibility, and moving the pointer to the left edge reveals the sidebar. The top bar does not trigger it.
- F6 and Shift+Left/Right move focus between sidebar and content as today. F6 goes to the selected row, or the first row if none is selected. With the sidebar hidden, both do nothing.
- Pages outside the five apps, such as Agents Chat, have no sidebar or panel button. Notes, Stash, Sheets and Knowledge Insights use Library's.

### Saved visibility

A new `sidebar_hidden_apps` list replaces `sidebar_collapsed`. If the new key is missing and `sidebar_collapsed` is true, all five apps start hidden. The old key is still accepted when reading.

## The five apps

### Library

- **Sidebar:** Collections (the library's sections), Pinned folders, then the existing Recent/Pinned notes switch and list. The current collection, folder or note is highlighted. Empty sections are omitted, except the existing "No pinned notes" message.
- **Toolbar:** panel button, Back and Forward, breadcrumbs, then the existing actions, search and list/grid switch. Breadcrumbs replace the separate title and back arrow.
- **Note toolbar:** the same left side in its own row, with the existing note actions in a second row. One row couldn't fit both.
- Sheets and Knowledge Insights get a row with the panel button, Back, Forward and breadcrumbs.

Back and Forward still span all apps through the History menu, shortcuts and mouse buttons. Only the visible buttons are limited to Library.

### People

- **Sidebar:** search with a match count, Group by, visible groups with Show/Hide all, and Connections when a graph is showing.
- These replace the filter row, toolbar search, and the graph's floating search and filter panel. Enter in search still selects or centers the first match.
- **Toolbar:** panel button, view tabs, People notes.
- ⌘F shows the sidebar if it is hidden, then focuses search.
- **(call)** Map mode has no left sidebar or panel button: the map ignores search and these filters, and keeps its own Locations panel.

### Tasks

- **Sidebar:** groups with counts, New group, and the Show completed option, in both list and board views.
- **Toolbar:** panel button, then the existing filters, search, view switch and New task.
- **(call)** With the sidebar hidden, the existing groups dropdown appears in the toolbar so the active group stays visible.

### Calendar

- **Sidebar, mini month:** Monday-first, today marked, the selected day highlighted, and a dot on days with events. Clicking a day moves the calendar there and keeps the current view. The arrows browse months without moving the calendar. When the calendar's date changes, the mini month follows.
- **Sidebar, upcoming:** events from now through the next 7 days, grouped by day, at most 10, including repeating events. Clicking one moves the calendar to that day and opens its details. When empty: "Nothing in the next 7 days".
- An open event form follows today's rules for changing dates or events, so drafts are not lost.
- **Toolbar:** unchanged, plus the panel button.

### Canvas

- **Sidebar:** New canvas and Open file at the top, then the library's canvases, with the open one highlighted. A small refresh button sits beside the list label. Loading and empty states reuse the current wording.
- Switching canvases keeps the existing unsaved-changes protection.
- **Toolbar:** panel button, canvas name and existing tools. The "Canvases" dropdown goes. The welcome screen stays.

## Code structure

- `ui/top_bar.rs`: the top bar. `ui/sidebar.rs`: the frame, shared rows and per-app visibility.
- Each app's sidebar sits beside its other renderers, such as `ui/library/sidebar.rs`.
- The old sidebar, navbar and tab-visibility code is deleted, not left unused.
- Toolbars that adapt to width, such as Tasks, use the content width after the sidebar.

## Checks

- Unit tests: highlighted app for each route, per-app visibility, reading old settings, upcoming events (repeats, limits and empty), and auto-hide pointer bounds.
- GPUI tests: switching apps, toggling a sidebar in one app without affecting another, focus moving between sidebar and content, and opening Trash and Cloud from settings.
- Existing iPhone tests pass without changes to their expectations.
- `cargo xtask check`, then screenshots of all five apps with the sidebar shown and hidden, plus full screen and a narrow window.
- Update both READMEs and `docs/gpui-desktop-architecture.md`, which describe the old sidebar.

## Left to the builder

Exact spacing, row heights, icon choices, tooltip wording, and the order of work.
