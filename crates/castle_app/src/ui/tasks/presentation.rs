use std::{cmp::Ordering, collections::BTreeMap};

use castle_runtime::{Task, TaskStatus, locale_compare};
use chrono::{Days, NaiveDate};

pub(super) const PERSONAL: &str = "personal";
pub(super) const GROUP_TAG: &str = "group:";
pub(super) const DEADLINE_TAG: &str = "deadline:";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum TaskGroup {
    #[default]
    All,
    Inbox,
    Today,
    Upcoming,
    Completed,
    Custom(String),
}

impl TaskGroup {
    pub(super) const BUILT_IN: [Self; 5] = [
        Self::All,
        Self::Inbox,
        Self::Today,
        Self::Upcoming,
        Self::Completed,
    ];

    pub(super) fn label(&self) -> &str {
        match self {
            Self::All => "All tasks",
            Self::Inbox => "Inbox",
            Self::Today => "Today",
            Self::Upcoming => "Upcoming",
            Self::Completed => "Completed",
            Self::Custom(name) => name,
        }
    }

    pub(super) fn empty_title(&self) -> String {
        match self {
            TaskGroup::Today => "Nothing due today".to_owned(),
            TaskGroup::Upcoming => "Nothing scheduled".to_owned(),
            TaskGroup::Inbox => "Inbox is empty".to_owned(),
            TaskGroup::Completed => "Nothing completed yet".to_owned(),
            TaskGroup::All => "All done".to_owned(),
            TaskGroup::Custom(name) => format!("Nothing to do in {name}"),
        }
    }

    pub(super) fn same_filter(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Custom(left), Self::Custom(right)) => {
                left.to_lowercase() == right.to_lowercase()
            }
            _ => self == other,
        }
    }

    pub(super) fn matches(&self, task: &Task, today: NaiveDate) -> bool {
        match self {
            Self::All => true,
            Self::Inbox => tag_value(&task.tags, GROUP_TAG).is_empty(),
            Self::Completed => task.status == TaskStatus::Done,
            Self::Custom(name) => {
                tag_value(&task.tags, GROUP_TAG).to_lowercase() == name.to_lowercase()
            }
            // Today also gathers what is overdue, so nothing late hides
            // between lists.
            Self::Today | Self::Upcoming => {
                !task.status.is_closed()
                    && task_date(task).is_some_and(|date| {
                        if *self == Self::Today {
                            date <= today
                        } else {
                            date > today
                        }
                    })
            }
        }
    }
}

pub(super) fn tag_value<'a>(tags: &'a [String], prefix: &str) -> &'a str {
    tags.iter()
        .find_map(|tag| {
            tag.get(..prefix.len())?
                .eq_ignore_ascii_case(prefix)
                .then(|| tag[prefix.len()..].trim())
        })
        .unwrap_or_default()
}

pub(super) fn custom_groups(saved: &[String], tasks: &[&Task]) -> Vec<String> {
    let names = saved
        .iter()
        .map(String::as_str)
        .chain(tasks.iter().map(|task| tag_value(&task.tags, GROUP_TAG)))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| (name.to_lowercase(), name))
        .collect::<BTreeMap<_, _>>();
    let mut groups = names.into_values().map(str::to_owned).collect::<Vec<_>>();
    groups.sort_by(|left, right| locale_compare(left, right));
    groups
}

pub(super) fn default_task(tasks: &[&Task]) -> Option<String> {
    tasks
        .iter()
        .find(|task| !task.status.is_closed() && !task.people.is_empty())
        .or_else(|| tasks.iter().find(|task| !task.status.is_closed()))
        .or_else(|| tasks.first())
        .map(|task| task.id.clone())
}

