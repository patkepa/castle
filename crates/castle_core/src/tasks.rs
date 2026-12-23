use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use anyhow::{Result, bail};
use castle_contracts::{Task, TaskPerson, TaskStatus, TaskSubtask};
use chrono::{DateTime, NaiveDate};
use regex::Regex;
use serde_json::Value;

use crate::{
    model::SourceNote,
    normalization::{clean_inline_markdown, first_string, normalize_reference},
    references::{ReferenceLookup, build_reference_lookup, resolve_many},
};

/// Frontmatter keys that hold relations to other tasks.
pub(crate) const PARENT_KEY: &str = "parent";
pub(crate) const BLOCKED_BY_KEY: &str = "blocked_by";
pub(crate) const RELATED_KEY: &str = "related";

/// Resolves the references in a task's relation fields to task ids.
pub(crate) struct TaskReferences<'a> {
    notes: Vec<&'a SourceNote>,
    lookup: ReferenceLookup,
}

impl<'a> TaskReferences<'a> {
    pub(crate) fn new(task_notes: &[&'a SourceNote]) -> Self {
        Self {
            notes: task_notes.to_vec(),
            lookup: build_reference_lookup(task_notes),
        }
    }

    /// Returns the task id a reference names, or `None` when it names no
    /// task or more than one.
    pub(crate) fn resolve(&self, reference: &str) -> Option<&'a str> {
        match self.lookup.get(&normalize_reference(reference))?.as_slice() {
            [index] => Some(self.notes[*index].id.as_str()),
            _ => None,
        }
    }

    /// Resolves every reference, skipping unresolved ones, duplicates and `own_id`.
    fn resolve_all(&self, references: &[String], own_id: &str) -> Vec<String> {
        let mut seen = HashSet::new();
        references
            .iter()
            .filter_map(|reference| self.resolve(reference))
            .filter(|id| *id != own_id && seen.insert(*id))
            .map(str::to_owned)
            .collect()
    }
}

/// Reads a relation field as written: a single reference or a list.
fn relation_references(value: Option<&Value>) -> Vec<String> {
    let values = match value {
        Some(Value::Array(values)) => values.iter().collect(),
        Some(value) => vec![value],
        None => Vec::new(),
    };
    values
        .into_iter()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect()
}

static CHECKLIST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*[-*+]\s+\[([ xX])\]\s+(.+?)\s*$").unwrap());

