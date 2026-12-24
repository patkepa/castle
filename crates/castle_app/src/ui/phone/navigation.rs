use crate::route::Route;
use crate::ui::route_history::RouteHistory;
use gpui::{Pixels, Point, UniformListScrollHandle};
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::ui) enum PhoneTab {
    Todo,
    Calendar,
    Documents,
    Chat,
    Agents,
    People,
    Canvas,
    Search,
    Settings,
}

impl PhoneTab {
    /// Every tab, in the order a fresh install shows them.
    pub(super) const ALL: [Self; 9] = [
        Self::Todo,
        Self::Calendar,
        Self::Documents,
        Self::People,
        Self::Chat,
        Self::Agents,
        Self::Canvas,
        Self::Search,
        Self::Settings,
    ];

    pub(in crate::ui) fn for_route(route: &Route) -> Self {
        match route {
            Route::Tasks => Self::Todo,
            Route::Calendar { .. } => Self::Calendar,
            Route::AgentsChat => Self::Chat,
            Route::Agents => Self::Agents,
            Route::RelationshipGraph => Self::People,
            Route::Canvas => Self::Canvas,
            Route::Library { .. }
            | Route::Note(_)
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
            Self::Chat => "Castle chat",
            Self::Agents => "Agents",
            Self::People => "People",
            Self::Canvas => "Canvas",
            Self::Search => "Search",
            Self::Settings => "Settings",
        }
    }

    /// The tab's name in the saved tab order.
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Calendar => "calendar",
            Self::Documents => "documents",
            Self::Chat => "chat",
            Self::Agents => "agents",
            Self::People => "people",
            Self::Canvas => "canvas",
            Self::Search => "search",
            Self::Settings => "settings",
        }
    }

    pub(in crate::ui) fn icon(self) -> &'static str {
        match self {
            Self::Todo => "tick-circle",
            Self::Calendar => "calendar",
            Self::Documents => "document",
            Self::Chat => "chat",
            Self::People => "people",
            Self::Agents => "diagram-tree",
            Self::Canvas => "grid-view",
            Self::Search => "search",
            Self::Settings => "cog",
        }
    }

    /// A stable number for the tab, whatever its place in the bar.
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
    agents: RouteHistory,
    people: RouteHistory,
    canvas: RouteHistory,
    /// Search has no screens of its own: its results open in other tabs.
    search: RouteHistory,
    /// Settings has no screens of its own either: its links open other tabs.
    settings: RouteHistory,
    /// Every tab in the user's order. The first [`BAR_TABS`] sit in the bar;
    /// the rest wait behind its "More" button.
    pub(in crate::ui) order: TabOrder,
    /// The "More" menu, while it is open.
    pub(super) more: Option<MoreMenu>,
    pub(in crate::ui) folders: HashMap<Route, UniformListScrollHandle>,
    /// How far an interactive back swipe has dragged the screen, from 0 to 1.
    pub(super) back_progress: Option<f32>,
    pub(super) back_sample: Option<(Instant, f32)>,
    pub(super) back_velocity: f32,
    /// A screen sliding off the trailing edge before its tab goes back.
    pub(super) popping: Option<Pop>,
    /// A finger pressing or sliding along the tab bar.
    pub(super) scrub: Option<TabScrub>,
    /// Which screen was drawn last, to animate the move to the next one.
    pub(super) screen: RefCell<ScreenMemo>,
}

/// How many tabs the bar shows before its "More" button.
pub(super) const BAR_TABS: usize = 4;

pub(in crate::ui) type TabOrder = [PhoneTab; PhoneTab::ALL.len()];

/// A place in the tab bar: one of the leading tabs, or "More".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Slot {
    Tab(PhoneTab),
    More,
}

impl Slot {
    /// How many places the bar has.
    pub(super) const COUNT: usize = BAR_TABS + 1;

