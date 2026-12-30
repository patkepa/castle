//! Only IDs and delivery times go in the local cache. Titles always come
//! from the open project. Moving an occurrence gives it a new identity.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use castle_runtime::{AppSnapshot, CalendarEvent, Task, source_revision};
use chrono::{Days, Local, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

use super::Inbox;
use crate::ui::{
    calendar,
    tasks::reminders::{local_timestamp, task_schedule},
};

const DAY: i64 = 86400;
const LEAD: i64 = 15 * 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Target {
    // Synced additions always recover the current date from the live record.
    Event(String, #[serde(skip)] NaiveDate),
    Task(String),
}

impl Target {
    pub(super) fn note(&self) -> &str {
        match self {
            Self::Event(id, _) | Self::Task(id) => id,
        }
    }
}

#[derive(Clone, Debug)]
pub(in crate::ui) struct Reminder {
    pub(in crate::ui) key: String,
    pub(in crate::ui) title: String,
    pub(in crate::ui) at: i64,
    pub(in crate::ui) calendar: bool,
    pub(super) target: Target,
    pub(super) due: NaiveDateTime,
    pub(super) original: i64,
}

impl Reminder {
    pub(super) fn id(&self) -> String {
        format!("{}:{}", self.key, self.original)
    }

    pub(in crate::ui) fn task(task: &Task) -> Option<Self> {
        let (due, at) = task_schedule(task, &Local)?;
        Some(Self {
            key: source_revision(&task.id),
            title: task.title.clone(),
            target: Target::Task(task.note_id.clone()),
            at,
            original: at,
            due,
            calendar: false,
        })
    }

    pub(super) fn active(&self, now: i64) -> bool {
        self.at <= now && now - self.at < DAY
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Preferences {
    pub(super) calendar_alerts: bool,
    /// None means dismissed, otherwise the time to show it again.
    pub(super) actions: BTreeMap<String, Option<i64>>,
    pub(super) incoming: Vec<Arrival>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Arrival {
    pub(super) target: Target,
    pub(super) at: i64,
}

impl Preferences {
    pub(super) fn save(&self, path: &Path) -> anyhow::Result<()> {
        let parent = path.parent().unwrap();
        std::fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer(&mut file, self)?;
        file.persist(path)?;
        Ok(())
    }
}

pub(in crate::ui) fn project_key(project: &Path) -> String {
    source_revision(&format!("{:?}", project.as_os_str()))
}

impl Inbox {
    pub(in crate::ui) fn receive_changes(&mut self, before: &AppSnapshot, after: &AppSnapshot) {
        let at = Local::now().timestamp();
        let added = after
            .calendar_events
            .iter()
            .filter_map(|event| {
                Some(Target::Event(
                    event.note_id.clone(),
                    event.date.parse().ok()?,
                ))
            })
            .chain(
                after
                    .tasks
                    .iter()
                    .filter(|task| !task.status.is_closed())
                    .map(|task| Target::Task(task.note_id.clone())),
            );
        let mut changed = false;
        for target in added {
            if before.note_by_id(target.note()).is_none() {
                self.prefs.incoming.push(Arrival { target, at });
                changed = true;
            }
        }
        if changed {
            self.persist();
        }
    }

    pub(in crate::ui) fn schedule(&mut self, library: &AppSnapshot, cache: &Path, now: i64) {
        if self.path.is_none() {
            let path: PathBuf = cache
                .join("inbox")
                .join(format!("{}.json", project_key(&library.project_path)));
            if let Ok(bytes) = std::fs::read(&path)
                && let Ok(prefs) = serde_json::from_slice(&bytes)
            {
                self.prefs = prefs;
            }
            self.path = Some(path);
        }
        let saved = (self.prefs.incoming.len(), self.prefs.actions.len());
        self.rebuild(
            &library.tasks,
            &library.calendar_events,
            Local::now().date_naive(),
        );
        self.prefs.incoming.retain_mut(|arrival| {
            if now - arrival.at >= DAY {
                return false;
            }
            match &mut arrival.target {
                Target::Event(id, day) => library
                    .calendar_events
                    .iter()
                    .find(|e| e.note_id == *id)
                    .and_then(|e| e.date.parse().ok())
                    .is_some_and(|date| {
                        *day = date;
                        true
                    }),
                Target::Task(id) => library
                    .tasks
                    .iter()
                    .any(|t| t.note_id == *id && !t.status.is_closed()),
            }
        });
        self.tick(now);
        if saved != (self.prefs.incoming.len(), self.prefs.actions.len()) {
            self.persist();
        }
    }

    pub(super) fn rebuild(&mut self, tasks: &[Task], events: &[CalendarEvent], today: NaiveDate) {
        let mut reminders: Vec<_> = tasks.iter().filter_map(Reminder::task).collect();
        let first = today.pred_opt().unwrap_or(today);
        let horizon = if self.prefs.calendar_alerts { 28 } else { 1 };
        let last = today.checked_add_days(Days::new(horizon)).unwrap_or(today);
        for event in events {
            calendar::event_starts(event, first, last, |due| {
                let Some(start) = local_timestamp(due, &Local) else {
                    return;
                };
                let at = start - LEAD;
                reminders.push(Reminder {
                    key: format!("event.{}.{}", source_revision(&event.id), due.date()),
                    title: event.title.clone(),
                    target: Target::Event(event.note_id.clone(), due.date()),
                    at,
                    original: at,
                    due,
                    calendar: true,
                });
            });
        }
        let mut actions = BTreeMap::new();
        reminders.retain_mut(|item| {
            let id = item.id();
            match self.prefs.actions.remove(&id) {
                Some(action) => {
                    actions.insert(id, action);
                    if let Some(at) = action {
                        item.at = at;
                    }
                    action.is_some()
                }
                None => true,
            }
        });
        self.prefs.actions = actions;
        reminders.sort_by_key(|r| r.at);
        self.reminders = reminders;
    }

    pub(in crate::ui) fn tick(&mut self, now: i64) {
        self.now = now;
        self.schedule_changed = true;
        self.prefs.incoming.retain(|a| {
            now - a.at < DAY
                && !self
                    .reminders
                    .iter()
                    .any(|r| r.target == a.target && r.active(now))
        });
        self.active = self.reminders.partition_point(|r| r.at <= now - DAY)
            ..self.reminders.partition_point(|r| r.at <= now);
    }

    pub(in crate::ui) fn system_reminders(&self) -> impl Iterator<Item = &Reminder> {
        self.reminders
            .iter()
            .filter(|r| !r.calendar || self.prefs.calendar_alerts)
    }
}
