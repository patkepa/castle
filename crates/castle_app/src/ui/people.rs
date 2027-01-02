mod chrome;
mod context_menu;
mod editor;
mod graph;
#[cfg(test)]
mod graph_tests;
mod keyboard;
mod list;
mod map;
mod model;
mod phone;
mod presentation;
mod profile;
mod sidebar;
mod simulation;
mod touch;
pub(super) use editor::LeavePersonEditor;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

use castle_runtime::{
    AppSnapshot, RelationshipEdgeKind as Edge, RelationshipNode, RelationshipNodeKind as Kind,
    RelationshipView,
};
use gpui::{
    AnyElement, Context, Corners, Div, Entity, FocusHandle, FontWeight, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, ScrollEvent, ScrollHandle, ScrollSource,
    SharedString, Stateful, Window, div, img, point, prelude::*, px, rgb,
};
use url::Url;

use super::{
    CastleApp,
    actions::{
        FitPeopleGraph, OpenSelected, TogglePeopleSimulation, ZoomInPeopleGraph, ZoomOutPeopleGraph,
    },
    brick::{GAP, INK, Place, aside, pointed},
    controls::{choice_button, focus_ring},
    form_factor::FormFactor,
    icons::motion,
    panel::edge,
    sentence::count,
    text_input::{TextInput, TextInputKind},
};
use crate::{route::Route, theme::*};
use model::{RelationshipIndex, matches_query, visible_category};

/// How wide someone's profile is, with the gap before it.
const PROFILE_WIDTH: f32 = 339.;
/// How far the graph can be zoomed out, and in if its names have room sooner.
const FARTHEST: f32 = 0.04;
const CLOSEST: f32 = 1.8;
/// The least space between the graph and the edges of its page.
const MARGIN: f32 = 26.;
const NODE_CORNER: Pixels = px(5.);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Graph,
    Split,
    Hierarchy,
    Map,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Browser {
    Tree,
    List,
    Graph,
}

#[derive(Default)]
struct GroupFilters {
    excluded: HashSet<String>,
    collapsed: HashSet<String>,
}

pub(super) struct PeopleState {
    pub(super) search: Entity<TextInput>,
    mode: Mode,
    browser: Browser,
    grouping: &'static str,
    excluded: HashSet<String>,
    collapsed: HashSet<String>,
    other_grouping: GroupFilters,
    selected: Option<String>,
    /// The person and the row that was clicked last in the lists.
    clicked_row: Option<(String, String)>,
    controls_open: bool,
    show_connections: bool,
    show_departments: bool,
    show_relations: bool,
    show_links: bool,
    list_scroll: ScrollHandle,
    graph_scroll: ScrollHandle,
    graph_focus: FocusHandle,
    node_focus: HashMap<String, FocusHandle>,
    focused_node: Option<FocusHandle>,
    simulation: simulation::Simulation,
    simulation_running: bool,
    graph: graph::Graph,
    graph_key: Option<(u64, u64)>,
    filter_revision: u64,
    profile_scroll: ScrollHandle,
    zoom: f32,
    pins: HashMap<String, (f32, f32)>,
    drag: Option<GraphDrag>,
    editor: Option<editor::PersonEditor>,
    editor_request: u64,
    map: map::MapState,
    /// The iPhone screen showing; `None` on the desktop and iPad workspace.
    phone_view: Option<phone::PhoneView>,
    /// On iPhone, whether the selected person's profile covers the screen.
    phone_profile: bool,
    phone_list_scroll: ScrollHandle,
    /// Keeps the graph framed while its layout settles, until the user pans,
    /// pinches or zooms.
    auto_fit: bool,
    hovered: Option<String>,
    avatars: HashMap<String, PathBuf>,
    graph_origin: Point<Pixels>,
    centering: Option<(Point<Pixels>, Instant)>,
    touch: touch::GraphTouch,
}

struct GraphDrag {
    start: Point<Pixels>,
    target: DragTarget,
}

enum DragTarget {
    Background(Point<Pixels>),
    Node { id: String, x: f32, y: f32 },
}

