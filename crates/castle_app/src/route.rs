use castle_runtime::{AppSnapshot, is_library_section};
use chrono::NaiveDate;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

pub(crate) const MARKDOWN_HELP_ID: &str = "notes/castle_help";
pub(crate) const MARKDOWN_HELP_ROUTE: &str = "/note/notes/castle_help";

const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

pub(crate) fn calendar_event_path(day: NaiveDate, id: &str) -> String {
    let event = utf8_percent_encode(id, COMPONENT);
    format!("/calendar?date={day}&event={event}")
}

pub(crate) fn folder_path(section: &str, directory: &[String]) -> String {
    let path = std::iter::once(section)
        .chain(directory.iter().map(String::as_str))
        .map(|part| utf8_percent_encode(part, COMPONENT).to_string())
        .collect::<Vec<_>>()
        .join("/");
    format!("/browse/{path}")
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Route {
    Library {
        section: Option<String>,
        directory: Vec<String>,
    },
    /// The parent of all collections, separate from the Library home page.
    Collections,
    Note(String),
    Tasks,
    Code,
    Calendar {
        date: Option<NaiveDate>,
        event: Option<String>,
    },
    Canvas,
    RelationshipGraph,
    SheetLibrary(Vec<String>),
    Sheet(Vec<String>),
    NotFound,
}

impl Route {
    pub(crate) fn library_root() -> Self {
        Self::Library {
            section: None,
            directory: Vec::new(),
        }
    }

    /// Old folder links for record sources lead to the app that owns them.
    pub(crate) fn browse(section: &str, directory: Vec<String>) -> Self {
        match section {
            "tasks" => Self::Tasks,
            "people" => Self::RelationshipGraph,
            "events" => Self::Calendar {
                date: None,
                event: None,
            },
            "sheets" => Self::SheetLibrary(directory),
            _ if is_library_section(section) => Self::Library {
                section: Some(section.to_owned()),
                directory,
            },
            _ => Self::NotFound,
        }
    }

    pub(crate) fn from_library_path(path: &str, library: &AppSnapshot) -> Self {
        let route = Self::from_path(path, |path| {
            library
                .note_by_route(path)
                .or_else(|| {
                    let decoded = percent_decode_str(path).decode_utf8().ok()?;
                    library.note_by_route(&decoded)
                })
                .map(|note| note.id.clone())
        });
        if let Self::Library {
            section: Some(id), ..
        } = &route
            && library.section(id).is_none()
        {
            return Self::NotFound;
        }
        route
    }

    pub(crate) fn from_path(path: &str, note_id: impl FnOnce(&str) -> Option<String>) -> Self {
        let query = path
            .split('#')
            .next()
            .and_then(|path| path.split_once('?'))
            .map(|(_, query)| query);
        let path = path.split(['?', '#']).next().unwrap_or_default();
        let Some(relative) = path.strip_prefix('/').filter(|path| !path.starts_with('/')) else {
            return Self::NotFound;
        };
        let mut segments = relative.split('/').filter(|part| !part.is_empty());
        match (segments.next(), segments.next()) {
            (None | Some("library"), None) => Self::library_root(),
            (Some("browse"), None) => Self::Collections,
            (Some("browse"), Some(section)) => {
                Self::browse(&decode(section), segments.map(decode).collect())
            }
            (Some("note"), Some(_)) => {
                let path = path.trim_end_matches('/');
                note_id(path)
                    .or_else(|| {
                        (decode(path) == MARKDOWN_HELP_ROUTE).then(|| MARKDOWN_HELP_ID.to_owned())
                    })
                    .map_or(Self::NotFound, Self::Note)
            }
            (Some("code" | "agents"), None) => Self::Code,
            (Some("tasks"), None) => Self::Tasks,
            (Some("calendar"), None) => Self::Calendar {
                date: query
                    .and_then(|query| {
                        query
                            .split('&')
                            .find_map(|parameter| parameter.strip_prefix("date="))
                    })
                    .and_then(|date| NaiveDate::parse_from_str(&decode(date), "%Y-%m-%d").ok()),
                event: query
                    .and_then(|query| {
                        query
                            .split('&')
                            .find_map(|parameter| parameter.strip_prefix("event="))
                    })
                    .filter(|event| !event.is_empty())
                    .map(decode),
            },
            (Some("canvas"), None) => Self::Canvas,
            (Some("relationship-graph"), None) => Self::RelationshipGraph,
            // Older Castle links to the retired Insights page still open the library.
            (Some("knowledge-insights"), None) => Self::library_root(),
            (Some("sheets"), None) => Self::SheetLibrary(Vec::new()),
            (Some("sheet"), Some(file)) => {
                Self::Sheet(std::iter::once(file).chain(segments).map(decode).collect())
            }
            _ => Self::NotFound,
        }
    }

    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Library { .. } => "Library",
            Self::Collections => "Collections",
            Self::Note(_) => "Note",
            Self::Tasks => "Tasks",
            Self::Code => "Agents",
            Self::Calendar { .. } => "Calendar",
            Self::Canvas => "Canvas",
            Self::RelationshipGraph => "Relationship graph",
            Self::SheetLibrary(_) | Self::Sheet(_) => "Sheets",
            Self::NotFound => "Page not found",
        }
    }

    pub(crate) fn is_library(&self) -> bool {
        matches!(self, Self::Library { .. } | Self::Collections)
    }

    pub(crate) fn is_note(&self) -> bool {
        matches!(self, Self::Note(_))
    }

    pub(crate) fn is_tasks(&self) -> bool {
        matches!(self, Self::Tasks)
    }
}

