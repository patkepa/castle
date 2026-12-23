//! Advance the same task so its links, history and checklist stay attached.
use anyhow::{Context, Result};
use castle_contracts::{Task, TaskCommand, TaskRecurrence, TaskStatus};
use chrono::{Datelike, Days, Months, NaiveDate};

use super::{join_source, nonempty_json_array, quoted, set_scalar, split_source};

pub(crate) struct NextOccurrence {
    date: NaiveDate,
    tags: Option<Vec<String>>,
}

impl NextOccurrence {
    pub(crate) fn apply(self, markdown: &str) -> Result<String> {
        let source = split_source(markdown, "task")?;
        let header = set_scalar(source.frontmatter, "status", Some("todo".into()));
        let header = set_scalar(&header, "completed_at", None);
        let mut header = set_scalar(&header, "due_date", quoted(&self.date.to_string()));
        if let Some(tags) = self.tags {
            header = set_scalar(&header, "tags", nonempty_json_array(&tags)?);
        }
        Ok(join_source(&source, &header, source.body))
    }
}

pub(crate) fn reschedule_completion(
    task: &Task,
    command: &TaskCommand,
    today: &str,
) -> Result<Option<NextOccurrence>> {
    if task.status == TaskStatus::Done {
        return Ok(None);
    }
    let (status, repeat, date, tags) = match command {
        TaskCommand::Update { fields } => (
            fields.status,
            fields.recurrence,
            &fields.target_date,
            &fields.tags,
        ),
        TaskCommand::ChangeStatus { status } | TaskCommand::Move { status, .. } => {
            (*status, task.recurrence, &task.target_date, &task.tags)
        }
        _ => return Ok(None),
    };
    let (TaskStatus::Done, Some(repeat)) = (status, repeat) else {
        return Ok(None);
    };
    let start = date
        .parse::<NaiveDate>()
        .context("A repeating task needs a due date.")?;
    let date =
        next_date(start, today.parse()?, repeat).context("The next task date is out of range.")?;
    // A final deadline moves by the same number of days as the due date.
    let mut updated = None;
    for (i, tag) in tags.iter().enumerate() {
        if let Some((prefix, value)) = tag.split_once(':')
            && prefix.eq_ignore_ascii_case("deadline")
            && let Ok(deadline) = value.trim().parse::<NaiveDate>()
        {
            let next = deadline
                .checked_add_signed(date - start)
                .context("The next deadline is out of range.")?;
            updated.get_or_insert_with(|| tags.clone())[i] = format!("deadline:{next}");
        }
    }
    Ok(Some(NextOccurrence {
        date,
        tags: updated,
    }))
}

// Skip missed occurrences without drifting to the weekday of completion.
fn next_date(start: NaiveDate, today: NaiveDate, repeat: TaskRecurrence) -> Option<NaiveDate> {
    let today = today.max(start);
    match repeat {
        TaskRecurrence::Daily => today.succ_opt(),
        TaskRecurrence::Weekly => {
            let weeks = (today - start).num_days() as u64 / 7 + 1;
            start.checked_add_days(Days::new(weeks * 7))
        }
        TaskRecurrence::Monthly => {
            let months = ((today.year() - start.year()) * 12 + today.month() as i32
                - start.month() as i32) as u32;
            let candidate = start.checked_add_months(Months::new(months))?;
            if candidate > today {
                Some(candidate)
            } else {
                start.checked_add_months(Months::new(months + 1))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_contracts::TaskFields;

    #[test]
    fn task_repeats_keep_cadence_clamp_months_and_skip_missed_days() {
        let start = "2024-01-31".parse().unwrap();
        for (repeat, today, expected) in [
            (TaskRecurrence::Daily, "2024-02-28", "2024-02-29"),
            (TaskRecurrence::Weekly, "2024-02-15", "2024-02-21"),
            (TaskRecurrence::Monthly, "2024-01-15", "2024-02-29"),
            (TaskRecurrence::Monthly, "2025-03-01", "2025-03-31"),
        ] {
            assert_eq!(
                next_date(start, today.parse().unwrap(), repeat),
                Some(expected.parse().unwrap())
            );
        }
    }

    #[test]
    fn task_completion_reschedules_status_move_and_full_edit_once() {
        let mut task = Task {
            recurrence: Some(TaskRecurrence::Weekly),
            target_date: "2026-01-01".into(),
            tags: vec!["deadline:2026-01-03".into()],
            ..Task::default()
        };
        let status = TaskStatus::Done;
        for cmd in [
            TaskCommand::ChangeStatus { status },
            TaskCommand::Move {
                status,
                sort_order: 2.,
            },
            TaskCommand::Update {
                fields: TaskFields {
                    status,
                    recurrence: task.recurrence,
                    target_date: task.target_date.clone(),
                    tags: task.tags.clone(),
                    ..Default::default()
                },
            },
        ] {
            let next = reschedule_completion(&task, &cmd, "2026-01-06")
                .unwrap()
                .unwrap();
            let markdown = next.apply("---\ntype: task\nstatus: done\ncompleted_at: '2026-01-06'\nreminder_minutes: 0\ndue_time: '10:00'\n---\n\n- [x] Stays\n").unwrap();
            for expected in [
                "status: todo",
                "2026-01-08",
                "deadline:2026-01-10",
                "reminder_minutes: 0",
                "due_time: '10:00'",
                "- [x] Stays",
            ] {
                assert!(markdown.contains(expected), "{markdown}");
            }
            assert!(!markdown.contains("completed_at"));
        }
        task.status = status;
        assert!(
            reschedule_completion(&task, &TaskCommand::ChangeStatus { status }, "2026-01-06")
                .unwrap()
                .is_none()
        );
    }
}