impl PeopleState {
    fn move_graph_drag(&mut self, position: Point<Pixels>, width: f32, height: f32) {
        let Some(drag) = &self.drag else {
            return;
        };
        let distance = position - drag.start;
        match &drag.target {
            DragTarget::Background(origin) => {
                self.graph_origin = *origin + distance;
                self.auto_fit = false;
            }
            DragTarget::Node { id, x, y } => {
                let next_x = (*x + f32::from(distance.x) / self.zoom).clamp(0., width);
                let next_y = (*y + f32::from(distance.y) / self.zoom).clamp(0., height);
                self.pins.insert(id.clone(), (next_x, next_y));
                self.simulation.reheat();
            }
        }
    }

    pub(super) fn new(form_factor: FormFactor, cx: &mut Context<CastleApp>) -> Self {
        let search = cx.new(|cx| {
            TextInput::new(cx, TextInputKind::PeopleSearch, "Search people").fill_width()
        });
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        Self {
            search,
            mode: Mode::Graph,
            browser: Browser::Tree,
            grouping: "known_from",
            excluded: HashSet::new(),
            collapsed: HashSet::new(),
            other_grouping: GroupFilters::default(),
            selected: None,
            clicked_row: None,
            controls_open: false,
            show_connections: true,
            show_departments: false,
            show_relations: true,
            show_links: false,
            list_scroll: ScrollHandle::new(),
            graph_scroll: ScrollHandle::new(),
            graph_focus: cx.focus_handle().tab_stop(true),
            node_focus: HashMap::new(),
            focused_node: None,
            simulation: simulation::Simulation::default(),
            simulation_running: true,
            graph: graph::Graph::default(),
            graph_key: None,
            filter_revision: 0,
            profile_scroll: ScrollHandle::new(),
            zoom: 0.62,
            pins: HashMap::new(),
            drag: None,
            editor: None,
            editor_request: 0,
            map: map::MapState::default(),
            phone_view: form_factor.is_phone().then_some(phone::PhoneView::Contacts),
            phone_profile: false,
            phone_list_scroll: ScrollHandle::new(),
            auto_fit: true,
            hovered: None,
            avatars: HashMap::new(),
            graph_origin: Point::default(),
            centering: None,
            touch: touch::GraphTouch::default(),
        }
    }

    pub(super) fn leave(&mut self, cx: &mut Context<CastleApp>) {
        self.centering = None;
        self.hovered = None;
        self.focused_node = None;
        self.drag = None;
        self.touch.stop_fling();
        self.controls_open = false;
        self.map.end_drag(cx);
    }

    pub(super) fn reset(&mut self, cx: &mut Context<CastleApp>) {
        self.leave(cx);
        self.node_focus.clear();
        self.search.update(cx, |input, cx| input.clear(cx));
        self.mode = Mode::Graph;
        self.browser = Browser::Tree;
        self.set_grouping("known_from");
        self.other_grouping = GroupFilters::default();
        self.excluded.clear();
        self.collapsed.clear();
        self.selected = None;
        self.controls_open = false;
        self.show_connections = true;
        self.show_departments = false;
        self.show_relations = true;
        self.show_links = false;
        self.simulation_running = true;
        self.list_scroll = ScrollHandle::new();
        self.graph_scroll = ScrollHandle::new();
        self.graph_origin = Point::default();
        self.profile_scroll = ScrollHandle::new();
        self.zoom = 0.62;
        self.editor = None;
        self.map.reset();
        if self.phone_view.is_some() {
            self.phone_view = Some(phone::PhoneView::Contacts);
        }
        self.phone_profile = false;
        self.phone_list_scroll = ScrollHandle::new();
        self.auto_fit = true;
    }

    fn set_grouping(&mut self, grouping: &'static str) {
        if self.grouping != grouping {
            std::mem::swap(&mut self.excluded, &mut self.other_grouping.excluded);
            std::mem::swap(&mut self.collapsed, &mut self.other_grouping.collapsed);
            self.grouping = grouping;
        }
        self.clicked_row = None;
        self.reset_simulation();
        self.drag = None;
    }

    fn reset_simulation(&mut self) {
        self.centering = None;
        self.hovered = None;
        self.auto_fit = true;
        self.pins.clear();
        self.simulation = simulation::Simulation::default();
        self.graph = graph::Graph::default();
        self.graph_key = None;
    }

    fn graph_position(&self, node: &RelationshipNode) -> (f32, f32) {
        self.pins
            .get(&node.id)
            .copied()
            .or_else(|| self.simulation.position(&node.id))
            .unwrap_or((node.x, node.y))
    }