fn decode(segment: &str) -> String {
    percent_decode_str(segment)
        .decode_utf8()
        .map_or_else(|_| segment.to_owned(), |value| value.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_event_links_preserve_the_day_and_event_id() {
        let day = NaiveDate::from_ymd_opt(2027, 1, 4).unwrap();
        let id = "event_śniadanie";
        let path = calendar_event_path(day, id);
        assert!(path.is_ascii());
        assert_eq!(
            Route::from_path(&path, |_| None),
            Route::Calendar {
                date: Some(day),
                event: Some(id.into()),
            }
        );
    }

    #[test]
    fn resolves_main_routes_and_legacy_aliases() {
        let route = |path| Route::from_path(path, |_| None);
        for path in ["/", "/library"] {
            assert_eq!(route(path), Route::library_root());
        }
        assert_eq!(route("/browse"), Route::Collections);
        assert_eq!(route("/code"), Route::Code);
        assert_eq!(route("/agents"), Route::Code);
        assert_eq!(route("/agents-chat"), Route::NotFound);
        assert_eq!(route("/sheets"), Route::SheetLibrary(Vec::new()));
        assert_eq!(
            route("/browse/notes/My%20folder/caf%C3%A9/?view=list"),
            Route::Library {
                section: Some("notes".into()),
                directory: vec!["My folder".into(), "café".into()],
            }
        );
        assert_eq!(route("/relationship-graph"), Route::RelationshipGraph);
        assert_eq!(route("/knowledge-insights"), Route::library_root());
        assert_eq!(
            route("/calendar?date=2026-12-01&event=calendar%20event#week"),
            Route::Calendar {
                date: NaiveDate::from_ymd_opt(2026, 12, 1),
                event: Some("calendar event".into()),
            }
        );
        assert_eq!(
            route("/calendar?date=invalid"),
            Route::Calendar {
                date: None,
                event: None
            }
        );
        assert_eq!(
            folder_path("notes", &["My folder".into(), "café".into()]),
            "/browse/notes/My%20folder/caf%C3%A9"
        );
        assert_eq!(route("/task"), Route::NotFound);
        assert_eq!(route("//example.org"), Route::NotFound);
        assert_eq!(
            route("/note/notes/castle_help/#links"),
            Route::Note(MARKDOWN_HELP_ID.into())
        );
        assert_eq!(
            Route::from_path(MARKDOWN_HELP_ROUTE, |_| Some("library-override".into())),
            Route::Note("library-override".into())
        );
        assert_eq!(
            Route::from_path("/note/My%20note/#heading", |path| {
                assert_eq!(path, "/note/My%20note");
                Some("note-id".into())
            }),
            Route::Note("note-id".into())
        );
    }

    #[test]
    fn record_folders_open_their_apps_and_removed_sections_do_not_open() {
        let route = |path| Route::from_path(path, |_| None);
        assert_eq!(route("/browse/tasks"), Route::Tasks);
        assert_eq!(route("/browse/%74asks/archive"), Route::Tasks);
        assert_eq!(route("/browse/people"), Route::RelationshipGraph);
        assert_eq!(route("/browse/events/2026"), route("/calendar"));
        assert_eq!(route("/shortcuts"), Route::NotFound);
        assert_eq!(route("/browse/shortcuts"), Route::NotFound);
        assert_eq!(
            route("/browse/notes/tasks"),
            Route::Library {
                section: Some("notes".into()),
                directory: vec!["tasks".into()],
            }
        );
    }
}
