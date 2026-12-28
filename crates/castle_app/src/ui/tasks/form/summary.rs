//! What the details of a task say about it, in a few sentences.

use castle_runtime::{Task, TaskStatus};
use chrono::{DateTime, Local, NaiveDate};

use super::{DEADLINE, GROUP, is_reserved, reserved_value, schedule};
use crate::{
    route::Route,
    ui::{
        sentence::{Sentence, Target, count, day},
        tasks::{fields::estimate_label, relations::waiting_on},
    },
};

pub(super) fn summary(tasks: &[Task], task: &Task, today: NaiveDate) -> Sentence {
    let closed = task.status.is_closed();
    let mut summary = Sentence::default();
    if task.status == TaskStatus::Done {
        let finished = DateTime::parse_from_rfc3339(&task.completed_at)
            .map(|time| time.with_timezone(&Local).date_naive());
        summary = summary.words(match finished {
            Ok(date) => format!("Finished {}.", day(date, today)),
            Err(_) => "Finished.".to_owned(),
        });
    }
    summary = when(summary, task, today);
    if !closed {
        summary = hold_up(summary, tasks, task);
    }
    summary = summary.words(".");
    let deadline = reserved_value(&task.tags, DEADLINE);
    if let Ok(date) = deadline.parse() {
        summary = summary.words(format!("The final deadline is {}.", day(date, today)));
    }
    if task.recurrence.is_some() {
        let often = schedule::repeat_label(task.recurrence).to_lowercase();
        summary = summary.words(format!("It repeats {often}."));
    }
    if task.reminder_minutes.is_some() {
        let ahead = schedule::reminder_label(task.reminder_minutes).to_lowercase();
        summary = summary.words(format!("You get a reminder {ahead}."));
    }
    let estimate = Target::Estimate(task.id.clone());
    summary = match task.estimate_minutes {
        minutes if minutes > 0 => summary
            .words("It should take")
            .name(estimate_label(minutes), estimate),
        _ => summary.words("No").name("estimate", estimate),
    }
    .words(".");
    belongs(people(summary, task), task)
}

/// "Due tomorrow at 14:30", with how late it is.
fn when(summary: Sentence, task: &Task, today: NaiveDate) -> Sentence {
    let target = Target::Due(task.id.clone());
    let Ok(date) = task.target_date.parse::<NaiveDate>() else {
        return summary.words("No").name("due date", target);
    };
    let mut time = day(date, today);
    if !task.target_time.is_empty() {
        time = format!("{time} at {}", task.target_time);
    }
    let summary = summary
        .words(match task.status {
            TaskStatus::Done => "It was due",
            _ => "Due",
        })
        .name(time, target);
    match (today - date).num_days() {
        late if late > 1 && !task.status.is_closed() => {
            summary.words(format!(", {late} days late"))
        }
        _ => summary,
    }
}

/// What it waits for.
fn hold_up(summary: Sentence, tasks: &[Task], task: &Task) -> Sentence {
    let named = |summary: Sentence, task: &Task| {
        summary.name(task.title.clone(), Target::Task(task.id.clone()))
    };
    match waiting_on(tasks, task).as_slice() {
        [] if task.status == TaskStatus::Blocked => summary.words(", but blocked"),
        [] if task.waiting => summary.words(", but waiting"),
        [] => summary,
        [only] => named(summary.words(", but waiting for"), only),
        [first, last] => named(
            named(summary.words(", but waiting for"), first).words("and"),
            last,
        ),
        [first, rest @ ..] => named(summary.words(", but waiting for"), first).words(format!(
            "and {}",
            count(rest.len() as i64, "another task", "other tasks")
        )),
    }
}