    fn inspector_space(&self, width: f32) -> f32 {
        if self.phone_view.is_none()
            && self.mode == Mode::Graph
            && width > PROFILE_WIDTH * 2.
            && self.selected.is_some()
        {
            PROFILE_WIDTH
        } else {
            0.
        }
    }

    /// Frames the laid-out graph in its viewport; returns whether it could.
    fn fit_graph(&mut self) -> bool {
        self.centering = None;
        let Some(((left, top), (right, bottom))) = self.simulation.extent(&self.pins) else {
            return false;
        };
        let size = self.graph_scroll.bounds().size;
        let width = f32::from(size.width);
        let height = f32::from(size.height);
        if width < 1. || height < 1. {
            return false;
        }
        // The layout only knows where the middle of a stone is.
        let stone = self.graph.largest();
        let left_pad = stone.width / 2. + MARGIN;
        let right_pad = left_pad + self.inspector_space(width);
        let (top_pad, bottom_pad) = (stone.height / 2. + MARGIN, stone.height / 2. + MARGIN);
        let scale = ((width - left_pad - right_pad).max(40.) / (right - left).max(64.))
            .min((height - top_pad - bottom_pad).max(40.) / (bottom - top).max(64.))
            .clamp(FARTHEST, CLOSEST);
        self.zoom = scale;
        self.graph_origin = point(
            px((width + left_pad - right_pad) / 2. - (left + right) * 0.5 * scale),
            px((height + top_pad - bottom_pad) / 2. - (top + bottom) * 0.5 * scale),
        );
        true
    }

    pub(super) fn shows_map(&self) -> bool {
        self.mode == Mode::Map
    }

    fn graph_visible(&self) -> bool {
        self.uses_graph() && !self.phone_profile
    }

    fn uses_graph(&self) -> bool {
        if let Some(view) = self.phone_view {
            return view == phone::PhoneView::Graph;
        }
        self.mode == Mode::Graph || (self.mode == Mode::Split && self.browser == Browser::Graph)
    }

    fn node_visible(&self, node: &RelationshipNode) -> bool {
        visible_category(node, &self.excluded)
            && (self.show_connections || matches!(node.kind, Kind::Root | Kind::Person))
            && (self.show_departments || node.kind != Kind::Department)
    }

    fn prepare_graph(
        &mut self,
        library: &AppSnapshot,
        view: &RelationshipView,
        window: &Window,
        cx: &mut Context<CastleApp>,
    ) {
        let key = (library.sequence(), self.filter_revision);
        if self.graph_key != Some(key) {
            let graph = graph::Graph::new(view, self, |node, name| {
                let picture = library.asset_path(&node.avatar_url).is_some();
                presentation::shape(node.kind, name, picture, window)
            });
            let mut previous = std::mem::take(&mut self.node_focus);
            self.node_focus = graph
                .nodes
                .iter()
                .map(|node| {
                    let id = &view.nodes[node.index].id;
                    let handle = previous
                        .remove(id)
                        .unwrap_or_else(|| cx.focus_handle().tab_stop(true));
                    (id.clone(), handle)
                })
                .collect();
            self.avatars = graph
                .nodes
                .iter()
                .filter_map(|node| {
                    let node = &view.nodes[node.index];
                    library
                        .asset_path(&node.avatar_url)
                        .map(|path| (node.id.clone(), path))
                })
                .collect();
            let zoom = graph.roomy_zoom;
            self.simulation.reconcile(
                (view.width, view.height),
                graph
                    .nodes
                    .iter()
                    .map(|node| (&view.nodes[node.index], node.shape.half_room(zoom))),
                graph
                    .edges
                    .iter()
                    .map(|edge| (edge.source, edge.target, view.edges[edge.index].kind)),
            );
            self.graph = graph;
            self.graph_key = Some(key);
        }
        self.graph.search(
            view,
            self.search.read(cx).text().trim(),
            self.mode == Mode::Split,
        );
    }
}

