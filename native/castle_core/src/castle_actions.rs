use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use castle_contracts::{CreateSourceInput, CreateTaskInput, TaskFields, TaskStatus};
use chrono::{DateTime, Local, TimeDelta};
use unicode_normalization::UnicodeNormalization;

use crate::{
    CastleService,
    library_creation::{note_stem, snake_case},
    source_storage::{assert_contained, validate_new_source_file},
};

#[derive(Debug)]
pub enum CastleCreation {
    CaptureStash(String),
    CreateTask(String),
    CreateEvent(String),
    CreatePerson(String),
    CreateProject(String),
    OpenTodayJournal,
}

#[derive(Debug)]
pub struct CastleCreationResult {
    pub note_id: String,
    pub created: bool,
    pub event_date: Option<chrono::NaiveDate>,
}

#[derive(Clone, Copy)]
enum SeedKind {
    Stash,
    Event,
    Person,
    Project,
}

impl CastleService {
    pub fn run_creation_action(&mut self, action: CastleCreation) -> Result<CastleCreationResult> {
        self.run_creation_at(action, Local::now())
    }

    fn run_creation_at(
        &mut self,
        action: CastleCreation,
        now: DateTime<Local>,
    ) -> Result<CastleCreationResult> {
        self.refresh_if_changed()?;
        let compilation = self.publication_compilation();
        let root = &compilation.library_root;
        if let CastleCreation::CreateTask(title) = action {
            let title = title_for_action(&title)?;
            let parents = prepare_parent(root, "tasks/task.md")?;
            let result = self.create_task(CreateTaskInput {
                fields: TaskFields {
                    title,
                    description: String::new(),
                    status: TaskStatus::Todo,
                    target_date: String::new(),
                    target_time: String::new(),
                    estimate_minutes: 0,
                    project_id: String::new(),
                    people_ids: Vec::new(),
                    tags: Vec::new(),
                },
            })?;
            parents.keep();
            return Ok(CastleCreationResult {
                note_id: result.source.note_id,
                created: true,
                event_date: None,
            });
        }

        if matches!(action, CastleCreation::OpenTodayJournal) {
            let source_file = journal_source(&now).source_file;
            if let Some(note) = compilation
                .knowledge_base
                .notes
                .iter()
                .find(|note| note.source_file == source_file)
            {
                return Ok(CastleCreationResult {
                    note_id: note.id.clone(),
                    created: false,
                    event_date: None,
                });
            }
        }
        let event_date = matches!(action, CastleCreation::CreateEvent(_)).then(|| now.date_naive());
        let input = action_input(action, now, |id, source| {
            if compilation.source_files_by_note_id.contains_key(id) {
                return Ok(true);
            }
            match fs::symlink_metadata(root.join(source)) {
                Ok(_) => Ok(true),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(error) => Err(error).context("could not check the action destination"),
            }
        })?;
        let parents = prepare_parent(root, &input.source_file)?;
        let result = self.create_source(input)?;
        parents.keep();
        Ok(CastleCreationResult {
            note_id: result.note_id,
            created: true,
            event_date,
        })
    }
}

fn action_input(
    action: CastleCreation,
    now: DateTime<Local>,
    mut occupied: impl FnMut(&str, &str) -> Result<bool>,
) -> Result<CreateSourceInput> {
    let date = now.date_naive();
    let (base, kind, value) = match action {
        CastleCreation::OpenTodayJournal => return Ok(journal_source(&now)),
        CastleCreation::CaptureStash(draft) => {
            let content = draft.trim();
            ensure!(!content.is_empty(), "Add text to capture.");
            let line = content.lines().next().unwrap_or_default().trim();
            let heading = line.trim_start_matches('#');
            let line = if (1..=6).contains(&(line.len() - heading.len()))
                && heading.starts_with(char::is_whitespace)
            {
                heading.trim_start()
            } else {
                line
            };
            let line = line
                .strip_prefix(['-', '*', '+'])
                .filter(|remaining| remaining.starts_with(char::is_whitespace))
                .map_or(line, str::trim_start);
            let label = note_stem(line, 48);
            let timestamp = now.format("%Y_%m_%d_%H_%M_%S_%3f").to_string();
            let base = if label.is_empty() {
                timestamp
            } else {
                format!("{timestamp}_{label}")
            };
            (base, SeedKind::Stash, content.to_owned())
        }
        CastleCreation::CreateEvent(title) => {
            let title = title.trim().replace(['\r', '\n'], " ");
            ensure!(!title.is_empty(), "Add a title for this event.");
            let slug = snake_case(&title.nfkc().collect::<String>());
            (
                format!(
                    "{}_{}",
                    date.format("%Y_%m_%d"),
                    if slug.is_empty() { "event" } else { &slug }
                ),
                SeedKind::Event,
                title,
            )
        }
        CastleCreation::CreatePerson(name) => {
            let name = title_for_action(&name)?;
            let slug = note_stem(&name, 80);
            (
                if slug.is_empty() {
                    "new_person".into()
                } else {
                    slug
                },
                SeedKind::Person,
                name,
            )
        }
        CastleCreation::CreateProject(title) => {
            let title = title_for_action(&title)?;
            let slug = snake_case(&title);
            (
                if slug.is_empty() {
                    "new_project".into()
                } else {
                    slug
                },
                SeedKind::Project,
                title,
            )
        }
        CastleCreation::CreateTask(_) => unreachable!("tasks use the task mutation service"),
    };

    let mut index = 1;
    let (id, source_file) = loop {
        let stem = if index == 1 {
            base.clone()
        } else {
            format!("{base}_{index}")
        };
        let (id, path) = match kind {
            SeedKind::Stash => (format!("stash/{stem}"), format!("stash/{stem}.md")),
            SeedKind::Event => (
                format!("event_{stem}"),
                format!("events/{}/{stem}.md", date.format("%Y")),
            ),
            SeedKind::Person => (format!("person_{stem}"), format!("people/{stem}.md")),
            SeedKind::Project => (
                format!("project_{stem}"),
                format!("projects/{stem}/{stem}.md"),
            ),
        };
        validate_new_source_file(&path)?;
        if !occupied(&id, &path)? {
            break (id, path);
        }
        index += 1;
    };
    let quoted = serde_json::to_string(&value)?;
    let markdown = match kind {
        SeedKind::Stash => format!("{value}\n"),
        SeedKind::Event => {
            let (end, seconds) = now.time().overflowing_add_signed(TimeDelta::hours(1));
            let end_date = if seconds > 0 {
                format!(
                    "end_date: \"{}\"\n",
                    date.succ_opt().context("event end date is out of range")?
                )
            } else {
                String::new()
            };
            format!(
                "---\ntype: calendar_event\nschema_version: 1\nid: {id}\ntitle: {quoted}\ndate: \"{date}\"\nstart: \"{}\"\nend: \"{}\"\n{end_date}kind: work\n---\n\n# {value}\n",
                now.format("%H:%M"),
                end.format("%H:%M")
            )
        }
        SeedKind::Person => format!(
            "---\ntype: person\nschema_version: 1\nid: {id}\nalignment:\n  - unknown\nrelation: neutral\nknown_from:\n  - \"unknown\"\nname: {quoted}\nlocation: \"unknown\"\ntags:\n  - relationship\n---\n\n# {value}\n"
        ),
        SeedKind::Project => format!(
            "---\ntype: project\nschema_version: 1\nid: {id}\ntitle: {quoted}\nstatus: active\nstarted: \"{date}\"\n---\n\n# {value}\n"
        ),
    };
    Ok(CreateSourceInput {
        note_id: id,
        source_file,
        markdown,
    })
}