    pub(super) fn at(order: &TabOrder, index: usize) -> Self {
        if index < BAR_TABS {
            Self::Tab(order[index])
        } else {
            Self::More
        }
    }

    /// Where `tab` sits in the bar; a tab past the bar sits under "More".
    pub(super) fn index_of(order: &TabOrder, tab: PhoneTab) -> usize {
        order
            .iter()
            .position(|item| *item == tab)
            .unwrap_or(0)
            .min(BAR_TABS)
    }
}

/// The menu that lists the tabs past the bar, and rearranges every tab.
#[derive(Clone, Copy, Default)]
pub(super) struct MoreMenu {
    pub(super) editing: bool,
    /// Opened from the top bar's menu orb, so it drops from the top and
    /// lists every tab, rather than rising from the tab bar's "More".
    pub(super) from_top: bool,
    /// A row a finger is carrying while the tabs are being rearranged.
    pub(super) drag: Option<RowDrag>,
}

#[derive(Clone, Copy)]
pub(super) struct RowDrag {
    pub(super) tab: PhoneTab,
    /// How far below the row's top the finger landed.
    pub(super) grab: f32,
    /// The finger's height within the list.
    pub(super) y: f32,
}

/// Moves `tab` to `index`, sliding the tabs between them one place over.
pub(super) fn move_tab(order: &mut TabOrder, tab: PhoneTab, index: usize) -> bool {
    let Some(from) = order.iter().position(|item| *item == tab) else {
        return false;
    };
    let to = index.min(order.len() - 1);
    if from < to {
        order[from..=to].rotate_left(1);
    } else if to < from {
        order[to..=from].rotate_right(1);
    }
    from != to
}

/// Reads a saved tab order, one tab name per line. Names it does not know
/// are skipped, and tabs it does not name follow in their usual order.
pub(super) fn parse_order(source: &str) -> TabOrder {
    let mut tabs: Vec<PhoneTab> = Vec::with_capacity(PhoneTab::ALL.len());
    for name in source.lines().map(str::trim) {
        if let Some(tab) = PhoneTab::ALL.into_iter().find(|tab| tab.key() == name)
            && !tabs.contains(&tab)
        {
            tabs.push(tab);
        }
    }
    for tab in PhoneTab::ALL {
        if !tabs.contains(&tab) {
            tabs.push(tab);
        }
    }
    let mut order = PhoneTab::ALL;
    order.copy_from_slice(&tabs);
    order
}

pub(super) fn format_order(order: &TabOrder) -> String {
    order.iter().map(|tab| format!("{}\n", tab.key())).collect()
}

/// A touch held on the tab bar. Sliding it switches tabs as the finger
/// passes over them; lifting it without sliding is a tap.
#[derive(Clone, Copy)]
pub(super) struct TabScrub {
    pub(super) start: Point<Pixels>,
    /// The finger's position across the bar, from 0 to 1, once it slides.
    pub(super) sliding: Option<f32>,
}

/// A back step in flight: the top screen slides away over the one beneath,
/// and the tab goes back once it has left.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Pop {
    /// Restarts the slide's spring.
    pub(super) serial: u64,
    /// Where the top screen starts, as a fraction of the width.
    pub(super) from: f32,
    pub(super) velocity: f32,
    pub(super) started: Instant,
}

impl Pop {
    /// Position until the trailing edge clears the viewport or the spring settles.
    pub(super) fn position(self, elapsed: Duration) -> Option<f32> {
        let state = super::SCREEN_SLIDE.step(
            gpui::SpringState {
                position: self.from,
                velocity: self.velocity,
            },
            1.,
            elapsed.as_secs_f32(),
        );
        (state.position < 1. && !super::SCREEN_SLIDE.is_settled(state, 1., 0.001))
            .then_some(state.position)
    }
}

/// The screen a tab shows: the tab, and how many screens are pushed above
/// its root.
pub(super) type ScreenKey = (PhoneTab, usize);

