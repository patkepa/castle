use crate::route::Route;
use crate::ui::route_history::RouteHistory;
use gpui::{Pixels, Point, UniformListScrollHandle};
use std::cell::RefCell;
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
    /// How far an interactive back swipe has dragged the screen, from 0 to 1.
    pub(super) back_progress: Option<f32>,
    /// A finger pressing or sliding along the tab bar.
    pub(super) scrub: Option<TabScrub>,
    /// Which screen was drawn last, to animate the move to the next one.
    pub(super) screen: RefCell<ScreenMemo>,
}

/// A touch held on the tab bar. Sliding it switches tabs as the finger
/// passes over them; lifting it without sliding is a tap.
#[derive(Clone, Copy)]
pub(super) struct TabScrub {
    pub(super) start: Point<Pixels>,
    /// The finger's position across the bar, from 0 to 1, once it slides.
    pub(super) sliding: Option<f32>,
}

/// The screen a tab shows: the tab, and how many screens are pushed above
/// its root.
pub(super) type ScreenKey = (PhoneTab, usize);

/// How the next screen should arrive.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Arrival {
    /// Appear in place, as when a double tap returns to a tab's root.
    Snap,
    /// Spring to rest from this horizontal offset, as a fraction of the width.
    From(f32),
}

#[derive(Default)]
pub(super) struct ScreenMemo {
    key: Option<ScreenKey>,
    serial: u64,
    from: f32,
    pending: Option<Arrival>,
}

/// Where a pushed screen starts: off the trailing edge.
pub(super) const PUSH_FROM: f32 = 1.;
/// Where a revealed screen starts: tucked partly under the leading edge.
pub(super) const POP_FROM: f32 = -0.3;

impl ScreenMemo {
    /// Asks the next screen change to arrive this way instead of by depth.
    pub(super) fn arrive(&mut self, arrival: Arrival) {
        self.pending = Some(arrival);
    }

    /// Records the screen being drawn and returns the animation to draw it
    /// with: a serial that restarts the spring, and the offset it starts at.
    pub(super) fn advance(&mut self, key: ScreenKey) -> (u64, f32) {
        let previous = self.key.replace(key);
        let arrival = self.pending.take().or_else(|| {
            let (tab, depth) = previous?;
            (tab == key.0 && depth != key.1).then_some(Arrival::From(if key.1 > depth {
                PUSH_FROM
            } else {
                POP_FROM
            }))
        });
        if let Some(Arrival::From(from)) = arrival {
            self.serial += 1;
            self.from = from;
        }
        (self.serial, self.from)
    }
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
            back_progress: None,
            scrub: None,
            screen: RefCell::default(),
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
        if tab != self.active {
            self.back_progress = None;
        }
        self.active = tab;
        self.history(tab).current().route.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pushing_and_popping_a_screen_slides_it_from_opposite_sides() {
        let mut memo = ScreenMemo::default();
        assert_eq!(memo.advance((PhoneTab::People, 0)), (0, 0.));
        assert_eq!(memo.advance((PhoneTab::People, 1)), (1, PUSH_FROM));
        assert_eq!(memo.advance((PhoneTab::People, 1)), (1, PUSH_FROM));
        assert_eq!(memo.advance((PhoneTab::People, 0)), (2, POP_FROM));
    }

    #[test]
    fn switching_tabs_and_snapping_to_the_root_do_not_slide() {
        let mut memo = ScreenMemo::default();
        memo.advance((PhoneTab::Todo, 1));
        assert_eq!(memo.advance((PhoneTab::People, 0)).0, 0);
        memo.advance((PhoneTab::People, 2));
        memo.arrive(Arrival::Snap);
        assert_eq!(memo.advance((PhoneTab::People, 0)).0, 1);
    }

    #[test]
    fn a_cancelled_back_swipe_springs_back_from_where_it_was_released() {
        let mut memo = ScreenMemo::default();
        memo.advance((PhoneTab::Documents, 1));
        memo.arrive(Arrival::From(0.4));
        assert_eq!(memo.advance((PhoneTab::Documents, 1)), (1, 0.4));
    }
}
