//! What the iPhone Search tab finds: the people, tasks, events, notes and
//! folders that match a query, each kind ranked on its own.

use std::{cmp::Reverse, ops::Range, path::PathBuf};

use castle_runtime::{
    AppSnapshot, CalendarEvent, CatalogNote, LibraryClient, SearchRequest, Task, TaskStatus,
    locale_compare, normalize_search_text,
};
use chrono::{Datelike, Local, NaiveDate};

use crate::{
    route::{Route, folder_path},
    ui::library::title_case,
};

/// The most of one kind a search keeps.
const KIND_LIMIT: usize = 50;
/// How many recently edited notes an empty search suggests.
const RECENT_NOTES: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::ui) enum Kind {
    People,
    Tasks,
    Events,
    Notes,
    Folders,
}

impl Kind {
    /// Every kind, in the order results list them.
    pub(super) const ALL: [Self; 5] = [
        Self::People,
        Self::Tasks,
        Self::Events,
        Self::Notes,
        Self::Folders,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::People => "People",
            Self::Tasks => "Tasks",
            Self::Events => "Events",
            Self::Notes => "Notes",
            Self::Folders => "Folders",
        }
    }

    pub(super) fn icon(self) -> &'static str {
        match self {
            Self::People => "person",
            Self::Tasks => "tick-circle",
            Self::Events => "calendar",
            Self::Notes => "document",
            Self::Folders => "folder-close",
        }
    }
}

/// Where choosing a result leads.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::ui) enum Target {
    Route(Route),
    /// A task, opened over the task list.
    Task(String),
    /// A person's note, opened as a profile in People.
    Person(String),
}

#[derive(Clone, Debug)]
pub(in crate::ui) struct Hit {
    pub(super) kind: Kind,
    pub(super) title: String,
    /// Byte ranges of `title` that match the query, in order.
    pub(super) marks: Vec<Range<usize>>,
    pub(super) detail: String,
    pub(super) avatar: Option<PathBuf>,
    /// A finished task, drawn struck through.
    pub(super) done: bool,
    pub(super) target: Target,
}

#[derive(Default)]
pub(in crate::ui) struct Found {
    /// Grouped by kind, in [`Kind::ALL`] order.
    pub(super) hits: Vec<Hit>,
}

impl Found {
    pub(super) fn of(&self, kind: Kind) -> impl Iterator<Item = &Hit> {
        self.hits.iter().filter(move |hit| hit.kind == kind)
    }

    pub(super) fn count(&self, kind: Kind) -> usize {
        self.of(kind).count()
    }
}

/// A query split into the words every match must contain.
struct Query<'a> {
    whole: &'a str,
    tokens: Vec<&'a str>,
}

impl Query<'_> {
    /// How well `title`, or failing that `rest`, matches; `None` when the
    /// two together do not hold every word.
    fn score(&self, title: &str, rest: &[&str]) -> Option<usize> {
        let title = normalize_search_text(title);
        let holds = |value: &str| self.tokens.iter().all(|token| value.contains(token));
        if title == self.whole {
            return Some(1000);
        }
        if title.starts_with(self.whole) {
            return Some(800);
        }
        if title
            .split_whitespace()
            .any(|word| word.starts_with(self.tokens[0]))
            && holds(&title)
        {
            return Some(700);
        }
        if holds(&title) {
            return Some(600);
        }
        let everything = normalize_search_text(&format!("{title} {}", rest.join(" ")));
        holds(&everything).then_some(300)
    }
}

/// Searches `library` for `query`, using the library's index when
/// `client` can reach it and the snapshot's own search otherwise.
pub(in crate::ui) fn find(
    client: Option<&LibraryClient>,
    library: &AppSnapshot,
    query: &str,
) -> Found {
    let whole = normalize_search_text(query.trim());
    let tokens = whole.split_whitespace().collect::<Vec<_>>();
    if tokens.is_empty() {
        return Found::default();
    }
    let query = Query {
        whole: &whole,
        tokens,
    };
    let today = Local::now().date_naive();
    let mut hits = people(library, &query);
    hits.extend(tasks(library, &query, today));
    hits.extend(events(library, &query, today));
    hits.extend(notes(client, library, &query));
    hits.extend(folders(library, &query));
    Found { hits }
}

