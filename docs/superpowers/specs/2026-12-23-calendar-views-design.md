# Calendar views: design

Approved 23 December 2026.

## Intent

Month, Year and Week look unpolished and convoluted. They should be simple and pleasant. Day is already fine.

## Goals

- **Month** always fits the window. Entries are one line, with a blue dot for an event and a green dot for a task. Clicking a day number or "+3 more" opens that day. Clicking empty space starts an event at 9:00.
- **Year** shows twelve plain months, with a dot on busy days as in the sidebar. Clicking a day opens it, and clicking a month name opens that month. The Polish month names go.
- **Week** keeps Day's event blocks, with faint hour lines only and simple day headings.
- **Everywhere**, today is a filled blue circle, including in the sidebar's mini month.
- **Toolbar** has one title, plain arrows, Today, the view switch and New event. The line of counts goes.

## Non-goals

- Day's grid, the iPhone calendar, the event form and the event details.
- New ways to work, such as dragging events or an agenda view.

## Approaches

1. **Rebuild Month and Year, lighten Week (picked).** Removes the clutter at its source and keeps every current action.
2. **Restyle in place.** Less work, but Month keeps two buttons per day and rows of uneven height.
3. **A new agenda-style view.** Simple, but goes beyond the request.

## Constraints

- Week and Day share a grid, and Day's grid must not change.
- iPhone reuses the old toolbar and date controls. They move to `calendar/phone.rs` unchanged.
- iPad has no pointer, so nothing may appear only on hover.

## Calls made while writing this

- **(call)** On short windows each week keeps room for two entries, and Month scrolls.
- **(call)** The title keeps a fixed width per view, so the arrows stay under the pointer.
- **(call)** In Year, Tab stops at month names and skips the 365 days.
