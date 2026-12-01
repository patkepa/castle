use castle_runtime::{
    AppSnapshot, CatalogNote, LibraryClient, SearchRequest, locale_compare, normalize_search_text,
};

use super::super::library::title_case;
use super::commands::PaletteAction;
use super::diagnostics::SearchComparison;
use crate::route::{Route, folder_path};

const CONTENT_LIMIT: usize = 12;

const PAGES: [(&str, &str, &str, &str); 9] = [
    (
        "Home",
        "Saved links and quick actions",
        "shortcuts links bookmarks start",
        "/",
    ),
    (
        "Library",
        "Browse every note and folder",
        "notes folders browse",
        "/library",
    ),
    (
        "People",
        "Relationships and contacts",
        "relationships contacts graph",
        "/relationship-graph",
    ),
    (
        "Stash",
        "Inbox for uncategorized notes",
        "inbox uncategorized",
        "/browse/stash",
    ),
    (
        "Projects",
        "Project plans and progress",
        "plans progress work",
        "/projects",
    ),
    (
        "Tasks",
        "Personal and project tasks",
        "todos to do actions",
        "/tasks",
    ),
    (
        "Calendar",
        "Schedule and events",
        "schedule events dates",
        "/calendar",
    ),
    (
        "Sheets",
        "Browse OpenDocument spreadsheets in the library",
        "spreadsheet ods open document table",
        "/browse/sheets",
    ),
    (
        "Canvas",
        "Create visual maps in JSON Canvas",
        "whiteboard mind map obsidian json canvas",
        "/canvas",
    ),
];

pub(super) struct ResultRow {
    pub(super) label: String,
    pub(super) detail: String,
    pub(super) target: PaletteTarget,
}

#[derive(Clone)]
pub(super) enum PaletteTarget {
    Route(Route),
    Action(PaletteAction),
}

impl ResultRow {
    fn note(note: &CatalogNote, excerpt: &str) -> Self {
        Self {
            label: note.title.clone(),
            detail: excerpt.to_owned(),
            target: PaletteTarget::Route(Route::Note(note.id.clone())),
        }
    }
}

#[derive(Default)]
pub(super) struct SearchResults {
    pub(super) rows: Vec<ResultRow>,
    pub(super) backend: Option<&'static str>,
    pub(super) comparison: Option<SearchComparison>,
}