impl CastleApp {
    pub(super) fn animate_people_graph(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.route != Route::RelationshipGraph
            || !self.people.uses_graph()
            || self.library_chooser_visible
            || self.library_state.error().is_some()
        {
            return;
        }
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let Some(view) = library
            .relationship_views()
            .and_then(|graph| graph.views.get(self.people.grouping))
        else {
            return;
        };
        // The graph can still render under the search palette or a sliding phone profile.
        self.people.prepare_graph(library, view, window, cx);
        if self.search_palette.is_some() || self.people.phone_profile {
            return;
        }
        let flinging = self.people.touch.step_fling(&mut self.people.graph_origin);
        self.people.focused_node = window
            .focused(cx)
            .filter(|_| self.people.graph_focus.contains_focused(window, cx));
        if self.people.simulation_running && self.people.simulation.active() {
            let grabbed = match self.people.drag.as_ref().map(|drag| &drag.target) {
                Some(DragTarget::Node { id, x, y }) => Some((id.as_str(), *x, *y)),
                _ => None,
            };
            self.people.simulation.step(&self.people.pins, grabbed);
        }
        let moving = self.people.simulation_running && self.people.simulation.active();
        if self.people.auto_fit {
            let framed = self.people.fit_graph();
            self.people.auto_fit =
                moving || (!framed && self.people.graph_scroll.bounds().size.width <= px(0.));
        }
        if moving || flinging || self.people.auto_fit {
            window.request_animation_frame();
        }
        self.center_selected_person(window, cx);
    }

    fn center_selected_person(&mut self, window: &Window, cx: &Context<Self>) {
        let people = &mut self.people;
        let Some((from, start)) = people.centering.take() else {
            return;
        };
        let Some(id) = people.selected.as_deref() else {
            return;
        };
        let Some((x, y)) = people
            .pins
            .get(id)
            .copied()
            .or_else(|| people.simulation.position(id))
        else {
            return;
        };
        let room = people.graph_scroll.bounds().size;
        // Center in the space beside the floating details on a wide graph.
        let reserved = px(people.inspector_space(f32::from(room.width)));
        let target = point(
            (room.width - reserved) / 2. - px(x * people.zoom),
            room.height / 2. - px(y * people.zoom),
        );
        let t = cx
            .background_executor()
            .now()
            .duration_since(start)
            .as_secs_f32()
            / super::motion::TRAVEL.as_secs_f32();
        if t >= 1. || cx.reduce_motion() {
            people.graph_origin = target;
        } else {
            people.graph_origin = from + (target - from) * gpui::ease_in_out(t);
            people.centering = Some((from, start));
            window.request_animation_frame();
        }
    }

    /// The People graph's viewport, while it is on screen.
    #[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
    pub(in crate::ui) fn people_graph_bounds(&self) -> Option<gpui::Bounds<Pixels>> {
        self.people
            .graph_visible()
            .then(|| self.people.graph_scroll.bounds())
    }

    fn toggle_people_simulation(&mut self, cx: &mut Context<Self>) {
        self.people.simulation_running = !self.people.simulation_running;
        if self.people.simulation_running {
            self.people.simulation.reheat();
        }
        cx.notify();
    }

    fn fit_people_graph(&mut self, cx: &mut Context<Self>) {
        self.people.fit_graph();
        cx.notify();
    }

    fn zoom_people_graph(&mut self, factor: f32, cx: &mut Context<Self>) {
        let size = self.people.graph_scroll.bounds().size;
        self.zoom_people_graph_at(factor, point(size.width / 2., size.height / 2.), cx);
    }

    pub(in crate::ui) fn zoom_people_graph_at(
        &mut self,
        factor: f32,
        anchor: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.people.auto_fit = false;
        self.people.centering = None;
        self.people.touch.stop_fling();
        let previous = self.people.zoom;
        let closest = CLOSEST.max(self.people.graph.roomy_zoom);
        self.people.zoom = (previous * factor).clamp(FARTHEST, closest);
        let ratio = self.people.zoom / previous;
        let old = self.people.graph_origin;
        self.people.graph_origin = point(
            anchor.x + (old.x - anchor.x) * ratio,
            anchor.y + (old.y - anchor.y) * ratio,
        );
        cx.notify();
    }

    pub(super) fn escape_people(&mut self, cx: &mut Context<Self>) -> bool {
        if self.route != Route::RelationshipGraph {
            return false;
        }
        if self.people.editor.is_some() {
            self.cancel_person_editor(cx);
            return true;
        }
        self.people.mode = Mode::Split;
        self.people.search.update(cx, |input, cx| input.clear(cx));
        self.people.set_grouping("known_from");
        self.people.excluded.clear();
        self.people.collapsed.clear();
        cx.notify();
        true
    }