pub(crate) fn build_tasks(
    task_notes: &[&SourceNote],
    person_notes: &[&SourceNote],
) -> Result<Vec<Task>> {
    let people_lookup = build_reference_lookup(person_notes);
    let task_references = TaskReferences::new(task_notes);
    let people_by_id = person_notes
        .iter()
        .map(|note| (note.id.as_str(), *note))
        .collect::<HashMap<_, _>>();
    let mut ids = HashSet::new();
    let mut tasks = Vec::new();
    for note in task_notes {
        let context = &note.source_file;
        let frontmatter = &note.frontmatter;
        if first_string(frontmatter.get("type")) != "task" {
            bail!("{context}: type must be \"task\"");
        }
        if frontmatter.get("schema_version").and_then(Value::as_i64) != Some(1) {
            bail!("{context}: schema_version must be 1");
        }
        if !ids.insert(note.id.clone()) {
            bail!("{context}: duplicate task id \"{}\"", note.id);
        }
        let status = task_status(
            &required(frontmatter.get("status"), "status", context)?,
            context,
        )?;
        let target_date = first_string(frontmatter.get("due_date"));
        if !target_date.is_empty() {
            assert_date(&target_date, context)?;
        }
        let target_time = first_string(frontmatter.get("due_time"));
        if !target_time.is_empty() {
            assert_time(&target_time, "time", context)?;
            if target_date.is_empty() {
                bail!("{context}: time requires a date");
            }
        }
        let recurrence = frontmatter
            .get("recurrence")
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map_err(|_| {
                anyhow::anyhow!("{context}: expected daily, weekly or monthly recurrence")
            })?;
        let reminder_minutes = frontmatter
            .get("reminder_minutes")
            .map(|value| {
                value
                    .as_u64()
                    .filter(|n| *n <= 10080)
                    .map(|n| n as u32)
                    .ok_or_else(|| {
                        anyhow::anyhow!("{context}: reminder_minutes must be between 0 and 10080")
                    })
            })
            .transpose()?;
        if target_date.is_empty() && (recurrence.is_some() || reminder_minutes.is_some()) {
            bail!("{context}: repeating tasks and reminders require a date");
        }
        let estimate_minutes = optional_positive_integer(
            frontmatter.get("estimate_minutes"),
            "estimate_minutes",
            context,
        )?;
        let created_at = optional_datetime(frontmatter.get("created"), "created", context)?;
        let completed_at =
            optional_datetime(frontmatter.get("completed_at"), "completed_at", context)?;
        if !completed_at.is_empty() && status != TaskStatus::Done {
            bail!("{context}: completed_at requires status \"done\"");
        }
        let sort_order =
            optional_nonnegative(frontmatter.get("sort_order"), "sort_order", context)?;
        let mut people = resolve_many(
            frontmatter.get("people"),
            person_notes,
            &people_lookup,
            context,
            "people",
        )?;
        let mut resolved_ids = people
            .iter()
            .map(|note| note.id.clone())
            .collect::<HashSet<_>>();
        for outgoing in &note.outgoing_note_ids {
            if let Some(person) = people_by_id
                .get(outgoing.as_str())
                .filter(|person| resolved_ids.insert(person.id.clone()))
            {
                people.push(person);
            }
        }
        tasks.push(Task {
            id: note.id.clone(),
            note_id: note.id.clone(),
            route: note.route.clone(),
            title: note.title.clone(),
            description: nonempty(frontmatter.get("description"))
                .unwrap_or_else(|| note.excerpt.clone()),
            status,
            target_date,
            target_time,
            recurrence,
            reminder_minutes,
            estimate_minutes,
            created_at,
            completed_at,
            sort_order,
            modified_at: note.modified_at.clone(),
            tags: note.tags.clone(),
            people: people.into_iter().map(task_person).collect(),
            subtasks: parse_checklist(&note.content, &note.id),
            parent_task_id: task_references
                .resolve_all(&relation_references(frontmatter.get(PARENT_KEY)), &note.id)
                .into_iter()
                .next()
                .unwrap_or_default(),
            child_task_ids: Vec::new(),
            blocked_by_task_ids: task_references.resolve_all(
                &relation_references(frontmatter.get(BLOCKED_BY_KEY)),
                &note.id,
            ),
            blocking_task_ids: Vec::new(),
            related_task_ids: task_references
                .resolve_all(&relation_references(frontmatter.get(RELATED_KEY)), &note.id),
            waiting: false,
        });
    }
    tasks.sort_by(compare_tasks);
    link_task_relations(&mut tasks);
    Ok(tasks)
}

/// Fills in the relations each task gets from the others: sub-tasks,
/// blocking, related tasks in both directions, and whether it is waiting.
/// A `parent` that would close a loop is dropped so parents always form a tree.
fn link_task_relations(tasks: &mut [Task]) {
    let index = tasks
        .iter()
        .enumerate()
        .map(|(position, task)| (task.id.clone(), position))
        .collect::<HashMap<_, _>>();
    let mut by_id = tasks.iter().map(|task| task.id.clone()).collect::<Vec<_>>();
    by_id.sort();
    for id in by_id {
        let start = index[&id];
        let mut visited = HashSet::from([start]);
        let mut current = start;
        while let Some(&parent) = index.get(&tasks[current].parent_task_id) {
            if !visited.insert(parent) {
                if parent == start {
                    tasks[start].parent_task_id.clear();
                }
                break;
            }
            current = parent;
        }
    }
    let mut children = vec![Vec::new(); tasks.len()];
    let mut blocking = vec![Vec::new(); tasks.len()];
    let mut related = tasks
        .iter()
        .map(|task| task.related_task_ids.clone())
        .collect::<Vec<_>>();
    for task in tasks.iter() {
        if let Some(&parent) = index.get(&task.parent_task_id) {
            children[parent].push(task.id.clone());
        }
        for blocker in &task.blocked_by_task_ids {
            if let Some(&blocker) = index.get(blocker) {
                blocking[blocker].push(task.id.clone());
            }
        }
        for other in &task.related_task_ids {
            if let Some(&other) = index.get(other)
                && !related[other].contains(&task.id)
            {
                related[other].push(task.id.clone());
            }
        }
    }
    let unfinished = tasks
        .iter()
        .map(|task| task.status != TaskStatus::Done)
        .collect::<Vec<_>>();
    for (position, task) in tasks.iter_mut().enumerate() {
        task.child_task_ids = std::mem::take(&mut children[position]);
        task.blocking_task_ids = std::mem::take(&mut blocking[position]);
        task.related_task_ids = std::mem::take(&mut related[position]);
        task.waiting = unfinished[position]
            && task.blocked_by_task_ids.iter().any(|blocker| {
                index
                    .get(blocker)
                    .is_some_and(|&blocker| unfinished[blocker])
            });
    }
}