/// How the next screen should arrive.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Arrival {
    /// Appear in place, as when a double tap returns to a tab's root, or a
    /// popped screen has slid away to show the one beneath.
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
    /// When the last slide began, to draw the screen beneath only while
    /// it can still be seen.
    started: Option<Instant>,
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
        match arrival {
            Some(Arrival::From(from)) => {
                self.serial += 1;
                self.from = from;
                self.started = Some(Instant::now());
            }
            // A fresh spring already at rest, so no earlier slide replays.
            Some(Arrival::Snap) => {
                self.serial += 1;
                self.from = 0.;
                self.started = None;
            }
            None => {}
        }
        (self.serial, self.from)
    }

    /// Starts sliding the top screen away from `from`.
    pub(super) fn pop(&mut self, from: f32, velocity: f32) -> Pop {
        self.serial += 1;
        Pop {
            serial: self.serial,
            from,
            velocity,
            started: Instant::now(),
        }
    }

    /// Whether the last slide is young enough that the screen beneath may
    /// still show past the edge of the one arriving.
    pub(super) fn sliding(&self, within: Duration) -> bool {
        self.started
            .is_some_and(|started| started.elapsed() < within)
    }
}

impl Default for PhoneNavigation {
    fn default() -> Self {
        Self::with_order(PhoneTab::ALL)
    }
}

impl PhoneNavigation {
    /// Fresh navigation that opens on the first tab of `order`.
    pub(in crate::ui) fn with_order(order: TabOrder) -> Self {
        Self {
            active: order[0],
            chat_origin: order[0],
            todo: RouteHistory::new(Route::Tasks),
            calendar: RouteHistory::new(Route::Calendar {
                date: None,
                event: None,
            }),
            documents: RouteHistory::default(),
            chat: RouteHistory::new(Route::AgentsChat),
            agents: RouteHistory::new(Route::Agents),
            people: RouteHistory::new(Route::RelationshipGraph),
            canvas: RouteHistory::new(Route::Canvas),
            search: RouteHistory::default(),
            settings: RouteHistory::default(),
            order,
            more: None,
            folders: HashMap::new(),
            back_progress: None,
            back_sample: None,
            back_velocity: 0.,
            popping: None,
            scrub: None,
            screen: RefCell::default(),
        }
    }

    /// Whether the Chat tab is showing.
    pub(in crate::ui) fn chat_open(&self) -> bool {
        self.active == PhoneTab::Chat
    }

    /// While the chat shows, the route it answers about: where the chat was
    /// opened from.
    pub(in crate::ui) fn chat_context_route(&self) -> Option<&Route> {
        self.chat_open()
            .then(|| &self.history(self.chat_origin).current().route)
    }

    pub(in crate::ui) fn history(&self, tab: PhoneTab) -> &RouteHistory {
        match tab {
            PhoneTab::Todo => &self.todo,
            PhoneTab::Calendar => &self.calendar,
            PhoneTab::Documents => &self.documents,
            PhoneTab::Chat => &self.chat,
            PhoneTab::Agents => &self.agents,
            PhoneTab::People => &self.people,
            PhoneTab::Canvas => &self.canvas,
            PhoneTab::Search => &self.search,
            PhoneTab::Settings => &self.settings,
        }
    }

    pub(in crate::ui) fn active_history_mut(&mut self) -> &mut RouteHistory {
        match self.active {
            PhoneTab::Todo => &mut self.todo,
            PhoneTab::Calendar => &mut self.calendar,
            PhoneTab::Documents => &mut self.documents,
            PhoneTab::Chat => &mut self.chat,
            PhoneTab::Agents => &mut self.agents,
            PhoneTab::People => &mut self.people,
            PhoneTab::Canvas => &mut self.canvas,
            PhoneTab::Search => &mut self.search,
            PhoneTab::Settings => &mut self.settings,
        }
    }

