use std::path::PathBuf;

use castle_runtime::{
    AppSnapshot, CatalogNote, LibraryClient, SearchRequest, locale_compare, normalize_search_text,
};

use gpui::SharedString;

use super::commands::PaletteAction;
use crate::{
    route::{Route, folder_path},
    theme::StatusTone,
    ui::{
        library::title_case,
        sentence::{self, day},
        sidebar::SidebarApp,
        tasks::{readable_status, stone::status_tone},
    },
};

const CONTENT_LIMIT: usize = 12;

/// Short descriptions and additional search terms. The top bar owns app names and order.
fn app_details(app: SidebarApp) -> (&'static str, &'static str) {
    match app {
        SidebarApp::Library => ("Notes and collections", "folders browse"),
        SidebarApp::People => ("Relationships and contacts", "graph"),
        SidebarApp::Tasks => ("Task list and board", "todos to do actions"),
        SidebarApp::Calendar => ("Schedule and events", "dates"),
        SidebarApp::Canvas => (
            "Boards and drawings",
            "whiteboard mind map cards connect notes tasks ideas",
        ),
        SidebarApp::Code => (
            "Codex and Claude chats",
            "code ai coding developer threads worktree local project",
        ),
    }
}

#[derive(Clone)]
pub(super) struct ResultRow {
    pub(super) label: String,
    /// What is in it or where it is, after the label.
    pub(super) detail: String,
    /// What it is, at the end of the row.
    pub(super) about: SharedString,
    pub(super) tone: Option<StatusTone>,
    pub(super) target: PaletteTarget,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum PaletteTarget {
    App(SidebarApp),
    Route(Route),
    Task(String),
    Person(String),
    Project { path: PathBuf, current: bool },
    Action(PaletteAction),
}

#[derive(PartialEq, Eq)]
pub(super) enum Group {
    Apps,
    Commands,
    Results,
}

impl ResultRow {
    fn app(app: SidebarApp) -> Self {
        let (detail, _) = app_details(app);
        Self {
            label: app.label().into(),
            detail: detail.into(),
            about: "App".into(),
            tone: None,
            target: PaletteTarget::App(app),
        }
    }

    pub(super) fn group(&self) -> Group {
        match self.target {
            PaletteTarget::App(_) => Group::Apps,
            PaletteTarget::Action(_) => Group::Commands,
            _ => Group::Results,
        }
    }

