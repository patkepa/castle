use crate::route::Route;
use crate::ui::route_history::RouteHistory;
use gpui::UniformListScrollHandle;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::ui) enum PhoneTab {
    Todo,
    Calendar,
    Documents,
    Chat,
    People,
}

impl PhoneTab {
    pub(super) const ALL: [Self; 5] = [
        Self::Todo,
        Self::Calendar,
        Self::Documents,
        Self::Chat,
        Self::People,
    ];

    pub(in crate::ui) fn for_route(route: &Route) -> Self {
        match route {
            Route::Tasks => Self::Todo,
            Route::Calendar { .. } => Self::Calendar,
            Route::AgentsChat => Self::Chat,
            Route::RelationshipGraph => Self::People,
            Route::Home
            | Route::Library { .. }
            | Route::Note(_)
            | Route::Canvas
            | Route::KnowledgeInsights
            | Route::SheetLibrary(_)
            | Route::Sheet(_)
            | Route::NotFound => Self::Documents,
        }
    }

    pub(in crate::ui) fn label(self) -> &'static str {
        match self {
            Self::Todo => "Todo",
            Self::Calendar => "Calendar",
            Self::Documents => "Documents",
            Self::Chat => "Agents Chat",
            Self::People => "People",
        }
    }

    pub(in crate::ui) fn icon(self) -> &'static str {
        match self {
            Self::Todo => "tick-circle",
            Self::Calendar => "calendar",
            Self::Documents => "document",
            Self::Chat => "chat",
            Self::People => "people",
        }
    }

    pub(super) fn index(self) -> usize {
        Self::ALL.iter().position(|tab| *tab == self).unwrap_or(0)
    }
}

pub(in crate::ui) struct PhoneNavigation {
    pub(in crate::ui) active: PhoneTab,
    pub(in crate::ui) chat_origin: PhoneTab,
    todo: RouteHistory,
    calendar: RouteHistory,
    documents: RouteHistory,
    chat: RouteHistory,
    people: RouteHistory,
    pub(in crate::ui) folders: HashMap<Route, UniformListScrollHandle>,
}

impl Default for PhoneNavigation {
    fn default() -> Self {
        Self {
            active: PhoneTab::Todo,
            chat_origin: PhoneTab::Todo,
            todo: RouteHistory::new(Route::Tasks),
            calendar: RouteHistory::new(Route::Calendar {
                date: None,
                event: None,
            }),
            documents: RouteHistory::new(Route::Library {
                section: None,
                directory: Vec::new(),
            }),
            chat: RouteHistory::new(Route::AgentsChat),
            people: RouteHistory::new(Route::RelationshipGraph),
            folders: HashMap::new(),
        }
    }
}

impl PhoneNavigation {
    pub(in crate::ui) fn history(&self, tab: PhoneTab) -> &RouteHistory {
        match tab {
            PhoneTab::Todo => &self.todo,
            PhoneTab::Calendar => &self.calendar,
            PhoneTab::Documents => &self.documents,
            PhoneTab::Chat => &self.chat,
            PhoneTab::People => &self.people,
        }
    }

    pub(in crate::ui) fn active_history_mut(&mut self) -> &mut RouteHistory {
        match self.active {
            PhoneTab::Todo => &mut self.todo,
            PhoneTab::Calendar => &mut self.calendar,
            PhoneTab::Documents => &mut self.documents,
            PhoneTab::Chat => &mut self.chat,
            PhoneTab::People => &mut self.people,
        }
    }

    pub(super) fn select(&mut self, tab: PhoneTab) -> Route {
        if tab == PhoneTab::Chat && self.active != PhoneTab::Chat {
            self.chat_origin = self.active;
        }
        self.active = tab;
        self.history(tab).current().route.clone()
    }
}
