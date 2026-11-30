use castle_runtime::{
    AppSnapshot, CatalogNote, LibraryClient, SearchRequest, locale_compare, normalize_search_text,
};

use super::super::library::title_case;
use super::commands::PaletteAction;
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

pub(super) fn find(
    client: &LibraryClient,
    library: &AppSnapshot,
    query: &str,
) -> (Vec<ResultRow>, Option<&'static str>) {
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
        return (rows, None);
    }
    let normalized = normalize_search_text(query);
    let tokens = normalized.split_whitespace().collect::<Vec<_>>();
    if tokens.is_empty() {
        return (Vec::new(), None);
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
    if remaining == 0 {
        return (rows, None);
    }
    match client.search(
        library,
        SearchRequest {
            query: query.to_owned(),
            limit: Some(CONTENT_LIMIT),
            ..Default::default()
        },
    ) {
        Ok(response) => {
            rows.extend(
                response
                    .results
                    .into_iter()
                    .filter_map(|result| {
                        let note = library.note_by_id(&result.note_id)?;
                        Some(ResultRow::note(note, &result.excerpt))
                    })
                    .take(remaining),
            );
            (rows, Some("Desktop index · lexical"))
        }
        Err(_) => {
            rows.extend(
                library
                    .fallback_search(query, remaining)
                    .into_iter()
                    .map(|note| ResultRow::note(note, &note.excerpt)),
            );
            (rows, Some("Library search · index unavailable"))
        }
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