fn task_person(person: &SourceNote) -> TaskPerson {
    TaskPerson {
        note_id: person.id.clone(),
        name: person.title.clone(),
        route: person.route.clone(),
        avatar_url: person.avatar_url.clone(),
    }
}

fn parse_checklist(content: &str, task_id: &str) -> Vec<TaskSubtask> {
    CHECKLIST
        .captures_iter(content)
        .enumerate()
        .map(|(index, capture)| TaskSubtask {
            id: format!("{task_id}:subtask-{}", index + 1),
            title: clean_inline_markdown(&capture[2]),
            completed: capture[1].eq_ignore_ascii_case("x"),
        })
        .collect()
}

fn compare_tasks(left: &Task, right: &Task) -> Ordering {
    let left_order = left.sort_order;
    let right_order = right.sort_order;
    match (left_order > 0.0, right_order > 0.0) {
        (true, true) => left_order
            .partial_cmp(&right_order)
            .unwrap_or(Ordering::Equal),
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        _ => Ordering::Equal,
    }
    .then_with(|| (left.status == TaskStatus::Done).cmp(&(right.status == TaskStatus::Done)))
    .then_with(|| optional_cmp(&left.target_date, &right.target_date))
    .then_with(|| optional_cmp(&left.target_time, &right.target_time))
    .then_with(|| left.title.cmp(&right.title))
}

fn task_status(value: &str, context: &str) -> Result<TaskStatus> {
    match value {
        "todo" => Ok(TaskStatus::Todo),
        "in_progress" => Ok(TaskStatus::InProgress),
        "blocked" => Ok(TaskStatus::Blocked),
        "done" => Ok(TaskStatus::Done),
        _ => bail!("{context}: invalid task status"),
    }
}

fn optional_cmp(left: &str, right: &str) -> Ordering {
    match (left.is_empty(), right.is_empty()) {
        (false, false) => left.cmp(right),
        (false, true) => Ordering::Less,
        (true, false) => Ordering::Greater,
        _ => Ordering::Equal,
    }
}
pub(crate) fn required(value: Option<&Value>, field: &str, context: &str) -> Result<String> {
    nonempty(value).ok_or_else(|| anyhow::anyhow!("{context}: {field} is required"))
}
pub(crate) fn nonempty(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}
pub(crate) fn assert_date(value: &str, context: &str) -> Result<()> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map(|_| ())
        .map_err(|_| anyhow::anyhow!("{context}: date must be a valid YYYY-MM-DD calendar date"))
}
pub(crate) fn assert_time(value: &str, field: &str, context: &str) -> Result<()> {
    if Regex::new(r"^(?:[01]\d|2[0-3]):[0-5]\d$")
        .unwrap()
        .is_match(value)
    {
        Ok(())
    } else {
        bail!("{context}: {field} must use 24-hour HH:MM")
    }
}
pub(crate) fn time_minutes(value: &str) -> i32 {
    value[..2].parse::<i32>().unwrap_or(0) * 60 + value[3..].parse::<i32>().unwrap_or(0)
}
fn optional_datetime(value: Option<&Value>, field: &str, context: &str) -> Result<String> {
    let value = first_string(value);
    if value.is_empty() {
        return Ok(value);
    }
    if NaiveDate::parse_from_str(&value, "%Y-%m-%d").is_ok()
        || DateTime::parse_from_rfc3339(&value).is_ok()
    {
        Ok(value)
    } else {
        bail!("{context}: {field} must be a valid ISO date or date-time")
    }
}
fn optional_positive_integer(value: Option<&Value>, field: &str, context: &str) -> Result<i64> {
    match value {
        None | Some(Value::Null) => Ok(0),
        Some(Value::String(value)) if value.is_empty() => Ok(0),
        Some(value) => value
            .as_i64()
            .filter(|value| *value > 0)
            .ok_or_else(|| anyhow::anyhow!("{context}: {field} must be a positive integer")),
    }
}
fn optional_nonnegative(value: Option<&Value>, field: &str, context: &str) -> Result<f64> {
    match value {
        None | Some(Value::Null) => Ok(0.0),
        Some(Value::String(value)) if value.is_empty() => Ok(0.0),
        Some(value) => value
            .as_f64()
            .filter(|value| *value >= 0.0)
            .ok_or_else(|| anyhow::anyhow!("{context}: {field} must be a non-negative number")),
    }
}
