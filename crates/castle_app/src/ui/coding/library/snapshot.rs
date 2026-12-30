use super::*;
use std::fmt::Write;

pub(super) const MAX_BYTES: usize = castle_runtime::agents::Record::MAX_BYTES;

pub(super) fn build(
    library: &AppSnapshot,
    key: &str,
    kind: ContextKind,
    title: &str,
    text: String,
) -> CastleContext {
    let id = castle_runtime::source_revision(&format!("{:?}/{kind:?}/{key}", library.project_path));
    CastleContext::new(id, kind, title.to_string(), text)
}

pub(super) fn task(library: &AppSnapshot, task: &Task) -> CastleContext {
    let mut text = format!("Status: {}\n", task.status.as_str());
    if !task.target_date.is_empty() {
        writeln!(text, "Due: {} {}", task.target_date, task.target_time).unwrap();
    }
    if let Some(every) = task.recurrence {
        writeln!(text, "Repeats: {}", every.as_str()).unwrap();
    }
    if !task.people.is_empty() {
        writeln!(
            text,
            "People: {}",
            task.people
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
        .unwrap();
    }
    for (label, ids) in [
        ("Parent", std::slice::from_ref(&task.parent_task_id)),
        ("Blocked by", task.blocked_by_task_ids.as_slice()),
        ("Blocks", &task.blocking_task_ids),
        ("Child", &task.child_task_ids),
        ("Related", &task.related_task_ids),
    ] {
        for id in ids.iter().filter(|id| !id.is_empty()) {
            if let Some(other) = library.tasks.iter().find(|other| &other.id == id) {
                writeln!(text, "{label}: {} ({})", other.title, other.status.as_str()).unwrap();
            }
        }
    }
    // The checklist is parsed from this body. Keep it in place with any
    // surrounding requirements, links, code blocks and nested steps.
    let body = library
        .note_content(&task.note_id)
        .map_or("", |n| n.content.trim());
    let automatic_description = library
        .note_by_id(&task.note_id)
        .is_some_and(|n| n.excerpt == task.description);
    if !task.description.is_empty() && (body.is_empty() || !automatic_description) {
        writeln!(text, "{}", task.description).unwrap();
    }
    text.push_str(body);
    build(library, &task.note_id, ContextKind::Task, &task.title, text)
}

pub(in crate::ui::coding) fn company(note: &CatalogNote) -> String {
    note.sidebar
        .iter()
        .flat_map(|s| &s.facts)
        .filter(|f| f.href.is_none() && matches!(f.label.as_str(), "Company" | "Department"))
        .map(|f| f.value.as_str())
        .collect::<Vec<_>>()
        .join(" · ")
}

pub(super) fn record(library: &AppSnapshot, id: &str) -> Result<CastleContext> {
    let note = library
        .note_by_id(id)
        .context("The item is no longer available.")?;
    let (kind, text) = match note.section.as_str() {
        "tasks" => {
            let item = library
                .tasks
                .iter()
                .find(|t| t.note_id == id)
                .context("The task is unavailable.")?;
            return Ok(task(library, item));
        }
        "events" => {
            let event = library
                .calendar_events
                .iter()
                .find(|e| e.note_id == id)
                .context("The event is unavailable.")?;
            let mut text = format!("Starts: {} {}", event.date, event.start_time);
            if let Some(end) = &event.end_time {
                let day = event.end_date.as_deref().unwrap_or_else(|| {
                    if end < &event.start_time {
                        "next day"
                    } else {
                        &event.date
                    }
                });
                write!(text, "\nEnds: {day} {end}").unwrap();
            }
            if event.recurrence.is_some() {
                text.push_str("\nRepeats weekly");
                if let Some(until) = &event.repeat_until {
                    write!(text, " until {until}").unwrap();
                }
            }
            if !event.people.is_empty() {
                write!(
                    text,
                    "\nParticipants: {}",
                    event
                        .people
                        .iter()
                        .map(|p| p.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
                .unwrap();
            }
            write!(text, "\n{}", event.description).unwrap();
            (ContextKind::Event, text)
        }
        "people" => (
            ContextKind::Person,
            format!("{}\n{}", note.title, company(note))
                .trim()
                .to_owned(),
        ),
        _ => {
            let body = &library
                .note_content(id)
                .context("The note is unavailable.")?
                .content;
            ensure!(
                body.len() <= MAX_BYTES,
                "This note exceeds 32 KB. Copy the relevant passage instead."
            );
            (ContextKind::Note, body.clone())
        }
    };
    Ok(build(library, id, kind, &note.title, text))
}