fn title_for_action(value: &str) -> Result<String> {
    let title = value.split_whitespace().collect::<Vec<_>>().join(" ");
    ensure!(!title.is_empty(), "Add a title before creating this item.");
    Ok(title)
}

fn journal_source(now: &DateTime<Local>) -> CreateSourceInput {
    let date = now.date_naive();
    let id = format!("journal/{}/{date}", date.format("%Y"));
    CreateSourceInput {
        source_file: format!("{id}.md"),
        note_id: id,
        markdown: format!("# {date}\n\n"),
    }
}

struct CreatedParents(Vec<PathBuf>);

impl CreatedParents {
    fn keep(mut self) {
        self.0.clear();
    }
}

impl Drop for CreatedParents {
    fn drop(&mut self) {
        for path in self.0.iter().rev() {
            let _ = fs::remove_dir(path);
        }
    }
}

fn prepare_parent(root: &Path, source: &str) -> Result<CreatedParents> {
    validate_new_source_file(source)?;
    let mut created = CreatedParents(Vec::new());
    let mut path = root.to_owned();
    for component in source
        .rsplit_once('/')
        .context("An action needs a library section")?
        .0
        .split('/')
    {
        path.push(component);
        match fs::create_dir(&path) {
            Ok(()) => created.0.push(path.clone()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error).context("could not create the action folder"),
        }
        let canonical = path.canonicalize()?;
        assert_contained(root, &canonical)?;
        ensure!(
            canonical.is_dir(),
            "Castle action destination is not a folder."
        );
        path = canonical;
    }
    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn event_seed_preserves_local_dates_across_midnight_and_avoids_collisions() {
        let now = Local
            .with_ymd_and_hms(2026, 12, 31, 23, 45, 0)
            .single()
            .unwrap();
        let input = action_input(
            CastleCreation::CreateEvent("Night  meeting".into()),
            now,
            |id, _| Ok(id == "event_2026_12_31_night_meeting"),
        )
        .unwrap();
        assert_eq!(
            input.source_file,
            "events/2026/2026_12_31_night_meeting_2.md"
        );
        assert!(input.markdown.contains("title: \"Night  meeting\"\n"));
        assert!(
            input
                .markdown
                .contains("start: \"23:45\"\nend: \"00:45\"\nend_date: \"2027-01-01\"\n")
        );
    }

    #[test]
    fn stash_seed_preserves_multiline_capture_and_uses_a_portable_filename() {
        let now = Local
            .with_ymd_and_hms(2026, 12, 31, 13, 45, 0)
            .single()
            .unwrap();
        let input = action_input(
            CastleCreation::CaptureStash("  ## Łódź trail\n\n- One\n  ".into()),
            now,
            |_, _| Ok(false),
        )
        .unwrap();
        assert_eq!(
            input.source_file,
            "stash/2026_12_31_13_45_00_000_łódź_trail.md"
        );
        assert_eq!(input.markdown, "## Łódź trail\n\n- One\n");
    }

    #[cfg(unix)]
    #[test]
    fn actions_cannot_create_folders_through_a_library_symlink() {
        let library = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let root = library.path().canonicalize().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), root.join("projects")).unwrap();
        assert!(prepare_parent(&root, "projects/a/a.md").is_err());
        assert!(!elsewhere.path().join("a").exists());
    }
}