    /// The words around the label, for people who can't see the row.
    pub(super) fn description(&self) -> String {
        [self.about.as_str(), &self.detail]
            .into_iter()
            .filter(|words| !words.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn note(library: &AppSnapshot, note: &CatalogNote, excerpt: &str) -> Self {
        // The global index includes the Markdown behind each app's records.
        let mut tone = None;
        let (about, target) = match note.section.as_str() {
            "tasks" => {
                let task = library.tasks.iter().find(|task| task.note_id == note.id);
                tone = task.map(|task| status_tone(task.status));
                (
                    task.map_or("Task", |task| readable_status(task.status))
                        .into(),
                    PaletteTarget::Task(note.id.clone()),
                )
            }
            "people" => ("Person".into(), PaletteTarget::Person(note.id.clone())),
            "events" => {
                let date = library
                    .calendar_events
                    .iter()
                    .find(|event| event.note_id == note.id)
                    .and_then(|event| event.date.parse().ok());
                let today = chrono::Local::now().date_naive();
                (
                    date.map_or_else(
                        || "Event".into(),
                        |date| format!("Event {}", day(date, today)).into(),
                    ),
                    PaletteTarget::Route(Route::Calendar {
                        date,
                        event: Some(note.id.clone()),
                    }),
                )
            }
            _ => (
                note.section_label.clone().into(),
                PaletteTarget::Route(Route::Note(note.id.clone())),
            ),
        };
        Self {
            label: note.title.clone(),
            detail: crate::ui::preview::plain_preview(excerpt),
            about,
            tone,
            target,
        }
    }
}

/// Complete app names before commands. Only fall back to descriptions and
/// aliases when no name starts with the query.
pub(super) fn suggestions(query: &str, mut commands: Vec<ResultRow>) -> Vec<ResultRow> {
    let query = normalize_search_text(query);
    let apps = SidebarApp::available().iter().copied();
    let mut named = apps
        .clone()
        .filter(|app| normalize_search_text(app.label()).starts_with(&query))
        .map(ResultRow::app)
        .collect::<Vec<_>>();
    if !named.is_empty() {
        named.extend(commands);
        return named;
    }

    if query.chars().count() > 1 {
        let tokens = query.split_whitespace().collect::<Vec<_>>();
        commands.extend(apps.filter_map(|app| {
            let (detail, aliases) = app_details(app);
            let searchable = normalize_search_text(&format!("{} {detail} {aliases}", app.label()));
            matches(&searchable, &tokens).then(|| ResultRow::app(app))
        }));
    }
    commands
}

#[derive(Default)]
pub(super) struct SearchResults {
    pub(super) rows: Vec<ResultRow>,
    pub(super) backend: Option<&'static str>,
}

pub(super) fn find(client: &LibraryClient, library: &AppSnapshot, query: &str) -> SearchResults {
    if query.is_empty() {
        let folders = folder_rows(library, None);
        let rows = folders
            .into_iter()
            .chain(
                library
                    .recent_notes(6)
                    .into_iter()
                    .map(|note| ResultRow::note(library, note, &note.excerpt)),
            )
            .collect();
        return SearchResults {
            rows,
            backend: None,
        };
    }
    let normalized = normalize_search_text(query);
    let tokens = normalized.split_whitespace().collect::<Vec<_>>();
    if tokens.is_empty() {
        return SearchResults::default();
    }
    let mut rows = Vec::new();
    // Sheets is a page inside Library, without an app tab of its own.
    let detail = "Browse OpenDocument spreadsheets in the library";
    let searchable = normalize_search_text(&format!(
        "Sheets {detail} spreadsheet ods open document table"
    ));
    if matches(&searchable, &tokens) {
        rows.push(ResultRow {
            label: "Sheets".into(),
            detail: detail.into(),
            about: "Page".into(),
            tone: None,
            target: PaletteTarget::Route(Route::SheetLibrary(Vec::new())),
        });
    }
    let folders = folder_rows(library, Some((&normalized, &tokens)));
    let remaining = CONTENT_LIMIT.saturating_sub(folders.len());
    rows.extend(folders);
    if remaining == 0 {
        return SearchResults {
            rows,
            backend: None,
        };
    }

    let backend = match client.search_if_ready(
        library,
        SearchRequest {
            query: query.to_owned(),
            limit: Some(remaining),
            ..Default::default()
        },
        castle_runtime::SearchScope::AllNotes,
    ) {
        Ok(Some(response)) => {
            rows.extend(response.results.iter().filter_map(|result| {
                let note = library.note_by_id(&result.note_id)?;
                Some(ResultRow::note(library, note, &result.excerpt))
            }));
            None
        }
        Ok(None) | Err(_) => {
            rows.extend(
                library
                    .fallback_search(query, remaining)
                    .into_iter()
                    .map(|note| ResultRow::note(library, note, &note.excerpt)),
            );
            Some("Showing basic results while the search index is unavailable.")
        }
    };
    SearchResults { rows, backend }
}

fn folder_rows(library: &AppSnapshot, search: Option<(&str, &[&str])>) -> Vec<ResultRow> {
    let sections = library.sections.iter().map(|section| {
        (
            section.id.as_str(),
            section.label.as_str(),
            &[][..],
            section.count,
        )
    });
    let folders = library
        .folders
        .iter()
        .filter(|_| search.is_some())
        .filter_map(|folder| {
            let label = library.section(&folder.section_id)?.label.as_str();
            Some((
                folder.section_id.as_str(),
                label,
                folder.directory.as_slice(),
                folder.note_count,
            ))
        });
    let mut results = sections
        .chain(folders)
        .filter_map(|(section, section_label, directory, count)| {
            let label = directory
                .last()
                .map_or_else(|| section_label.to_owned(), |segment| title_case(segment));
            // The folders around it, from the outermost one in.
            let trail = std::iter::once(section_label.to_owned())
                .chain(directory.iter().map(|segment| title_case(segment)))
                .take(directory.len())
                .collect::<Vec<_>>()
                .join(" / ");
            let score = if let Some((query, tokens)) = search {
                let name = directory.last().map_or(section, String::as_str);
                let searchable = normalize_search_text(&format!("{trail} {label} {name}"));
                if !matches(&searchable, tokens) {
                    return None;
                }
                label_score(&label, query, tokens).max(label_score(name, query, tokens))
            } else {
                0
            };
            let route = Route::from_path(&folder_path(section, directory), |_| None);
            Some((
                score,
                directory.len(),
                ResultRow {
                    label,
                    detail: trail,
                    about: sentence::count(count as i64, "1 note", "notes").into(),
                    tone: None,
                    target: PaletteTarget::Route(route),
                },
            ))
        })
        .collect::<Vec<_>>();
    if search.is_some() {
        results.sort_by(
            |(left_score, left_depth, left), (right_score, right_depth, right)| {
                right_score
                    .cmp(left_score)
                    .then_with(|| left_depth.cmp(right_depth))
                    .then_with(|| locale_compare(&left.label, &right.label))
            },
        );
        results.truncate(CONTENT_LIMIT);
    }
    results.into_iter().map(|(_, _, row)| row).collect()
}

fn matches(value: &str, tokens: &[&str]) -> bool {
    tokens.iter().all(|token| value.contains(token))
}

fn label_score(label: &str, query: &str, tokens: &[&str]) -> usize {
    let label = normalize_search_text(label);
    if label == query {
        1000
    } else if label.starts_with(query) {
        750
    } else if matches(&label, tokens) {
        600
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path, time::Duration};

    use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};

    use super::*;

    fn open(root: &Path) -> (LibrarySession, std::sync::Arc<AppSnapshot>) {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            crate::ui::import_test_project(&root.join("library")),
            repository,
            root.join("cache"),
        ));
        let snapshot = loop {
            match events.recv_timeout(Duration::from_secs(10)).unwrap() {
                RuntimeEvent::LibraryReady { snapshot, .. } => break snapshot,
                RuntimeEvent::ServiceStatus { status, .. } => {
                    assert_ne!(
                        status.kind,
                        castle_runtime::ServiceStatusKind::Unavailable,
                        "{}",
                        status.message
                    );
                }
                _ => {}
            }
        };
        (session, snapshot)
    }