/// Who does it. The first person is responsible, the others help.
fn people(summary: Sentence, task: &Task) -> Sentence {
    let Some((first, others)) = task.people.split_first() else {
        return summary;
    };
    let named = |summary: Sentence, index: usize| {
        let person = &task.people[index];
        let short = |name: &str| {
            name.split_whitespace()
                .next()
                .unwrap_or_default()
                .to_owned()
        };
        let name = short(&person.name);
        let shared = task
            .people
            .iter()
            .filter(|other| short(&other.name) == name);
        let name = match shared.count() {
            1 => name,
            _ => person.name.clone(),
        };
        summary.name(name, Target::Route(Route::Note(person.note_id.clone())))
    };
    debug_assert!(!first.note_id.is_empty());
    let mut summary = named(summary, 0).words(match task.status.is_closed() {
        true => "worked on it",
        false => "is on it",
    });
    for index in 1..=others.len() {
        summary = named(
            summary.words(match index {
                1 => "with",
                _ if index == others.len() => "and",
                _ => ",",
            }),
            index,
        );
    }
    summary.words(".")
}

/// Its group and tags.
fn belongs(summary: Sentence, task: &Task) -> Sentence {
    let group = reserved_value(&task.tags, GROUP);
    let tags: Vec<&str> = task
        .tags
        .iter()
        .filter(|tag| !is_reserved(tag))
        .map(String::as_str)
        .collect();
    let tagged = match tags.split_last() {
        None => String::new(),
        Some((only, [])) => format!("tagged {only}"),
        Some((last, rest)) => format!("tagged {} and {last}", rest.join(", ")),
    };
    match (group.is_empty(), tagged.is_empty()) {
        (true, true) => summary,
        (true, false) => summary.words(format!("It’s {tagged}.")),
        (false, true) => summary.words(format!("It belongs to {group}.")),
        (false, false) => summary.words(format!("It belongs to {group} and is {tagged}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_runtime::{TaskPerson, TaskRecurrence};

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 9, 3).unwrap()
    }

    fn person(name: &str) -> TaskPerson {
        TaskPerson {
            name: name.into(),
            note_id: name.to_lowercase(),
            route: String::new(),
            avatar_url: String::new(),
        }
    }

    #[test]
    fn a_task_is_described_in_whole_sentences() {
        let review = Task {
            id: "review".into(),
            title: "Review the data model".into(),
            ..Default::default()
        };
        let task = Task {
            target_date: "2026-09-04".into(),
            target_time: "14:30".into(),
            estimate_minutes: 90,
            waiting: true,
            blocked_by_task_ids: vec!["review".into()],
            people: vec![
                person("Alex Morgan"),
                person("Jamie Chen"),
                person("Maya Singh"),
            ],
            tags: vec!["group:Atlas".into(), "research".into(), "field".into()],
            ..Default::default()
        };
        assert_eq!(
            summary(&[review], &task, today()).text(),
            "Due tomorrow at 14:30, but waiting for Review the data model. \
             It should take 1 h 30 min. Alex is on it with Jamie and Maya. \
             It belongs to Atlas and is tagged research and field."
        );
    }

    #[test]
    fn what_is_missing_can_be_set_from_the_sentence() {
        let empty = summary(&[], &Task::default(), today());
        assert_eq!(empty.text(), "No due date. No estimate.");
    }

    #[test]
    fn late_and_finished_tasks_say_so() {
        let mut task = Task {
            target_date: "2026-08-31".into(),
            recurrence: Some(TaskRecurrence::Weekly),
            ..Default::default()
        };
        assert_eq!(
            summary(&[], &task, today()).text(),
            "Due on Monday, 3 days late. It repeats weekly. No estimate."
        );
        task.status = TaskStatus::Done;
        task.recurrence = None;
        assert_eq!(
            summary(&[], &task, today()).text(),
            "Finished. It was due on Monday. No estimate."
        );
    }

    #[test]
    fn people_with_the_same_first_name_keep_their_last_names() {
        let task = Task {
            people: vec![person("Alex Morgan"), person("Alex Reed")],
            ..Default::default()
        };
        let text = summary(&[], &task, today()).text();
        assert!(
            text.ends_with("Alex Morgan is on it with Alex Reed."),
            "{text}"
        );
    }
}
