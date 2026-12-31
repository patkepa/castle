# Scheduling and recovering tasks

On Mac and iPad, press **C** or choose **New task** to open the [new task dialog](../DESIGN.md#motion-and-layout). Type a title and press **Return** to create the task. Try `Review agenda tomorrow 10am #work` to set the date, time and tag in one line.

Use **Tab** to move through the description, status, schedule and group. **More** opens the remaining fields without losing the draft. Press **⌘ Return** or **Ctrl+Return** to submit from the description. **Esc** cancels the draft.

On iPhone, use **More** in quick capture to open the full form. Tap an existing task to edit its fields directly.

**For a shared project, update each Castle client and the sync server first.** Older versions can reject task records that use the new statuses, repeats or reminders.

## Keyboard shortcuts

These shortcuts follow the current search and filters. Text fields, forms and menus keep their own keys.

| Keys | Action |
| --- | --- |
| ↑ / ↓ | Select the previous or next task in the list or column. |
| ← / → | Select a card in the previous or next nonempty board column, staying as close as possible to the same row. |
| Home / End | Select the first or last task in the list or column. |
| Shift+← / Shift+→ | Move the task to the top of the adjacent board column. In a list or a single-status filter, step through all statuses. |
| Option+↑ / Option+↓ | Reorder within the same status. |
| Shift+↑ / Shift+↓ | Open the previous or next visible task, wrapping through the list or across board columns. |
| Return | Open the selected task's details on a narrow screen. |
| S | Choose any status, including hidden ones, with ↑ / ↓ and Return. Esc closes the menu. |
| X | Mark the task done or return it to To do. |
| E | Edit the selected task. |
| C | Create a task. |

On Mac and iPad, selecting a row or card updates the [task details](../DESIGN.md#motion-and-layout) in place. The title and details fade in together. On the board, a card you move glides into place and keeps keyboard focus. Turn on **Reduce Motion** to make both changes instant.

## Status

Use **In review** when work is ready for feedback. The task stays active, keeps its reminders and appears in **Today** or **Upcoming** based on its dates.

Choose **Failed** or **Cancelled** to close a task without completing it. Each has its own section in **All tasks** and its own board column. Both stop reminders and leave the due count. Only **Done** counts as completed, satisfies a dependency or advances a repeating task.

On Mac and iPad, open **•••** beside **New task** to toggle **Show completed**. In [**Board**](screenshots/task-board.png), turn off **Show empty categories** to hide columns with no matching tasks. Castle remembers this choice for the project. Empty columns reappear while you drag a card so you can drop it into a new status.

## Dates and Calendar

**Today** and the Todo badge include open tasks due today and anything overdue. The earlier of the due date and final deadline determines when a task appears. A final deadline works on its own.

Calendar shows the planned date and any separate final deadline. If both fall on the same day, the task appears once. Tasks without a time appear above the hour grid. A task with a time and no estimate gets a 30-minute space on the grid and displays only its start time. The estimate stays empty. Select a task in Calendar to open its details.

## Repeats and reminders

Set a due date first. Choose **Repeat** for daily, weekly or monthly tasks. Completing one moves the same task to the next future occurrence and returns it to **To do**. Castle skips missed occurrences and keeps the time, reminder, links, checklist state and number of days between the due date and deadline. Monthly dates clamp to the last day of a shorter month. Turn off Repeat before completing the last occurrence.

Choose **Reminder** for an alert at the due time or 15 minutes, one hour or one day beforehand. The default time for a date without a time is 09:00 local. Removing the due date also removes the time, repeat and reminder. A separate final deadline stays in place.

Open the packaged app and allow notifications on each device. Use **Snooze 10 minutes** from a notification to delay it. Only future alerts are scheduled. Castle refreshes them when the project opens, its tasks change, the window becomes active or the local day changes. The device keeps up to 60 pending requests across projects. Reopen the project to update alerts after changes made elsewhere. Running a bare development executable does not deliver system notifications.

## Recovery

On iPhone, Back can be used while a task is saving. Changes queue behind the current save. **Undo** also works while a completion is being saved.

Reopen the same project on the same device to recover pending edits. **Retry** sends a failed edit again. If another version arrived, review the task before choosing **Use my edits** or **Discard edits**. An interrupted form offers **Resume** so you can check what was saved before submitting it. Recovery files are local to the device.

When two devices make incompatible schedule changes, sync keeps the versions available for conflict review. Review the date and time together before choosing a version.

## Markdown fields

The `status` field accepts `todo`, `in_progress`, `in_review`, `blocked`, `done`, `failed` and `cancelled`. Only `done` allows a `completed_at` date.

Task frontmatter uses `recurrence` with `daily`, `weekly` or `monthly` and `reminder_minutes` from 0 through 10080. Both are optional and require a quoted `due_date`. A final deadline uses the existing `deadline:YYYY-MM-DD` tag.

```yaml
---
type: task
schema_version: 1
id: task_weekly_review
title: Weekly review
status: todo
due_date: "2027-01-11"
due_time: "10:00"
recurrence: weekly
reminder_minutes: 15
tags: ["deadline:2027-01-12"]
---
```