pub(super) fn find(client: &LibraryClient, library: &AppSnapshot, query: &str) -> SearchResults {
    if query.is_empty() {
        let folders = folder_rows(library, None);
        let mut recent = library.notes.iter().collect::<Vec<_>>();
        recent.sort_by(|left, right| right.modified_at.cmp(&left.modified_at));
        let rows = folders
            .into_iter()
            .chain(
                recent
                    .into_iter()
                    .take(6)
                    .map(|note| ResultRow::note(note, &note.excerpt)),
            )
            .collect();
        return SearchResults {
            rows,
            ..Default::default()
        };
    }
    let normalized = normalize_search_text(query);
    let tokens = normalized.split_whitespace().collect::<Vec<_>>();
    if tokens.is_empty() {
        return SearchResults::default();
    }
    let mut pages = PAGES
        .into_iter()
        .filter_map(|(label, description, aliases, path)| {
            let searchable = normalize_search_text(&format!("{label} {description} {aliases}"));
            matches(&searchable, &tokens).then(|| {
                (
                    label_score(label, &normalized, &tokens).max(400),
                    ResultRow {
                        label: label.to_owned(),
                        detail: description.to_owned(),
                        target: PaletteTarget::Route(Route::from_path(path, |_| None)),
                    },
                )
            })
        })
        .collect::<Vec<_>>();
    pages.sort_by(|(left_score, left), (right_score, right)| {
        right_score
            .cmp(left_score)
            .then_with(|| locale_compare(&left.label, &right.label))
    });
    let mut rows = pages.into_iter().map(|(_, row)| row).collect::<Vec<_>>();
    let folders = folder_rows(library, Some((&normalized, &tokens)));
    let remaining = CONTENT_LIMIT.saturating_sub(folders.len());
    rows.extend(folders);
    let desktop = client.search(
        library,
        SearchRequest {
            query: query.to_owned(),
            limit: Some(CONTENT_LIMIT),
            ..Default::default()
        },
    );
    let fallback = library.fallback_search(query, CONTENT_LIMIT);
    let fallback_ids = fallback
        .iter()
        .map(|note| note.id.as_str())
        .collect::<Vec<_>>();
    let (backend, comparison) = match desktop {
        Ok(response) => {
            let desktop = response
                .results
                .iter()
                .filter_map(|result| {
                    library
                        .note_by_id(&result.note_id)
                        .map(|note| (note, result.excerpt.as_str()))
                })
                .collect::<Vec<_>>();
            let desktop_ids = desktop
                .iter()
                .map(|(note, _)| note.id.as_str())
                .collect::<Vec<_>>();
            rows.extend(
                desktop
                    .into_iter()
                    .take(remaining)
                    .map(|(note, excerpt)| ResultRow::note(note, excerpt)),
            );
            (
                "Desktop index · lexical",
                SearchComparison::measure(Some(&desktop_ids), Some(&fallback_ids)),
            )
        }
        Err(_) => {
            rows.extend(
                fallback
                    .iter()
                    .take(remaining)
                    .map(|note| ResultRow::note(note, &note.excerpt)),
            );
            (
                "Library search · index unavailable",
                SearchComparison::measure(None, Some(&fallback_ids)),
            )
        }
    };
    SearchResults {
        rows,
        backend: Some(backend),
        comparison: Some(comparison),
    }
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
        .filter(|folder| search.is_some() && folder.note_count > 0)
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
            let trail = std::iter::once(section_label.to_owned())
                .chain(directory.iter().map(|segment| title_case(segment)))
                .collect::<Vec<_>>()
                .join(" / ");
            let score = if let Some((query, tokens)) = search {
                if !matches(&normalize_search_text(&trail), tokens) {
                    return None;
                }
                label_score(&label, query, tokens)
            } else {
                0
            };
            let route = Route::from_path(&folder_path(section, directory), |_| None);
            Some((
                score,
                directory.len(),
                ResultRow {
                    label,
                    detail: format!(
                        "{trail} · {count} {}",
                        if count == 1 { "note" } else { "notes" }
                    ),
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
    use crate::ui::search_palette::diagnostics::SearchDiagnostics;

    #[test]
    fn compares_note_rankings_even_when_folders_fill_the_palette() {
        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        for index in 0..CONTENT_LIMIT {
            let folder = library.join(format!("notes/topic_{index}"));
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("example.md"), "# Topic cobalt\n\nExample note.").unwrap();
        }
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            library,
            repository,
            temporary.path().join("cache"),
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
        let client = session.client();
        let results = find(&client, &snapshot, "topic");
        assert_eq!(results.rows.len(), CONTENT_LIMIT);
        assert!(
            results
                .rows
                .iter()
                .all(|row| matches!(row.target, PaletteTarget::Route(Route::Library { .. })))
        );
        let mut diagnostics = SearchDiagnostics::default();
        diagnostics.record(results.comparison.unwrap());
        assert_eq!(diagnostics.comparisons, 1);
        assert_eq!(diagnostics.failures, 0);
        assert!(diagnostics.mean_overlap().unwrap() > 0.0);

        session.shutdown();
        let fallback = find(&client, &snapshot, "cobalt");
        assert!(
            fallback
                .rows
                .iter()
                .any(|row| matches!(row.target, PaletteTarget::Route(Route::Note(_))))
        );
        diagnostics.record(fallback.comparison.unwrap());
        assert_eq!(diagnostics.comparisons, 2);
        assert_eq!(diagnostics.failures, 1);
        assert!(find(&client, &snapshot, "").comparison.is_none());
    }
}
