# Calendar views: implementation plan

**Goal:** Make Month, Year and Week simple and pleasant.

**Spec:** `docs/superpowers/specs/2026-12-23-calendar-views-design.md` (binding)

**Architecture:** `calendar.rs` keeps state, the toolbar and the shared time grid. Month and Year move to `calendar/month.rs` and `calendar/year.rs`. `calendar/model.rs` holds the date logic. The boxed toolbar moves to `calendar/phone.rs`.

**Constraints:** Day's grid and iPhone do not change. Element IDs `month-day-*`, `month-create-*`, `year-month-*`, `calendar-create-event` and the view names stay. Leave the work uncommitted.

1. **Date logic** (`calendar/model.rs`)
   - Add `busy_days(events, tasks, first, last) -> HashSet<NaiveDate>`, replacing `has_items`, which would scan every record 365 times for a year.
   - Tests: weekly events, their last date, events over several days and across the range's edges, planned tasks and deadlines.
2. **Toolbar** (`calendar.rs`, `calendar/phone.rs`)
   - Remove `period_detail` and `format_counts`. Use ghost buttons, as in Tasks.
   - Test: the arrows keep their place when the month changes.
3. **Month** (`calendar/month.rs`)
   - Weeks share the measured height, each with room for at least two lines.
   - Add `entries_shown(total, room) -> usize`: all entries if they fit, otherwise `room - 1` so "+N more" has a line.
   - Tests: all weeks fit the window; a busy day shows "+N more", which opens the day; empty space starts an event on that date; clicking an entry does not.
4. **Year** (`calendar/year.rs`, `calendar/sidebar.rs`)
   - Months wrap into 4, 3, 2 or 1 columns. Share the day cell with the mini month.
   - Tests: a month name opens Month; a day opens Day.
5. **Week** (`calendar.rs`)
   - Lighter lines and headings, only for Week.
6. **Checks:** formatting, Clippy and tests for `castle-app`, offscreen screenshots of all four views, wide and narrow.

**Review focus:** a draft open in the event form when clicking a day; narrow iPad windows; six-week months; events with no end time; a year full of weekly events.
