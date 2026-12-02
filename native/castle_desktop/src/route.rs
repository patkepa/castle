use castle_runtime::AppSnapshot;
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
    Home,
    Library {
        section: Option<String>,
        directory: Vec<String>,
    },
    Note(String),
    Tasks,
    AgentsChat,
    Calendar {
        date: Option<NaiveDate>,
        event: Option<String>,
    },
    Canvas,
    Projects,
    RelationshipGraph,
    KnowledgeInsights,
    SheetLibrary(Vec<String>),
    Sheet(Vec<String>),
    NotFound,
}

impl Route {
    pub(crate) fn from_library_path(path: &str, library: &AppSnapshot) -> Self {
        Self::from_path(path, |path| {
            library
                .note_by_route(path)
                .or_else(|| {
                    let decoded = percent_decode_str(path).decode_utf8().ok()?;
                    library.note_by_route(&decoded)
                })
                .map(|note| note.id.clone())
        })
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
            (None | Some("shortcuts"), None) => Self::Home,
            (Some("library"), None) => Self::Library {
                section: None,
                directory: Vec::new(),
            },
            (Some("browse"), Some("sheets")) => Self::SheetLibrary(segments.map(decode).collect()),
            (Some("browse"), Some(section)) => Self::Library {
                section: Some(decode(section)),
                directory: segments.map(decode).collect(),
            },
            (Some("note"), Some(_)) => {
                let path = path.trim_end_matches('/');
                note_id(path)
                    .or_else(|| {
                        (decode(path) == MARKDOWN_HELP_ROUTE).then(|| MARKDOWN_HELP_ID.to_owned())
                    })
                    .map_or(Self::NotFound, Self::Note)
            }
            (Some("agents-chat"), None) => Self::AgentsChat,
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
            (Some("projects"), None) => Self::Projects,
            (Some("relationship-graph"), None) => Self::RelationshipGraph,
            (Some("knowledge-insights"), None) => Self::KnowledgeInsights,
            (Some("sheets"), None) => Self::SheetLibrary(Vec::new()),
            (Some("sheet"), Some(file)) => {
                Self::Sheet(std::iter::once(file).chain(segments).map(decode).collect())
            }
            _ => Self::NotFound,
        }
    }

    pub(crate) fn nav_key(&self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Library {
                section: Some(section),
                ..
            } if section == "stash" => "stash",
            Self::Library { .. } | Self::Note(_) => "library",
            Self::Tasks => "tasks",
            Self::AgentsChat => "agents-chat",
            Self::Calendar { .. } => "calendar",
            Self::Canvas => "canvas",
            Self::Projects => "projects",
            Self::RelationshipGraph => "people",
            Self::KnowledgeInsights => "knowledge-insights",
            Self::SheetLibrary(_) | Self::Sheet(_) => "sheets",
            Self::NotFound => "",
        }
    }

    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Library { .. } => "Library",
            Self::Note(_) => "Note",
            Self::Tasks => "Tasks",
            Self::AgentsChat => "Agents Chat",
            Self::Calendar { .. } => "Calendar",
            Self::Canvas => "Canvas",
            Self::Projects => "Projects",
            Self::RelationshipGraph => "Relationship graph",
            Self::KnowledgeInsights => "Knowledge Insights",
            Self::SheetLibrary(_) | Self::Sheet(_) => "Sheets",
            Self::NotFound => "Page not found",
        }
    }

    pub(crate) fn is_library(&self) -> bool {
        matches!(self, Self::Library { .. })
    }

    pub(crate) fn is_stash(&self) -> bool {
        matches!(self, Self::Library { section: Some(section), .. } if section == "stash")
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
    fn resolves_main_routes_and_legacy_aliases() {
        let route = |path| Route::from_path(path, |_| None);
        assert_eq!(route("/shortcuts"), Route::Home);
        assert_eq!(route("/sheets"), Route::SheetLibrary(Vec::new()));
        assert_eq!(
            route("/browse/notes/My%20folder/caf%C3%A9/?view=list"),
            Route::Library {
                section: Some("notes".into()),
                directory: vec!["My folder".into(), "café".into()],
            }
        );
        assert_eq!(route("/relationship-graph"), Route::RelationshipGraph);
        assert_eq!(route("/knowledge-insights"), Route::KnowledgeInsights);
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
}