pub(super) fn task_matches(task: &Task, status: Option<TaskStatus>, query: &str) -> bool {
    status.is_none_or(|status| task.status == status)
        && (query.is_empty()
            || [
                task.title.as_str(),
                task.description.as_str(),
                task.status.as_str(),
                super::readable_status(task.status),
                &task.tags.join(" "),
                &task
                    .people
                    .iter()
                    .map(|person| person.name.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
                &task
                    .subtasks
                    .iter()
                    .map(|item| item.title.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            ]
            .join(" ")
            .to_lowercase()
            .contains(query))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum DateGroup {
    Overdue,
    Today,
    Tomorrow,
    Upcoming,
    Undated,
    Failed,
    Cancelled,
    Completed,
}

impl DateGroup {
    pub(super) fn ink(self) -> u32 {
        use crate::theme::*;
        match self {
            Self::Overdue | Self::Failed => DANGER,
            Self::Completed => SUCCESS,
            Self::Cancelled => StatusTone::Inactive.ink(false),
            _ => QUIET,
        }
    }

    pub(super) fn for_task(task: &Task, today: NaiveDate) -> Self {
        match task.status {
            TaskStatus::Done => return Self::Completed,
            TaskStatus::Failed => return Self::Failed,
            TaskStatus::Cancelled => return Self::Cancelled,
            _ => {}
        }
        let Some(date) = task_date(task) else {
            return Self::Undated;
        };
        match date.cmp(&today) {
            Ordering::Less => Self::Overdue,
            Ordering::Equal => Self::Today,
            Ordering::Greater if today.checked_add_days(Days::new(1)) == Some(date) => {
                Self::Tomorrow
            }
            Ordering::Greater => Self::Upcoming,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Overdue => "Overdue",
            Self::Today => "Due today",
            Self::Tomorrow => "Tomorrow",
            Self::Upcoming => "Upcoming",
            Self::Undated => "No date",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
            Self::Completed => "Completed",
        }
    }
}

pub(in crate::ui) fn due_label(task: &Task, today: NaiveDate) -> String {
    let Some(date) = task_date(task) else {
        return "No date".into();
    };
    if deadline_date(task) == Some(date) && task.target_date != date.to_string() {
        return format!("Deadline · {}", relative_date(date, today));
    }
    planned_label(task, today)
}

fn relative_date(date: NaiveDate, today: NaiveDate) -> String {
    if date == today {
        "Today".into()
    } else if today.checked_add_days(Days::new(1)) == Some(date) {
        "Tomorrow".into()
    } else {
        date.format("%-d %b").to_string()
    }
}

pub(super) fn planned_label(task: &Task, today: NaiveDate) -> String {
    let Ok(date) = task.target_date.parse::<NaiveDate>() else {
        return "Set due date".into();
    };
    let mut label = relative_date(date, today);
    if !task.target_time.is_empty() {
        label.push_str(" · ");
        label.push_str(&task.target_time);
    }
    label
}

/// How many tasks are late or due today: what the Todo tab's badge shows.
pub(super) fn due_count<'a>(tasks: impl IntoIterator<Item = &'a Task>, today: NaiveDate) -> usize {
    tasks
        .into_iter()
        .filter(|task| {
            matches!(
                DateGroup::for_task(task, today),
                DateGroup::Overdue | DateGroup::Today
            )
        })
        .count()
}

pub(in crate::ui) fn deadline_date(task: &Task) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(tag_value(&task.tags, DEADLINE_TAG), "%Y-%m-%d").ok()
}

pub(in crate::ui) fn task_date(task: &Task) -> Option<NaiveDate> {
    let due = NaiveDate::parse_from_str(&task.target_date, "%Y-%m-%d").ok();
    due.into_iter().chain(deadline_date(task)).min()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_final_deadline_alone_or_before_the_planned_date_is_actionable() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let mut report = task("", TaskStatus::Todo, &["Deadline:2026-12-05"]);
        assert!(TaskGroup::Today.matches(&report, today));
        assert_eq!(due_count([&report], today), 1);
        assert_eq!(due_label(&report, today), "Deadline · Today");
        report.target_date = "2026-12-10".into();
        report.target_time = "14:00".into();
        assert_eq!(due_label(&report, today), "Deadline · Today");
        assert!(!TaskGroup::Upcoming.matches(&report, today));
        assert!(DateGroup::for_task(&report, today.succ_opt().unwrap()) == DateGroup::Overdue);
        report.target_date = "2026-12-04".into();
        assert_eq!(due_label(&report, today), "4 Dec · 14:00");
        report.status = TaskStatus::Done;
        assert_eq!(due_count([&report], today), 0);
    }

    #[test]
    fn review_stays_actionable_and_closed_outcomes_have_their_own_sections() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let review = task("2026-12-04", TaskStatus::InReview, &[]);
        let failed = task("2026-12-04", TaskStatus::Failed, &[]);
        let cancelled = task("2026-12-06", TaskStatus::Cancelled, &[]);
        assert_eq!(due_count([&review, &failed, &cancelled], today), 1);
        assert!(TaskGroup::Today.matches(&review, today));
        assert!(task_matches(
            &review,
            Some(TaskStatus::InReview),
            "in review"
        ));
        assert!(task_matches(&review, None, "in_review"));
        assert!(!task_matches(&review, Some(TaskStatus::Failed), ""));
        for (task, section) in [
            (&failed, DateGroup::Failed),
            (&cancelled, DateGroup::Cancelled),
        ] {
            assert!(TaskGroup::All.matches(task, today));
            assert!(!TaskGroup::Today.matches(task, today));
            assert!(!TaskGroup::Upcoming.matches(task, today));
            assert!(!TaskGroup::Completed.matches(task, today));
            assert!(DateGroup::for_task(task, today) == section);
            assert!(task_matches(task, Some(task.status), task.status.as_str()));
        }
    }

    #[test]
    fn the_badge_counts_late_and_today_tasks_still_to_do() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let tasks = [
            task("2026-12-01", TaskStatus::Todo, &[]),
            task("2026-12-05", TaskStatus::InProgress, &[]),
            task("2026-12-05", TaskStatus::Done, &[]),
            task("2026-12-06", TaskStatus::Todo, &[]),
            task("", TaskStatus::Todo, &[]),
        ];
        assert_eq!(due_count(&tasks, today), 2);
    }

    fn task(date: &str, status: TaskStatus, tags: &[&str]) -> Task {
        Task {
            id: "task".into(),
            note_id: "tasks/task".into(),
            route: "/note/tasks/task".into(),
            title: "Test task".into(),
            description: String::new(),
            status,
            target_date: date.into(),
            target_time: String::new(),
            estimate_minutes: 0,
            created_at: String::new(),
            completed_at: String::new(),
            sort_order: 0.,
            modified_at: String::new(),
            tags: tags.iter().map(|tag| (*tag).into()).collect(),
            people: Vec::new(),
            subtasks: Vec::new(),
            ..Default::default()
        }
    }

    #[test]
    fn buckets_and_group_filters_handle_dates_and_completed_tasks_like_electron() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        let overdue = task("2026-12-30", TaskStatus::Todo, &[]);
        let due = task("2026-12-31", TaskStatus::Todo, &["group:Planning"]);
        let tomorrow = task("2027-01-01", TaskStatus::Blocked, &[]);
        let completed = task("2027-01-02", TaskStatus::Done, &[]);
        let undated = task("", TaskStatus::Todo, &[]);
        assert!(DateGroup::for_task(&overdue, today) == DateGroup::Overdue);
        assert!(DateGroup::for_task(&tomorrow, today) == DateGroup::Tomorrow);
        assert!(DateGroup::for_task(&completed, today) == DateGroup::Completed);
        assert!(DateGroup::for_task(&undated, today) == DateGroup::Undated);
        assert!(TaskGroup::Today.matches(&due, today));
        assert!(TaskGroup::Today.matches(&overdue, today));
        assert!(!TaskGroup::Today.matches(&tomorrow, today));
        assert!(TaskGroup::Upcoming.matches(&tomorrow, today));
        assert!(!TaskGroup::Upcoming.matches(&completed, today));
        assert!(TaskGroup::Inbox.matches(&completed, today));
        assert!(TaskGroup::Custom("planning".into()).matches(&due, today));
        assert_eq!(
            custom_groups(&["Planning".into(), "Review".into()], &[&due]),
            ["Planning", "Review"]
        );
        assert!(task_matches(
            &tomorrow,
            Some(TaskStatus::Blocked),
            "blocked"
        ));
        assert_eq!(due_label(&tomorrow, today), "Tomorrow");
    }

    #[test]
    fn sorting_uses_persisted_positive_order_then_title() {
        use castle_runtime::compare_task_order;
        let mut a = task("", TaskStatus::Todo, &[]);
        a.title = "An early title".into();
        let mut b = a.clone();
        b.title = "Later title".into();
        assert_eq!(compare_task_order(&a, &b), Ordering::Less);
        b.sort_order = 1000.;
        assert_eq!(compare_task_order(&a, &b), Ordering::Greater);
    }
}