    pub(super) fn select(&mut self, tab: PhoneTab) -> Route {
        if tab == PhoneTab::Chat && self.active != PhoneTab::Chat {
            self.chat_origin = self.active;
        }
        if tab != self.active {
            self.back_progress = None;
            self.popping = None;
        }
        self.more = None;
        self.active = tab;
        self.history(tab).current().route.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_order_keeps_known_tabs_and_appends_the_rest() {
        let order = parse_order("canvas\nchat\nunknown\ncanvas\n people \n");
        assert_eq!(
            order,
            [
                PhoneTab::Canvas,
                PhoneTab::Chat,
                PhoneTab::People,
                PhoneTab::Todo,
                PhoneTab::Calendar,
                PhoneTab::Documents,
                PhoneTab::Agents,
                PhoneTab::Search,
                PhoneTab::Settings,
            ]
        );
        assert_eq!(parse_order(&format_order(&order)), order);
        assert_eq!(parse_order(""), PhoneTab::ALL);
    }

    #[test]
    fn moving_a_tab_slides_the_tabs_between() {
        let mut order = PhoneTab::ALL;
        assert!(move_tab(&mut order, PhoneTab::Canvas, 1));
        assert_eq!(
            &order[..3],
            [PhoneTab::Todo, PhoneTab::Canvas, PhoneTab::Calendar]
        );
        let last = order.len() - 1;
        assert!(move_tab(&mut order, PhoneTab::Todo, last));
        assert_eq!(order[last], PhoneTab::Todo);
        assert_eq!(order[0], PhoneTab::Canvas);
        assert!(!move_tab(&mut order, PhoneTab::Todo, 9));
    }

    #[test]
    fn tabs_past_the_bar_sit_under_more() {
        let order = PhoneTab::ALL;
        assert_eq!(Slot::at(&order, 3), Slot::Tab(PhoneTab::People));
        assert_eq!(Slot::at(&order, BAR_TABS), Slot::More);
        assert_eq!(Slot::index_of(&order, PhoneTab::People), 3);
        assert_eq!(Slot::index_of(&order, PhoneTab::Canvas), BAR_TABS);
    }

    #[test]
    fn pushing_and_popping_a_screen_slides_it_from_opposite_sides() {
        let mut memo = ScreenMemo::default();
        assert_eq!(memo.advance((PhoneTab::People, 0)), (0, 0.));
        assert_eq!(memo.advance((PhoneTab::People, 1)), (1, PUSH_FROM));
        assert_eq!(memo.advance((PhoneTab::People, 1)), (1, PUSH_FROM));
        assert_eq!(memo.advance((PhoneTab::People, 0)), (2, POP_FROM));
    }

    #[test]
    fn a_pop_restarts_the_spring_and_keeps_its_serial_ahead_of_screens() {
        let mut memo = ScreenMemo::default();
        memo.advance((PhoneTab::People, 1));
        let pop = memo.pop(0.25, 2.);
        assert_eq!((pop.serial, pop.from, pop.velocity), (1, 0.25, 2.));
        memo.advance((PhoneTab::People, 2));
        assert_eq!(memo.advance((PhoneTab::People, 1)).0, 3);
    }

    #[test]
    fn switching_tabs_and_snapping_to_the_root_do_not_slide() {
        let mut memo = ScreenMemo::default();
        memo.advance((PhoneTab::Todo, 1));
        assert_eq!(memo.advance((PhoneTab::People, 0)).0, 0);
        memo.advance((PhoneTab::People, 2));
        memo.arrive(Arrival::Snap);
        assert_eq!(memo.advance((PhoneTab::People, 0)), (2, 0.));
    }

    #[test]
    fn a_cancelled_back_swipe_springs_back_from_where_it_was_released() {
        let mut memo = ScreenMemo::default();
        memo.advance((PhoneTab::Documents, 1));
        memo.arrive(Arrival::From(0.4));
        assert_eq!(memo.advance((PhoneTab::Documents, 1)), (1, 0.4));
    }
}
