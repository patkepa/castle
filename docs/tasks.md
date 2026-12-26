# Scheduling and recovering tasks

Use **More** in quick capture to open the full task form. On iPhone, tap an existing task to edit its fields directly.

On Mac and iPad, press **Shift+↑** or **Shift+↓** to open the previous or next visible task. The shortcuts follow the filtered list or move down each board column from left to right, wrapping at either end. They leave text fields and open forms alone.

**For a shared project, update each Castle client and the sync server first.** Older versions can reject task records that use the new statuses, repeats or reminders.

## Status

Use **In review** when work is ready for feedback. The task stays active, keeps its reminders and appears in **Today** or **Upcoming** based on its dates.

Choose **Failed** or **Cancelled** to close a task without completing it. Each has its own section in **All tasks** and its own board column. Both stop reminders and leave the due count. Only **Done** counts as completed, satisfies a dependency or advances a repeating task.

On Mac and iPad, open **•••** beside **New task** to toggle **Show completed**. In **Board**, turn off **Show empty categories** to hide columns with no matching tasks. Castle remembers this choice for the project. Empty columns reappear while you drag a card so you can drop it into a new status.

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
