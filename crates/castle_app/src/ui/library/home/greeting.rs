//! What the home screen says: the time of day, what comes next today, and
//! what needs an answer.

use castle_runtime::{CatalogNote, Task};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, Timelike};

use crate::{
    route::Route,
    ui::{
        calendar::Coming,
        sentence::{Sentence, Target, count},
        tasks::task_date,
    },
};

fn day_part(hour: u32) -> &'static str {
    match hour {
        5..=11 => "morning",
        12..=17 => "afternoon",
        18..=22 => "evening",
        _ => "night",
    }
}

/// How things stand right now. `coming` is the next event of the day and
/// `waiting` the number of agents that need an answer.
pub(super) fn greeting(
    now: NaiveDateTime,
    coming: Option<&Coming>,
    tasks: &[Task],
    waiting: usize,
) -> Sentence {
    let today = now.date();
    let weekday = today.format("%A");
    let mut sentence = Sentence::new(format!("It’s {weekday} {}.", day_part(now.hour())));
    if let Some(event) = coming {
        let minute = i64::from(now.hour() * 60 + now.minute());
        let away = i64::from(event.start) - minute;
        let clock = |minute: u32| format!("{}:{:02}", minute / 60, minute % 60);
        let words = match away {
            _ if event.all_day => "is all day.".to_owned(),
            ..=-1 => format!("is on until {}.", clock(event.end)),
            0 => "starts now.".to_owned(),
            1..=59 => format!("starts in {}.", count(away, "a minute", "minutes")),
            _ => format!("starts at {}.", clock(event.start)),
        };
        let target = Target::Route(Route::Calendar {
            date: Some(today),
            event: Some(event.note_id.clone()),
        });
        sentence = sentence.name(event.title.clone(), target).words(words);
    }
    let needs = [late(tasks, today), agents(waiting)];
    let mut needs = needs.into_iter().flatten();
    match (needs.next(), needs.next()) {
        (Some(one), Some(other)) => sentence.and(one).words(", and").and(other).words("."),
        (Some(one), None) => sentence.and(one).words("."),
        _ => sentence.words("Nothing else needs you."),
    }
}

/// The tasks that are late or, when none is, the ones due today.
fn late(tasks: &[Task], today: NaiveDate) -> Option<Sentence> {
    let open = |date: fn(&NaiveDate, &NaiveDate) -> bool| {
        tasks
            .iter()
            .filter(move |task| !task.status.is_closed())
            .filter_map(move |task| Some((task, task_date(task)?)))
            .filter(move |(_, due)| date(due, &today))
            .collect::<Vec<_>>()
    };
    let (late, now) = (open(NaiveDate::lt), open(NaiveDate::eq));
    let name = |task: &Task| {
        Sentence::default().name(task.title.clone(), Target::Task(task.note_id.clone()))
    };
    let many = |tasks: &[(&Task, NaiveDate)]| {
        let label = count(tasks.len() as i64, "A task", "tasks");
        Sentence::default().name(label, Target::Task(tasks[0].0.note_id.clone()))
    };
    match (late.as_slice(), now.as_slice()) {
        ([(task, due)], _) => {
            let days = (today - *due).num_days();
            Some(name(task).words(format!("is {} late", count(days, "a day", "days"))))
        }
        ([_, ..], _) => Some(many(&late).words("are late")),
        ([], [(task, _)]) => Some(name(task).words("is due today")),
        ([], [_, ..]) => Some(many(&now).words("are due today")),
        _ => None,
    }
}

fn agents(waiting: usize) -> Option<Sentence> {
    let words = match waiting {
        0 => return None,
        1 => "is waiting for you",
        _ => "are waiting for you",
    };
    let label = count(waiting as i64, "an agent", "agents");
    Some(Sentence::default().name(label, Target::Agents).words(words))
}

/// When a note was last edited, the way people say it.
pub(in crate::ui) fn edited(note: &CatalogNote, now: DateTime<Local>) -> String {
    let Ok(time) = DateTime::parse_from_rfc3339(&note.modified_at) else {
        return String::new();
    };
    let time = time.with_timezone(&Local);
    let (day, today) = (time.date_naive(), now.date_naive());
    match (today - day).num_days() {
        0 => time.format("%-H:%M").to_string(),
        1 => "Yesterday".into(),
        2..=6 => day.format("%A").to_string(),
        _ => on_date(day, today),
    }
}

/// A date with its year only if that isn't this year.
fn on_date(day: NaiveDate, today: NaiveDate) -> String {
    use chrono::Datelike;
    let format = if day.year() == today.year() {
        "%-d %b"
    } else {
        "%-d %b %Y"
    };
    day.format(format).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use castle_runtime::TaskStatus;

    fn now() -> NaiveDateTime {
        "2026-09-03T14:21:00".parse().unwrap()
    }

    fn task(title: &str, due: &str) -> Task {
        Task {
            title: title.into(),
            note_id: title.to_lowercase(),
            target_date: due.into(),
            ..Default::default()
        }
    }

    fn event(start: u32, end: u32) -> Coming {
        Coming {
            note_id: "round".into(),
            title: "Research roundtable".into(),
            start,
            end,
            all_day: false,
        }
    }

    #[test]
    fn it_names_the_next_event_what_is_late_and_who_waits() {
        let late = [
            task("Explore Castle", "2026-09-02"),
            task("Rest", "2026-09-09"),
        ];
        assert_eq!(
            greeting(now(), Some(&event(900, 960)), &late, 1).text(),
            "It’s Thursday afternoon. Research roundtable starts in 39 minutes. \
             Explore Castle is a day late, and an agent is waiting for you."
        );
        assert_eq!(
            greeting(now(), None, &[], 0).text(),
            "It’s Thursday afternoon. Nothing else needs you."
        );
    }

    #[test]
    fn events_later_and_running_say_when() {
        let text = |start, end| greeting(now(), Some(&event(start, end)), &[], 0).text();
        assert!(text(1_020, 1_080).contains("Research roundtable starts at 17:00."));
        assert!(text(840, 900).contains("Research roundtable is on until 15:00."));
        assert!(text(862, 900).contains("starts in a minute."));
    }

    #[test]
    fn many_late_tasks_are_counted_and_closed_ones_are_not() {
        let mut tasks = vec![
            task("One", "2026-09-01"),
            task("Two", "2026-08-01"),
            task("Three", "2026-08-02"),
        ];
        tasks[2].status = TaskStatus::Done;
        assert!(
            greeting(now(), None, &tasks, 0)
                .text()
                .ends_with("2 tasks are late.")
        );
        tasks[1].status = TaskStatus::Done;
        assert!(
            greeting(now(), None, &tasks, 0)
                .text()
                .ends_with("One is 2 days late.")
        );
        let today = [task("Call Maya", "2026-09-03")];
        assert!(
            greeting(now(), None, &today, 2)
                .text()
                .ends_with("Call Maya is due today, and 2 agents are waiting for you.")
        );
    }
}