/// The notes edited most recently, suggested before anything is typed.
pub(in crate::ui) fn recent(library: &AppSnapshot) -> Vec<Hit> {
    let mut notes = library
        .notes
        .iter()
        .filter(|note| !is_record(library, note))
        .collect::<Vec<_>>();
    notes.sort_by(|left, right| right.modified_at.cmp(&left.modified_at));
    notes
        .into_iter()
        .take(RECENT_NOTES)
        .map(|note| note_hit(note, Vec::new(), String::new()))
        .collect()
}

fn people(library: &AppSnapshot, query: &Query) -> Vec<Hit> {
    let mut found = library
        .notes
        .iter()
        .filter(|note| note.section == "people")
        .filter_map(|note| {
            let role = note
                .sidebar
                .as_ref()
                .map_or("", |sidebar| sidebar.title.as_str());
            let mut rest = vec![role];
            rest.extend(note.aliases.iter().map(String::as_str));
            rest.extend(note.tags.iter().map(String::as_str));
            let score = query.score(&note.title, &rest)?;
            let avatar = [
                note.avatar_url.as_str(),
                note.sidebar
                    .as_ref()
                    .map_or("", |sidebar| sidebar.avatar_url.as_str()),
            ]
            .into_iter()
            .filter(|url| !url.is_empty())
            .find_map(|url| library.asset_path(url));
            Some((
                score,
                Hit {
                    kind: Kind::People,
                    marks: marks(&note.title, &query.tokens),
                    title: note.title.clone(),
                    detail: role.to_owned(),
                    avatar,
                    done: false,
                    target: Target::Person(note.id.clone()),
                },
            ))
        })
        .collect::<Vec<_>>();
    found.sort_by(|(left_score, left), (right_score, right)| {
        right_score
            .cmp(left_score)
            .then_with(|| locale_compare(&left.title, &right.title))
    });
    found
        .into_iter()
        .take(KIND_LIMIT)
        .map(|(_, hit)| hit)
        .collect()
}

fn tasks(library: &AppSnapshot, query: &Query, today: NaiveDate) -> Vec<Hit> {
    let mut found = library
        .tasks
        .iter()
        .filter_map(|task| {
            let mut rest = vec![task.description.as_str()];
            rest.extend(task.tags.iter().map(String::as_str));
            rest.extend(task.people.iter().map(|person| person.name.as_str()));
            rest.extend(task.subtasks.iter().map(|subtask| subtask.title.as_str()));
            let score = query.score(&task.title, &rest)?;
            Some((score, task))
        })
        .collect::<Vec<_>>();
    // Open tasks first, the best matches among them, the soonest due first.
    found.sort_by(|(left_score, left), (right_score, right)| {
        (left.status == TaskStatus::Done)
            .cmp(&(right.status == TaskStatus::Done))
            .then_with(|| right_score.cmp(left_score))
            .then_with(|| due_key(left).cmp(&due_key(right)))
    });
    found
        .into_iter()
        .take(KIND_LIMIT)
        .map(|(_, task)| Hit {
            kind: Kind::Tasks,
            marks: marks(&task.title, &query.tokens),
            title: task.title.clone(),
            detail: task_detail(task, today),
            avatar: None,
            done: task.status == TaskStatus::Done,
            target: Target::Task(task.id.clone()),
        })
        .collect()
}

/// Sorts undated tasks after dated ones.
fn due_key(task: &Task) -> (bool, &str) {
    (task.target_date.is_empty(), task.target_date.as_str())
}