    #[test]
    fn finds_empty_folders_including_those_already_in_notes() {
        let temporary = tempfile::tempdir().unwrap();
        fs::create_dir_all(temporary.path().join("library/notes/field_work")).unwrap();
        let (session, library) = open(temporary.path());
        for query in ["field work", "field_work"] {
            let tokens = query.split_whitespace().collect::<Vec<_>>();
            let rows = folder_rows(&library, Some((query, &tokens)));
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].label, "Field work");
            assert!(
                rows[0].target
                    == PaletteTarget::Route(Route::browse("notes", vec!["field_work".into()]))
            );
        }
        session.shutdown();
    }

    #[test]
    fn global_search_only_suggests_documents_but_finds_records_in_their_apps() {
        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        for (file, markdown) in [
            ("notes/trip.md", "# Trip"),
            (
                "tasks/pack.md",
                "---\ntype: task\nschema_version: 1\nid: task_pack\ntitle: Pack\nstatus: todo\n---\n# Pack",
            ),
            (
                "people/lee.md",
                "---\ntype: person\nschema_version: 1\nid: person_lee\nname: Lee\nalignment: [friend]\nrelation: positive\nknown_from: [unknown]\nlocation: unknown\n---\n# Lee",
            ),
            (
                "events/2026/dinner.md",
                "---\ntype: calendar_event\nschema_version: 1\nid: event_dinner\ndate: '2026-07-14'\nstart: '18:00'\nkind: social\n---\n# Dinner",
            ),
        ] {
            let path = library.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, markdown).unwrap();
        }
        let (session, snapshot) = open(temporary.path());
        let client = session.client();
        let suggestions = find(&client, &snapshot, "");
        assert_eq!(
            suggestions
                .rows
                .iter()
                .map(|row| row.label.as_str())
                .collect::<Vec<_>>(),
            ["Notes", "Trip"]
        );
        let check_records = || {
            for (query, target) in [
                ("pack", PaletteTarget::Task("task_pack".into())),
                ("lee", PaletteTarget::Person("person_lee".into())),
                (
                    "dinner",
                    PaletteTarget::Route(Route::Calendar {
                        date: "2026-07-14".parse().ok(),
                        event: Some("event_dinner".into()),
                    }),
                ),
            ] {
                let results = find(&client, &snapshot, query);
                assert!(
                    results.rows.iter().any(|row| row.target == target),
                    "{query}"
                );
            }
        };
        check_records();
        session.shutdown();
        check_records();
    }

    #[test]
    fn searches_notes_only_when_there_is_room_and_falls_back_on_index_errors() {
        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        for index in 0..CONTENT_LIMIT {
            let folder = library.join(format!("notes/topic_{index}"));
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("example.md"), "# Topic cobalt\n\nExample note.").unwrap();
        }
        let (session, snapshot) = open(temporary.path());
        let client = session.client();
        let results = find(&client, &snapshot, "topic");
        assert_eq!(results.rows.len(), CONTENT_LIMIT);
        assert!(
            results
                .rows
                .iter()
                .all(|row| matches!(row.target, PaletteTarget::Route(Route::Library { .. })))
        );
        let basic = find(&client, &snapshot, "cobalt");
        assert!(basic.backend.is_some());
        assert_eq!(basic.rows.len(), CONTENT_LIMIT);
        client.prepare_search_index(&snapshot).unwrap();
        let indexed = find(&client, &snapshot, "cobalt");
        assert_eq!(indexed.rows.len(), CONTENT_LIMIT);
        assert!(indexed.backend.is_none());

        session.shutdown();
        let folders = find(&client, &snapshot, "topic");
        assert_eq!(folders.rows.len(), CONTENT_LIMIT);
        assert!(folders.backend.is_none());
        let fallback = find(&client, &snapshot, "cobalt");
        assert!(
            fallback
                .rows
                .iter()
                .any(|row| matches!(row.target, PaletteTarget::Route(Route::Note(_))))
        );
        assert!(fallback.backend.is_some());
        assert!(find(&client, &snapshot, "").backend.is_none());
    }
}