    pub(super) fn clear_person_selection(&mut self) {
        self.people.selected = None;
        self.people.clicked_row = None;
        self.people.centering = None;
    }

    pub(super) fn person_removed(&mut self, node_id: &str) {
        self.people.pins.remove(node_id);
        if self.people.selected.as_deref() == Some(node_id) {
            self.clear_person_selection();
            self.people.phone_profile = false;
        }
    }

    pub(super) fn selected_person(&self) -> Option<&RelationshipNode> {
        let id = self.people.selected.as_deref()?;
        self.library_state
            .snapshot()?
            .relationship_views()?
            .views
            .get(self.people.grouping)?
            .nodes
            .iter()
            .find(|node| node.id == id && node.kind == Kind::Person)
    }

    pub(super) fn person_node_id(&self, note_id: &str) -> Option<String> {
        self.people_view(self.library_state.snapshot()?)?
            .nodes
            .iter()
            .find(|node| node.kind == Kind::Person && node.note_id == note_id)
            .map(|node| node.id.clone())
    }

    /// Opens a search result by its source note ID in the current People view.
    pub(super) fn open_person_profile(&mut self, note_id: &str, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.person_node_id(note_id) else {
            return false;
        };
        if self.on_phone() {
            self.open_phone_profile(&id, cx);
        } else {
            self.select_relationship(&id, cx);
            if self.people.selected.as_deref() == Some(&id) {
                self.set_people_mode(Mode::Split, cx);
            }
        }
        self.people.selected.as_deref() == Some(&id)
    }

    fn select_relationship(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.people.selected.as_deref() == Some(id)
            || !self.leave_person_editor(LeavePersonEditor::Select(id.to_owned()), cx)
        {
            return;
        }
        self.people.selected = Some(id.to_owned());
        self.track_current_document();
        if self.people.graph_visible() {
            self.people.touch.stop_fling();
            self.people.auto_fit = false;
            self.people.centering =
                Some((self.people.graph_origin, cx.background_executor().now()));
        }
        self.people.profile_scroll = ScrollHandle::new();
        cx.notify();
    }