fn task_detail(task: &Task, today: NaiveDate) -> String {
    let status = match task.status {
        TaskStatus::Todo => None,
        TaskStatus::InProgress => Some("In progress"),
        TaskStatus::Blocked => Some("Blocked"),
        TaskStatus::Done => Some("Done"),
    };
    let due = parse_date(&task.target_date).map(|date| {
        let day = day_label(date, today);
        if task.target_time.is_empty() {
            format!("Due {day}")
        } else {
            format!("Due {day}, {}", task.target_time)
        }
    });
    [status.map(str::to_owned), due]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

fn events(library: &AppSnapshot, query: &Query, today: NaiveDate) -> Vec<Hit> {
    let mut found = library
        .calendar_events
        .iter()
        .filter_map(|event| {
            let mut rest = vec![event.description.as_str()];
            rest.extend(event.people.iter().map(|person| person.name.as_str()));
            let score = query.score(&event.title, &rest)?;
            Some((score, parse_date(&event.date), event))
        })
        .collect::<Vec<_>>();
    // The best matches, then upcoming events soonest first, then past ones
    // latest first.
    found.sort_by_key(|(score, date, _)| {
        let upcoming = date.is_some_and(|date| date >= today);
        let distance = date.map_or(i64::MAX, |date| (date - today).num_days().abs());
        (Reverse(*score), !upcoming, distance)
    });
    found
        .into_iter()
        .take(KIND_LIMIT)
        .map(|(_, date, event)| Hit {
            kind: Kind::Events,
            marks: marks(&event.title, &query.tokens),
            title: event.title.clone(),
            detail: event_detail(event, date, today),
            avatar: None,
            done: false,
            target: Target::Route(Route::Calendar {
                date,
                event: Some(event.id.clone()),
            }),
        })
        .collect()
}

fn event_detail(event: &CalendarEvent, date: Option<NaiveDate>, today: NaiveDate) -> String {
    let day = date.map(|date| day_label(date, today));
    let time = (!event.start_time.is_empty()).then(|| match &event.end_time {
        Some(end) if !end.is_empty() => format!("{}–{end}", event.start_time),
        _ => event.start_time.clone(),
    });
    [day, time]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ")
}

fn notes(client: Option<&LibraryClient>, library: &AppSnapshot, query: &Query) -> Vec<Hit> {
    let text = query.whole;
    // Ask for more than are kept: people, tasks and events are notes too,
    // and they are listed under their own kinds.
    let wanted = KIND_LIMIT * 2;
    let indexed = client.and_then(|client| {
        let response = client
            .search(
                library,
                SearchRequest {
                    query: text.to_owned(),
                    limit: Some(wanted),
                    ..Default::default()
                },
            )
            .ok()?;
        Some(
            response
                .results
                .iter()
                .filter_map(|result| {
                    let note = library.note_by_id(&result.note_id)?;
                    Some((note, result.excerpt.clone()))
                })
                .collect::<Vec<_>>(),
        )
    });
    let matched = indexed.unwrap_or_else(|| {
        library
            .fallback_search(text, wanted)
            .into_iter()
            .map(|note| (note, note.excerpt.clone()))
            .collect()
    });
    matched
        .into_iter()
        .filter(|(note, _)| !is_record(library, note))
        .take(KIND_LIMIT)
        .map(|(note, excerpt)| note_hit(note, marks(&note.title, &query.tokens), excerpt))
        .collect()
}

/// Whether `note` is a person, task or event, which search lists by kind.
fn is_record(library: &AppSnapshot, note: &CatalogNote) -> bool {
    note.section == "people"
        || library.tasks.iter().any(|task| task.note_id == note.id)
        || library
            .calendar_events
            .iter()
            .any(|event| event.note_id == note.id)
}

fn note_hit(note: &CatalogNote, marks: Vec<Range<usize>>, excerpt: String) -> Hit {
    let excerpt = excerpt.split_whitespace().collect::<Vec<_>>().join(" ");
    let place = note_place(note);
    Hit {
        kind: Kind::Notes,
        title: note.title.clone(),
        marks,
        detail: if excerpt.is_empty() {
            place
        } else {
            format!("{place} · {excerpt}")
        },
        avatar: None,
        done: false,
        target: Target::Route(Route::Note(note.id.clone())),
    }
}

/// The note's section and folder, such as "Projects / Castle".
fn note_place(note: &CatalogNote) -> String {
    let mut parts = vec![note.section_label.clone()];
    let path = note.relative_path.replace('\\', "/");
    let mut folders = path
        .split('/')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    folders.pop();
    if folders.first() == Some(&note.section.as_str()) {
        folders.remove(0);
    }
    parts.extend(folders.into_iter().map(title_case));
    parts.join(" / ")
}

fn folders(library: &AppSnapshot, query: &Query) -> Vec<Hit> {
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
        .filter(|folder| folder.note_count > 0)
        .filter_map(|folder| {
            let label = library.section(&folder.section_id)?.label.as_str();
            Some((
                folder.section_id.as_str(),
                label,
                folder.directory.as_slice(),
                folder.note_count,
            ))
        });
    let mut found = sections
        .chain(folders)
        .filter_map(|(section, section_label, directory, count)| {
            let label = directory
                .last()
                .map_or_else(|| section_label.to_owned(), |segment| title_case(segment));
            let trail = std::iter::once(section_label.to_owned())
                .chain(directory.iter().map(|segment| title_case(segment)))
                .collect::<Vec<_>>();
            let parent = trail[..trail.len() - 1].join(" / ");
            let score = query.score(&label, &[&parent])?;
            let notes = if count == 1 { "note" } else { "notes" };
            Some((
                score,
                directory.len(),
                Hit {
                    kind: Kind::Folders,
                    marks: marks(&label, &query.tokens),
                    title: label,
                    detail: if parent.is_empty() {
                        format!("{count} {notes}")
                    } else {
                        format!("{parent} · {count} {notes}")
                    },
                    avatar: None,
                    done: false,
                    target: Target::Route(Route::from_path(
                        &folder_path(section, directory),
                        |_| None,
                    )),
                },
            ))
        })
        .collect::<Vec<_>>();
    found.sort_by(
        |(left_score, left_depth, left), (right_score, right_depth, right)| {
            right_score
                .cmp(left_score)
                .then_with(|| left_depth.cmp(right_depth))
                .then_with(|| locale_compare(&left.title, &right.title))
        },
    );
    found
        .into_iter()
        .take(KIND_LIMIT)
        .map(|(_, _, hit)| hit)
        .collect()
}

/// The byte ranges of `text` that spell one of `tokens`, matched the way
/// search matches: ignoring case and accents. Ranges are sorted and merged.
pub(super) fn marks(text: &str, tokens: &[&str]) -> Vec<Range<usize>> {
    // The normalized text, and for each of its bytes the original character.
    let mut normalized = String::new();
    let mut origin = Vec::new();
    for (start, character) in text.char_indices() {
        let end = start + character.len_utf8();
        let folded = normalize_search_text(&text[start..end]);
        origin.extend(std::iter::repeat_n(start..end, folded.len()));
        normalized.push_str(&folded);
    }
    let mut ranges = tokens
        .iter()
        .filter(|token| !token.is_empty())
        .flat_map(|token| {
            normalized
                .match_indices(token)
                .map(|(at, _)| origin[at].start..origin[at + token.len() - 1].end)
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    ranges.sort_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

fn parse_date(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value.get(..10)?, "%Y-%m-%d").ok()
}

/// "Today", "Tomorrow", "Yesterday", a weekday within the coming week, or
/// a short date, with the year only when it is not this one.
fn day_label(date: NaiveDate, today: NaiveDate) -> String {
    match (date - today).num_days() {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        2..=6 => date.format("%A").to_string(),
        _ if date.year() == today.year() => date.format("%-d %b").to_string(),
        _ => date.format("%-d %b %Y").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query<'a>(whole: &'a str) -> Query<'a> {
        Query {
            whole,
            tokens: whole.split_whitespace().collect(),
        }
    }

    #[test]
    fn titles_rank_above_matches_found_only_in_the_rest() {
        let query = query("plan");
        assert_eq!(query.score("Plan", &[]), Some(1000));
        assert_eq!(query.score("Planning week", &[]), Some(800));
        assert_eq!(query.score("Trip plan", &[]), Some(700));
        assert_eq!(query.score("Meeting", &["the plan"]), Some(300));
        assert_eq!(query.score("Meeting", &["notes"]), None);
    }

    #[test]
    fn every_word_must_match_somewhere() {
        let query = query("trip berlin");
        assert!(query.score("Trip", &["to Berlin"]).is_some());
        assert!(query.score("Trip", &["to Paris"]).is_none());
    }

    #[test]
    fn marks_ignore_case_and_accents_and_merge_overlaps() {
        assert_eq!(marks("Żółw and Zolw", &["zolw"]), vec![0..7, 12..16]);
        assert_eq!(marks("Weekly Review", &["week", "eekly"]), vec![0..6]);
        assert_eq!(marks("Plan", &["x"]), Vec::<Range<usize>>::new());
    }

    #[test]
    fn days_read_relative_to_today() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        let day = |offset: i64| day_label(today + chrono::TimeDelta::days(offset), today);
        assert_eq!(day(0), "Today");
        assert_eq!(day(1), "Tomorrow");
        assert_eq!(day(-1), "Yesterday");
        assert_eq!(day(2), "Saturday");
        assert_eq!(day(10), "13 Dec");
        assert_eq!(day(40), "12 Jan 2027");
    }
}