    pub(super) fn set_people_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if mode == self.people.mode {
            return;
        }
        if !self.leave_person_editor(LeavePersonEditor::View(mode), cx) {
            return;
        }
        self.people.mode = mode;
        self.people.hovered = None;
        self.people.auto_fit = true;
        self.people.map.end_drag(cx);
        cx.notify();
    }

    fn people_view_tabs(&self, cx: &mut Context<Self>) -> Div {
        let modes = [
            (Mode::Split, "Split view", "Split"),
            (Mode::Hierarchy, "Hierarchy view", "Hierarchy"),
            (Mode::Graph, "Graph view", "Graph"),
            (Mode::Map, "Map", "Map"),
        ];
        super::controls::view_switcher(
            self,
            "people-view-selection",
            modes
                .iter()
                .position(|(choice, _, _)| *choice == self.people.mode)
                .unwrap_or_default(),
            modes.map(|(choice, id, label)| {
                choice_button(id, label, choice == self.people.mode, cx)
                    .accessibility_label(id)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_people_mode(choice, cx)))
            }),
        )
    }

    pub(super) fn render_people(&self, library: &AppSnapshot, cx: &mut Context<Self>) -> Div {
        let Some(view) = self.people_view(library) else {
            return div()
                .p_6()
                .child("The relationship graph could not be loaded.");
        };
        let (mode, browser) = (self.people.mode, self.people.browser);
        let page = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .gap(px(GAP))
            .child(self.people_toolbar(library, view, cx));
        if let Some(editor) = self
            .people
            .editor
            .as_ref()
            .filter(|editor| editor.note_expanded)
        {
            return page.child(self.render_person_editor(editor, cx));
        }
        if mode == Mode::Map {
            return page.child(self.render_people_map(library, view, cx));
        }
        let hierarchy = self.people.shows_hierarchy();
        let index = RelationshipIndex::new(view, hierarchy, self.people.selected.as_deref());
        let selected = self
            .people
            .selected
            .as_deref()
            .and_then(|id| index.nodes.get(id).copied());
        let body = div().relative().flex().flex_1().min_h_0().min_w_0();
        if mode == Mode::Graph {
            // Nothing in the graph moves when the profile opens over it.
            let shown = selected.filter(|node| self.people.node_visible(node));
            let profile = shown.map(|node| {
                super::motion::floating_panel(
                    "graph-inspector-in",
                    self.profile_panel(library, &index, node, cx)
                        .debug_selector(|| "graph-inspector".into())
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .max_w_full()
                        .shadow(vec![edge()])
                        .occlude(),
                    px(0.),
                )
            });
            return page.child(
                body.child(self.render_people_graph(view, cx))
                    .children(profile),
            );
        }
        let main = if browser == Browser::Graph && mode == Mode::Split {
            self.render_people_graph(view, cx)
        } else {
            let query = self.people.search.read(cx).text().trim().to_lowercase();
            let people = model::people(view, &self.people.excluded, &query);
            if hierarchy {
                self.render_people_hierarchy(&index, &people, !query.is_empty(), cx)
            } else {
                self.render_people_list(&people, cx)
            }
        };
        let main = div().flex().flex_col().min_h_0().min_w_0().child(main);
        if self.people.editor.is_some() || (mode == Mode::Split && browser != Browser::Graph) {
            return page.child(
                body.gap(px(GAP))
                    .child(
                        main.w(px(310.))
                            .flex_none()
                            .when(self.people.editor.is_some(), |list| {
                                list.max_w(gpui::relative(1. / 3.))
                            }),
                    )
                    .child(self.profile_page(library, &index, selected, cx)),
            );
        }
        let profile = selected.map(|node| self.profile_panel(library, &index, node, cx).h_full());
        page.child(body.child(main.flex_1()).child(super::motion::inspector(
            "people-profile",
            PROFILE_WIDTH,
            NAV,
            profile,
        )))
    }

    fn render_people_graph(&self, view: &RelationshipView, cx: &mut Context<Self>) -> AnyElement {
        let data = &self.people.graph;
        let scale = self.people.zoom;
        let viewport = presentation::Viewport::new(
            self.people.graph_origin,
            self.people.graph_scroll.bounds().size,
        );
        let simulation = &self.people.simulation;
        let slot = |id: Option<&str>| id.and_then(|id| simulation.slot(id));
        let selected = slot(self.people.selected.as_deref());
        let hovered = slot(self.people.hovered.as_deref());
        let focus = hovered.or(selected);
        let positions = simulation
            .positions(&self.people.pins)
            .map(|(x, y)| point(x, y))
            .collect::<Vec<_>>();
        let mut neighbors = vec![false; data.nodes.len()];
        let mut lines = presentation::Edges::default();
        for edge in &data.edges {
            let (source, target) = (edge.source, edge.target);
            if Some(source) == focus {
                neighbors[target] = true;
            }
            if Some(target) == focus {
                neighbors[source] = true;
            }
            let Some(line) =
                viewport.clip_edge(positions[source] * scale, positions[target] * scale)
            else {
                continue;
            };
            let found = data.nodes[source].matched || data.nodes[target].matched;
            let style = presentation::edge_style(
                view.edges[edge.index].kind,
                Some(source) == focus || Some(target) == focus,
                data.searching() && !found,
            );
            lines.push(style, line);
        }
        let focused = data.nodes.iter().position(|entry| {
            let handle = &self.people.node_focus[entry.id.as_ref()];
            self.people.focused_node.as_ref() == Some(handle)
        });
        let named = if scale >= data.roomy_zoom {
            vec![true; data.nodes.len()]
        } else {
            let nodes = data.nodes.iter().enumerate().map(|(slot, entry)| {
                let need = if [selected, hovered, focused].contains(&Some(slot)) {
                    presentation::Need::Always
                } else if entry.matched {
                    presentation::Need::Found
                } else if neighbors[slot] {
                    presentation::Need::Near
                } else if view.nodes[entry.index].kind == Kind::Person {
                    presentation::Need::Person
                } else {
                    presentation::Need::Group
                };
                (positions[slot] * scale, entry.shape, need)
            });
            presentation::named(&nodes.collect::<Vec<_>>())
        };
        let width = px(view.width * scale);
        let height = px(view.height * scale);
        let extent = (view.width, view.height);
        let mut touch_targets = Vec::with_capacity(data.nodes.len());
        let mut bricks = Vec::new();
        let moving = (self.people.simulation_running && simulation.active())
            || self.people.drag.is_some()
            || self.people.centering.is_some();
        let mut nodes = Vec::with_capacity(data.nodes.len());
        for (slot, entry) in data.nodes.iter().enumerate() {
            let node = &view.nodes[entry.index];
            let center = positions[slot] * scale;
            let brick = presentation::Shape::brick(node.kind);
            let shape = if named[slot] { entry.shape } else { brick };
            let lost = data.searching() && !entry.matched;
            // A small brick is still easy to hit.
            let target = presentation::Shape::new(shape.width.max(20.), shape.height.max(18.));
            let bounds = target.around(center);
            touch_targets.push(touch::NodeTarget {
                #[cfg(all(target_os = "ios", not(test)))]
                id: entry.id.clone(),
                bounds,
            });
            let handle = &self.people.node_focus[&node.id];
            let id = entry.id.clone();
            let target = div()
                .id(entry.element_id.clone())
                .role(gpui::Role::Button)
                .aria_label(entry.label.clone())
                .track_focus(handle)
                .absolute()
                .left(bounds.left())
                .top(bounds.top())
                .w(bounds.size.width)
                .h(bounds.size.height)
                .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                    if event.click_count() == 2 {
                        this.people.pins.remove(id.as_str());
                        this.people.simulation.reheat();
                    }
                    this.select_relationship(&id, cx);
                    cx.notify();
                }));
            let visible = viewport.contains_node(center, shape);
            if visible && !named[slot] {
                bricks.push((brick.around(center), if lost { 4. } else { 40. }));
            }
            // Retain every tab stop and accessible button, but avoid building
            // offscreen stones and context menus. The white can rest out of view.
            if !visible && selected != Some(slot) {
                nodes.push(target.into_any_element());
                continue;
            }
            let hover_id = entry.id.clone();
            let drag_id = entry.id.clone();
            let grabbed = positions[slot];
            let target = target
                .cursor_pointer()
                .rounded(NODE_CORNER)
                .focus_visible(|node| node.shadow(focus_ring()))
                .when(named[slot], |target| {
                    let place = Place::Person(entry.id.clone());
                    let words = if self.brick.is_on(&place) {
                        INK
                    } else if lost {
                        FAINT
                    } else if node.kind == Kind::Person || node.kind == Kind::Root {
                        TEXT
                    } else {
                        QUIET
                    };
                    let place = (selected == Some(slot)).then_some(place);
                    self.name_stone(target, node, entry, place, words)
                })
                .when(focused == Some(slot), |target| {
                    target.debug_selector(|| "focused-graph-label".into())
                })
                .on_hover(cx.listener(move |this, over, _, cx| {
                    if *over {
                        this.people.hovered = Some(hover_id.to_string());
                    } else if this.people.hovered.as_deref() == Some(hover_id.as_str()) {
                        this.people.hovered = None;
                    }
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.people.graph_focus.focus(window, cx);
                        this.people.auto_fit = false;
                        this.people.centering = None;
                        this.people.drag = Some(GraphDrag {
                            start: event.position,
                            target: DragTarget::Node {
                                id: drag_id.to_string(),
                                x: grabbed.x,
                                y: grabbed.y,
                            },
                        });
                    }),
                );
            nodes.push(self.relationship_item_menu(target, entry.id.clone(), true, cx));
        }
        let graph = div()
            .absolute()
            .left(self.people.graph_origin.x)
            .top(self.people.graph_origin.y)
            .w(width)
            .h(height)
            .child(lines.layer(moving))
            .child(self.brick.scatter(bricks))
            .children(nodes);
        div()
            .id("people-graph-scroller")
            .key_context("CastlePeopleGraph")
            .track_focus(&self.people.graph_focus)
            .on_action(cx.listener(|this, _: &TogglePeopleSimulation, _, cx| {
                this.toggle_people_simulation(cx)
            }))
            .on_action(cx.listener(|this, _: &FitPeopleGraph, _, cx| this.fit_people_graph(cx)))
            .on_action(
                cx.listener(|this, _: &ZoomInPeopleGraph, _, cx| this.zoom_people_graph(1.2, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ZoomOutPeopleGraph, _, cx| this.zoom_people_graph(0.84, cx)),
            )
            .flex_1()
            .min_h_0()
            .min_w_0()
            .relative()
            .overflow_hidden()
            .child(self.graph_touch_layer(touch_targets, extent, cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if matches!(
                        this.people.drag.as_ref().map(|drag| &drag.target),
                        Some(DragTarget::Node { .. })
                    ) {
                        return;
                    }
                    this.people.graph_focus.focus(window, cx);
                    if event.click_count == 2 {
                        this.fit_people_graph(cx);
                        return;
                    }
                    this.people.centering = None;
                    this.people.drag = Some(GraphDrag {
                        start: event.position,
                        target: DragTarget::Background(this.people.graph_origin),
                    });
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    this.people.drag = None;
                    return;
                }
                if this.people.drag.is_some() {
                    this.people
                        .move_graph_drag(event.position, extent.0, extent.1);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseUpEvent, _, cx| {
                    // A released node keeps its pin; touch taps never
                    // send the move that would otherwise end the drag.
                    if let Some(GraphDrag {
                        start,
                        target: DragTarget::Background(_),
                    }) = this.people.drag.take()
                    {
                        let delta = event.position - start;
                        if this.people.editor.is_none()
                            && f32::from(delta.x).hypot(f32::from(delta.y)) < 3.
                        {
                            this.people.selected = None;
                            cx.notify();
                        }
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.people.drag = None;
                }),
            )
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                if event.source == ScrollSource::Touch {
                    // GPUI locks a finger's scroll to one axis, so
                    // fingers pan and pinch the graph through UIKit,
                    // in `canvas::magnify`, instead.
                    cx.stop_propagation();
                    return;
                }
                let amount = f32::from(event.delta.pixel_delta(px(24.)).y);
                if amount.abs() > 0.5 {
                    let anchor = event.position - this.people.graph_scroll.bounds().origin;
                    this.zoom_people_graph_at((amount * 0.006).exp().clamp(0.75, 1.33), anchor, cx);
                    cx.stop_propagation();
                }
            }))
            .track_scroll(&self.people.graph_scroll)
            .child(graph)
            .into_any_element()
    }

    /// Puts a node's name on a stone. The gap around it cuts off the lines
    /// that lead to it.
    fn name_stone(
        &self,
        target: Stateful<Div>,
        node: &RelationshipNode,
        entry: &graph::Node,
        place: Option<Place>,
        words: u32,
    ) -> Stateful<Div> {
        let corners = Corners::all(NODE_CORNER);
        let (letters, weight, inset) = presentation::lettering(node.kind);
        let base = match node.kind {
            Kind::Person | Kind::Root => 6.,
            _ => 0.,
        };
        let picture = self.people.avatars.get(&node.id);
        target
            .group("graph-node")
            .shadow(vec![edge()])
            .flex()
            .items_center()
            .px(px(inset))
            .gap(px(presentation::PICTURE_GAP))
            .child(self.brick.stone(place).base(base).corners(corners))
            .child(pointed("graph-node", corners))
            .when_some(picture, |target, path| {
                target.child(
                    img(path.clone())
                        .flex_none()
                        .size(px(presentation::PICTURE))
                        .rounded(px(3.)),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(letters))
                    .line_height(px(UI_LINE))
                    .font_weight(weight)
                    .text_color(rgb(words))
                    .child(entry.label.clone()),
            )
    }
}

#[derive(Clone, Copy)]
enum PeopleFlag {
    Connections,
    Departments,
    Relations,
    Links,
}

impl PeopleFlag {
    fn get(self, state: &PeopleState) -> bool {
        match self {
            Self::Connections => state.show_connections,
            Self::Departments => state.show_departments,
            Self::Relations => state.show_relations,
            Self::Links => state.show_links,
        }
    }

    fn get_mut(self, state: &mut PeopleState) -> &mut bool {
        match self {
            Self::Connections => &mut state.show_connections,
            Self::Departments => &mut state.show_departments,
            Self::Relations => &mut state.show_relations,
            Self::Links => &mut state.show_links,
        }
    }
}

fn toggle(set: &mut HashSet<String>, key: &str) {
    if !set.remove(key) {
        set.insert(key.to_owned());
    }
}

fn parse_color(color: &str) -> u32 {
    color
        .strip_prefix('#')
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        .unwrap_or(ACCENT)
}

fn muted(text: impl Into<SharedString>) -> Div {
    div().text_sm().text_color(rgb(MUTED)).child(text.into())
}
