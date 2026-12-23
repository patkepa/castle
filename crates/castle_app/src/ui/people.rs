mod chrome;
mod context_menu;
mod editor;
#[cfg(test)]
mod graph_tests;
mod map;
mod model;
mod phone;
mod presentation;
mod sidebar;
mod simulation;
mod touch;
pub(super) use editor::LeavePersonEditor;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

use castle_runtime::{
    AppSnapshot, RelationshipEdge, RelationshipEdgeKind as Edge, RelationshipNode,
    RelationshipNodeKind as Kind, RelationshipView,
};
use gpui::{
    AnyElement, Context, Div, Entity, FocusHandle, FontWeight, MouseButton, MouseDownEvent,
    MouseMoveEvent, PathBuilder, Pixels, Point, ScrollEvent, ScrollHandle, ScrollSource,
    SharedString, Stateful, Window, canvas, div, img, point, prelude::*, px, rgb,
};
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
};
use url::Url;

use super::{
    CastleApp,
    actions::{
        FitPeopleGraph, OpenSelected, TogglePeopleSimulation, ZoomInPeopleGraph, ZoomOutPeopleGraph,
    },
    form_factor::FormFactor,
    icons::motion,
    markdown,
    sidebar::sidebar_label,
    text_input::{TextInput, TextInputKind},
};
use crate::{route::Route, theme::*};
use model::{RelationshipIndex, matches_query, visible_category};

const PROFILE_WIDTH: f32 = 365.;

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

pub(super) struct PeopleState {
    pub(super) search: Entity<TextInput>,
    mode: Mode,
    browser: Browser,
    grouping: &'static str,
    excluded: HashSet<String>,
    collapsed: HashSet<String>,
    selected: Option<String>,
    controls_open: bool,
    show_connections: bool,
    show_departments: bool,
    show_relations: bool,
    show_links: bool,
    graph_scroll: ScrollHandle,
    graph_focus: FocusHandle,
    node_focus: HashMap<String, FocusHandle>,
    focused_node: Option<FocusHandle>,
    simulation: simulation::Simulation,
    simulation_running: bool,
    simulation_key: Option<(u64, u64)>,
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
            selected: None,
            controls_open: false,
            show_connections: true,
            show_departments: false,
            show_relations: true,
            show_links: false,
            graph_scroll: ScrollHandle::new(),
            graph_focus: cx.focus_handle().tab_stop(true),
            node_focus: HashMap::new(),
            focused_node: None,
            simulation: simulation::Simulation::default(),
            simulation_running: true,
            simulation_key: None,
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
        self.selected = None;
        self.controls_open = false;
        self.show_connections = true;
        self.show_departments = false;
        self.show_relations = true;
        self.show_links = false;
        self.simulation_running = true;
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
        self.grouping = grouping;
        self.excluded.clear();
        self.collapsed.clear();
        self.reset_simulation();
        self.drag = None;
    }

    fn reset_simulation(&mut self) {
        self.centering = None;
        self.hovered = None;
        self.auto_fit = true;
        self.pins.clear();
        self.simulation = simulation::Simulation::default();
        self.simulation_key = None;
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
            && width > 900.
            && self.selected.is_some()
        {
            246.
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
        let left_pad = 48.;
        let right_pad = left_pad + self.inspector_space(width);
        let (top_pad, bottom_pad) = (54., 54.);
        let scale = ((width - left_pad - right_pad).max(40.) / (right - left).max(64.))
            .min((height - top_pad - bottom_pad).max(40.) / (bottom - top).max(64.))
            .clamp(0.15, 1.8);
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
        if let Some(view) = self.phone_view {
            return view == phone::PhoneView::Graph && !self.phone_profile;
        }
        self.mode == Mode::Graph || (self.mode == Mode::Split && self.browser == Browser::Graph)
    }

    fn node_visible(&self, node: &RelationshipNode) -> bool {
        visible_category(node, &self.excluded)
            && (self.show_connections || matches!(node.kind, Kind::Root | Kind::Person))
            && (self.show_departments || node.kind != Kind::Department)
    }

    fn graph_edges<'a>(
        &self,
        view: &'a RelationshipView,
        visible: &HashSet<&'a str>,
    ) -> Vec<(&'a str, &'a str, &'a RelationshipEdge)> {
        let parents = view
            .edges
            .iter()
            .filter(|edge| edge.kind == Edge::Department)
            .map(|edge| (edge.target.as_str(), edge.source.as_str()))
            .collect::<HashMap<_, _>>();
        view.edges
            .iter()
            .filter_map(|edge| {
                let draw = match edge.kind {
                    Edge::PersonRelation => self.show_relations,
                    Edge::NoteLink => self.show_links,
                    Edge::Department => self.show_connections && self.show_departments,
                    _ => self.show_connections,
                };
                let mut source = edge.source.as_str();
                let target = edge.target.as_str();
                if !self.show_departments && edge.kind == Edge::Person {
                    source = parents.get(source).copied().unwrap_or(source);
                }
                (draw && visible.contains(source) && visible.contains(target))
                    .then_some((source, target, edge))
            })
            .collect()
    }
}

impl CastleApp {
    pub(super) fn animate_people_graph(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.route != Route::RelationshipGraph
            || !self.people.graph_visible()
            || self.library_chooser_visible
            || self.library_state.error().is_some()
            || self.search_palette.is_some()
        {
            return;
        }
        if self.people.touch.step_fling(&mut self.people.graph_origin) {
            window.request_animation_frame();
        }
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let key = (library.sequence(), self.people.filter_revision);
        if self.people.simulation_key != Some(key) {
            let Some(view) = library
                .relationship_views()
                .and_then(|graph| graph.views.get(self.people.grouping))
            else {
                return;
            };
            let visible = view
                .nodes
                .iter()
                .filter(|node| self.people.node_visible(node))
                .map(|node| node.id.as_str())
                .collect::<HashSet<_>>();
            self.people
                .node_focus
                .retain(|id, _| visible.contains(id.as_str()));
            for id in &visible {
                self.people
                    .node_focus
                    .entry((*id).to_owned())
                    .or_insert_with(|| cx.focus_handle().tab_stop(true));
            }
            let edges = self.people.graph_edges(view, &visible);
            self.people.avatars = view
                .nodes
                .iter()
                .filter_map(|node| {
                    library
                        .asset_path(&node.avatar_url)
                        .map(|path| (node.id.clone(), path))
                })
                .collect();
            self.people.simulation.reconcile(
                (view.width, view.height),
                view.nodes
                    .iter()
                    .filter(|node| visible.contains(node.id.as_str())),
                edges
                    .into_iter()
                    .map(|(from, to, edge)| (from, to, edge.kind)),
            );
            self.people.simulation_key = Some(key);
        }
        self.people.focused_node = window
            .focused(cx)
            .filter(|_| self.people.graph_focus.contains_focused(window, cx));
        if self.people.simulation_running && self.people.simulation.active() {
            let grabbed = match self.people.drag.as_ref().map(|drag| &drag.target) {
                Some(DragTarget::Node { id, x, y }) => Some((id.as_str(), *x, *y)),
                _ => None,
            };
            self.people.simulation.step(&self.people.pins, grabbed);
            if self.people.simulation.active() {
                window.request_animation_frame();
            }
        }
        if self.people.auto_fit {
            let framed = self.people.fit_graph();
            if (!framed && self.people.graph_scroll.bounds().size.width <= px(0.))
                || self.people.simulation_running && self.people.simulation.active()
            {
                window.request_animation_frame();
            } else {
                self.people.auto_fit = false;
            }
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
        self.people.zoom = (previous * factor).clamp(0.15, 1.8);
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
        cx.notify();
        true
    }

    pub(super) fn clear_person_selection(&mut self) {
        self.people.selected = None;
        self.people.centering = None;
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

    /// Opens a search result by its source note ID in the current People view.
    pub(super) fn open_person_profile(&mut self, note_id: &str, cx: &mut Context<Self>) -> bool {
        let Some(id) = self
            .library_state
            .snapshot()
            .and_then(|library| library.relationship_views())
            .and_then(|graph| graph.views.get(self.people.grouping))
            .and_then(|view| view.nodes.iter().find(|node| node.note_id == note_id))
            .map(|node| node.id.clone())
        else {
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
        if mode == Mode::Split {
            self.people.set_grouping("known_from");
        }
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
            "people-view-selection",
            modes
                .iter()
                .position(|(choice, _, _)| *choice == self.people.mode)
                .unwrap_or_default(),
            modes.map(|(choice, id, label)| {
                super::controls::toolbar_button(id)
                    .accessibility_label(id)
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_people_mode(choice, cx)))
            }),
        )
    }

    pub(super) fn render_people(&self, library: &AppSnapshot, cx: &mut Context<Self>) -> Div {
        let Some(view) = library
            .relationship_views()
            .and_then(|graph| graph.views.get(self.people.grouping))
        else {
            return div()
                .p_6()
                .child("The relationship graph could not be loaded.");
        };
        if self.people.mode == Mode::Map {
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .px_4()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(LINE))
                        .child(self.people_view_tabs(cx)),
                )
                .child(self.render_people_map(library, view, cx));
        }
        let hierarchy = self.people.mode == Mode::Hierarchy
            || (self.people.mode == Mode::Split && self.people.browser == Browser::Tree);
        let index = RelationshipIndex::new(view, hierarchy, self.people.selected.as_deref());
        let query = self.people.search.read(cx).text().trim().to_lowercase();
        let people = model::people(view, &self.people.excluded, &query);
        let selected = self
            .people
            .selected
            .as_deref()
            .and_then(|id| index.nodes.get(id).copied());
        if self.people.mode == Mode::Graph {
            return self.render_graph_workspace(view, &index, &query, selected, cx);
        }
        let mode = self.people.mode;
        let browser = self.people.browser;
        let main = match (mode, browser) {
            (Mode::Graph, _) | (Mode::Split, Browser::Graph) => {
                self.render_people_graph(view, &index, &query, false, cx)
            }
            (Mode::Split, Browser::List) => self.render_people_list(&people, cx),
            _ => self.render_people_hierarchy(&index, &people, !query.is_empty(), cx),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                self.document_drag_source(
                    div()
                        .id("people-toolbar")
                        .debug_selector(|| "people-toolbar".into()),
                    cx,
                )
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(rgb(LINE))
                .child(self.people_view_tabs(cx)),
            )
            .when(mode == Mode::Split, |workspace| {
                workspace.child(
                    div()
                        .flex()
                        .gap_2()
                        .px_4()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(LINE))
                        .children(
                            [
                                (Browser::Tree, "Tree"),
                                (Browser::List, "List"),
                                (Browser::Graph, "Graph"),
                            ]
                            .map(|(choice, label)| {
                                people_button(label, label, browser == choice).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        this.people.browser = choice;
                                        this.people.auto_fit = true;
                                        if choice != Browser::Graph {
                                            this.people.set_grouping("known_from");
                                        }
                                        cx.notify();
                                    }),
                                )
                            }),
                        ),
                )
            })
            .child(
                div()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .flex_1()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_h_0()
                            .min_w_0()
                            .when(mode == Mode::Split && browser != Browser::Graph, |pane| {
                                pane.w(px(310.)).flex_none()
                            })
                            .when(mode != Mode::Split || browser == Browser::Graph, |pane| {
                                pane.flex_1()
                            })
                            .child(main),
                    )
                    .map(|workspace| {
                        if self.people.editor.is_some()
                            || (mode == Mode::Split && browser != Browser::Graph)
                        {
                            return workspace
                                .child(self.render_person_profile(library, &index, selected, cx));
                        }
                        let profile = selected.map(|node| {
                            self.render_person_profile(library, &index, Some(node), cx)
                        });
                        workspace.child(super::motion::inspector(
                            "people-profile",
                            PROFILE_WIDTH,
                            NAV,
                            profile,
                        ))
                    }),
            )
    }

    fn render_people_filters(&self, view: &RelationshipView, cx: &mut Context<Self>) -> Div {
        let is_graph = self.people.mode == Mode::Graph
            || (self.people.mode == Mode::Split && self.people.browser == Browser::Graph);
        let category_ids = view
            .categories
            .iter()
            .map(|category| category.id.clone())
            .collect::<HashSet<_>>();
        let panel = self.people.phone_view.is_none();
        let mut filters = div()
            .flex()
            .gap_2()
            .py_2()
            .when(panel, |section| {
                section.flex_col().child(sidebar_label("Group by"))
            })
            .when(!panel, |section| {
                section
                    .flex_wrap()
                    .px_4()
                    .border_b_1()
                    .border_color(rgb(LINE))
            })
            .child(div().flex().gap_1().children(
                [("known_from", "Known from"), ("relation", "Relation")].map(|(key, label)| {
                    Button::new(label)
                        .ghost()
                        .label(label)
                        .when(panel, |button| button.small())
                        .when(self.people.grouping == key, |button| {
                            button.bg(rgb(ACTIVE)).text_color(rgb(ACCENT_HOVER))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.people.set_grouping(key);
                            cx.notify();
                        }))
                }),
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .when(panel, |row| {
                        row.child(sidebar_label("Visible groups").mt_0())
                    })
                    .child(
                        Button::new("people-all-categories")
                            .ghost()
                            .when(panel, |button| button.small())
                            .label(if self.people.excluded.is_empty() {
                                "Hide all"
                            } else {
                                "Show all"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.people.excluded.is_empty() {
                                    this.people.excluded.clone_from(&category_ids);
                                } else {
                                    this.people.excluded.clear();
                                }
                                this.people.filter_revision += 1;
                                cx.notify();
                            })),
                    ),
            )
            .children(view.categories.iter().map(|category| {
                let key = category.id.clone();
                Checkbox::new(SharedString::from(format!("people-filter-{key}")))
                    .when(panel, |filter| filter.mx_2())
                    .checked(!self.people.excluded.contains(&key))
                    .accessibility_label(category.label.clone())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .size(px(7.))
                                    .rounded_full()
                                    .bg(rgb(parse_color(&category.color))),
                            )
                            .child(category.label.clone()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        toggle(&mut this.people.excluded, &key);
                        this.people.filter_revision += 1;
                        cx.notify();
                    }))
            }));
        if is_graph {
            if panel {
                filters = filters.child(sidebar_label("Connections"));
            }
            for (label, flag) in [
                ("Show hierarchy", PeopleFlag::Connections),
                ("Show departments", PeopleFlag::Departments),
                ("Person relations", PeopleFlag::Relations),
                ("Note links", PeopleFlag::Links),
            ] {
                let selected_kind = self
                    .people
                    .selected
                    .as_ref()
                    .and_then(|id| view.nodes.iter().find(|node| node.id == *id))
                    .map(|node| node.kind);
                filters = filters.child(
                    Checkbox::new(label)
                        .when(panel, |filter| filter.mx_2())
                        .label(label)
                        .checked(flag.get(&self.people))
                        .on_click(cx.listener(move |this, checked, _, cx| {
                            *flag.get_mut(&mut this.people) = *checked;
                            if !checked
                                && matches!(
                                    (flag, selected_kind),
                                    (
                                        PeopleFlag::Connections,
                                        Some(Kind::Category | Kind::Company | Kind::Department)
                                    ) | (PeopleFlag::Departments, Some(Kind::Department))
                                )
                            {
                                this.people.selected = None;
                            }
                            this.people.filter_revision += 1;
                            cx.notify();
                        })),
                );
            }
        }
        filters
    }

    fn render_people_graph(
        &self,
        view: &RelationshipView,
        index: &RelationshipIndex<'_>,
        query: &str,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let visible = view
            .nodes
            .iter()
            .filter(|node| self.people.node_visible(node))
            .map(|node| node.id.as_str())
            .collect::<HashSet<_>>();
        let scale = self.people.zoom;
        let selected = self.people.selected.as_deref();
        let edges = self.people.graph_edges(view, &visible);
        let edge_count = edges.len();
        let focus = self
            .people
            .hovered
            .as_deref()
            .filter(|id| visible.contains(id))
            .or(selected.filter(|id| visible.contains(id)));
        let matches = view
            .nodes
            .iter()
            .filter(|node| !query.is_empty() && matches_query(node, query))
            .map(|node| node.id.as_str())
            .collect::<HashSet<_>>();
        let mut neighbors = HashSet::new();
        let mut lines = BTreeMap::new();
        for (source, target, edge) in edges {
            let (Some(from), Some(to)) = (index.nodes.get(source), index.nodes.get(target)) else {
                continue;
            };
            if Some(source) == focus {
                neighbors.insert(target);
            }
            if Some(target) == focus {
                neighbors.insert(source);
            }
            let active = Some(source) == focus || Some(target) == focus;
            let style = presentation::edge_style(
                edge,
                active,
                focus.is_some(),
                matches.contains(source) || matches.contains(target),
            );
            let (x1, y1) = self.people.graph_position(from);
            let (x2, y2) = self.people.graph_position(to);
            lines.entry(style).or_insert_with(Vec::new).push((
                x1 * scale,
                y1 * scale,
                x2 * scale,
                y2 * scale,
            ));
        }
        let width = px(view.width * scale);
        let height = px(view.height * scale);
        let extent = (view.width, view.height);
        let touch_targets = view
            .nodes
            .iter()
            .filter(|node| visible.contains(node.id.as_str()))
            .map(|node| {
                let (x, y) = self.people.graph_position(node);
                let radius = simulation::node_radius(node.kind) * scale;
                touch::NodeTarget {
                    #[cfg(all(target_os = "ios", not(test)))]
                    id: node.id.clone(),
                    center: point(px(x * scale), px(y * scale)),
                    reach: px(radius.max(8.)),
                }
            })
            .collect();
        #[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
        let pinch_owner = cx.entity().downgrade();
        let edge_canvas = canvas(
            move |_, _window, _cx| {
                #[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
                super::canvas::listen_magnify(pinch_owner.clone(), _window, _cx);
            },
            move |bounds, (), window, _| {
                for (style, group) in lines {
                    let mut path = PathBuilder::stroke(px(f32::from(style.width) / 100.));
                    for (x1, y1, x2, y2) in group {
                        presentation::line(
                            &mut path,
                            bounds.origin,
                            (x1, y1),
                            (x2, y2),
                            style.dashed,
                        );
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, gpui::rgba(style.color));
                    }
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .w(width)
        .h(height);
        let graph = div()
            .absolute()
            .left(self.people.graph_origin.x)
            .top(self.people.graph_origin.y)
            .w(width)
            .h(height)
            .child(edge_canvas)
            .children(
                view.nodes
                    .iter()
                    .filter(|node| visible.contains(node.id.as_str()))
                    .map(|node| {
                        let id = node.id.clone();
                        let drag_id = id.clone();
                        let (x, y) = self.people.graph_position(node);
                        let radius = simulation::node_radius(node.kind) * scale;
                        let handle = self.people.node_focus.get(&id);
                        let focused =
                            handle.is_some() && self.people.focused_node.as_ref() == handle;
                        let active = focused || Some(node.id.as_str()) == focus;
                        let searched = matches.contains(node.id.as_str());
                        let neighbor = neighbors.contains(node.id.as_str());
                        let faded = focus.is_some() && !active && !neighbor;
                        let hover_id = id.clone();
                        let target = div()
                            .id(SharedString::from(format!("people-graph-node-{id}")))
                            .role(gpui::Role::Button)
                            .aria_label(node.label.clone())
                            .when_some(handle, |mark, handle| mark.track_focus(handle))
                            .size(px((radius * 2.).max(16.)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .focus(|mark| mark.border_1().border_color(rgb(ACCENT_HOVER)))
                            .on_hover(cx.listener(move |this, over, _, cx| {
                                if *over {
                                    this.people.hovered = Some(hover_id.clone());
                                } else if this.people.hovered.as_ref() == Some(&hover_id) {
                                    this.people.hovered = None;
                                }
                                cx.notify();
                            }))
                            .child(presentation::marker(
                                node,
                                radius,
                                active,
                                searched,
                                faded,
                                self.people.avatars.get(&id),
                            ))
                            .when(
                                active
                                    || searched
                                    || neighbor
                                    || scale >= presentation::label_threshold(node.kind),
                                |mark| {
                                    mark.child(
                                        presentation::label(
                                            node,
                                            radius,
                                            faded,
                                            active || searched || neighbor,
                                        )
                                        .when(
                                            focused,
                                            |label| {
                                                label
                                                    .debug_selector(|| "focused-graph-label".into())
                                            },
                                        ),
                                    )
                                },
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                    this.people.graph_focus.focus(window, cx);
                                    this.people.auto_fit = false;
                                    this.people.centering = None;
                                    this.people.drag = Some(GraphDrag {
                                        start: event.position,
                                        target: DragTarget::Node {
                                            id: drag_id.clone(),
                                            x,
                                            y,
                                        },
                                    });
                                }),
                            )
                            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                                if event.click_count() == 2 {
                                    this.people.pins.remove(&id);
                                    this.people.simulation.reheat();
                                }
                                this.select_relationship(&id, cx);
                                cx.notify();
                            }));
                        div()
                            .absolute()
                            .left(px(x * scale - radius.max(8.)))
                            .top(px(y * scale - radius.max(8.)))
                            .child(self.relationship_item_menu(target, node, true, cx))
                    }),
            );
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .flex_1()
            .child(
                div()
                    .id("people-graph-scroller")
                    .key_context("CastlePeopleGraph")
                    .track_focus(&self.people.graph_focus)
                    .on_action(cx.listener(|this, _: &TogglePeopleSimulation, _, cx| {
                        this.toggle_people_simulation(cx)
                    }))
                    .on_action(
                        cx.listener(|this, _: &FitPeopleGraph, _, cx| this.fit_people_graph(cx)),
                    )
                    .on_action(cx.listener(|this, _: &ZoomInPeopleGraph, _, cx| {
                        this.zoom_people_graph(1.2, cx)
                    }))
                    .on_action(cx.listener(|this, _: &ZoomOutPeopleGraph, _, cx| {
                        this.zoom_people_graph(0.84, cx)
                    }))
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .bg(rgb(presentation::BACKGROUND))
                    .child(presentation::grid())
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
                            this.zoom_people_graph_at(
                                (amount * 0.006).exp().clamp(0.75, 1.33),
                                anchor,
                                cx,
                            );
                            cx.stop_propagation();
                        }
                    }))
                    .track_scroll(&self.people.graph_scroll)
                    .child(graph),
            )
            .when(!compact, |page| {
                page.child(self.render_people_graph_footer(visible.len(), edge_count))
                    .child(self.graph_tool_strip(cx))
            })
            .into_any_element()
    }

    fn render_people_graph_footer(&self, nodes: usize, edges: usize) -> Div {
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_4()
            .py_2()
            .border_t_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(format!("{nodes} nodes   ·   {edges} edges")),
            )
            .child(muted(if !self.people.simulation_running {
                "Layout paused"
            } else if self.people.simulation.active() {
                "Layout running"
            } else {
                "Layout settled"
            }))
    }

    fn render_people_list(
        &self,
        nodes: &[&RelationshipNode],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("people-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_3()
            .when(nodes.is_empty(), |list| {
                list.child(muted("No matching people"))
            })
            .children(
                nodes
                    .iter()
                    .map(|node| div().mb_1().child(self.person_row(node, &node.id, cx))),
            )
            .into_any_element()
    }

    fn render_people_hierarchy(
        &self,
        index: &RelationshipIndex<'_>,
        people: &[&RelationshipNode],
        searching: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let matches = people
            .iter()
            .map(|node| node.id.as_str())
            .collect::<HashSet<_>>();
        div()
            .id("people-hierarchy")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_3()
            .when(matches.is_empty(), |tree| {
                tree.child(muted("No matching people"))
            })
            .children(
                index.children_of("root:owner").iter().filter_map(|node| {
                    self.hierarchy_branch(index, node, &matches, "", searching, cx)
                }),
            )
            .into_any_element()
    }

    fn hierarchy_branch(
        &self,
        index: &RelationshipIndex<'_>,
        node: &RelationshipNode,
        matches: &HashSet<&str>,
        parent: &str,
        searching: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let path = format!("{parent}/{}", node.id);
        if node.kind == Kind::Person {
            return matches
                .contains(node.id.as_str())
                .then(|| div().child(self.person_row(node, &path, cx)));
        }
        let children = index
            .children_of(&node.id)
            .iter()
            .filter_map(|child| self.hierarchy_branch(index, child, matches, &path, searching, cx))
            .collect::<Vec<_>>();
        if children.is_empty() {
            return None;
        }
        let expanded = searching || !self.people.collapsed.contains(&path);
        let group = path.clone();
        let id = node.id.clone();
        Some(
            div()
                .mb_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new(format!("people-expand-{path}"))
                                .ghost()
                                .small()
                                .w(px(28.))
                                .p_0()
                                .bg(rgb(PANEL))
                                .accessibility_label(node.label.clone())
                                .aria_expanded(expanded)
                                .child(motion::disclosure(expanded, 12, TEXT_SECONDARY))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    toggle(&mut this.people.collapsed, &group);
                                    cx.notify();
                                })),
                        )
                        .child(
                            people_button(
                                SharedString::from(format!("people-group-{path}")),
                                node.label.clone(),
                                self.people.selected.as_deref() == Some(&id),
                            )
                            .on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.select_relationship(&id, cx)
                                }),
                            ),
                        ),
                )
                .when(expanded, |branch| {
                    branch.child(
                        div()
                            .ml_3()
                            .pl_2()
                            .border_l_1()
                            .border_color(rgb(LINE))
                            .children(children),
                    )
                }),
        )
    }

    fn person_row(
        &self,
        node: &RelationshipNode,
        path: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = node.id.clone();
        let target = people_button(
            SharedString::from(format!("people-row-{path}")),
            node.label.clone(),
            self.people.selected.as_deref() == Some(&id),
        )
        .w_full()
        .justify_between()
        .gap_2()
        .child(
            div()
                .truncate()
                .text_xs()
                .text_color(rgb(MUTED))
                .child(node.alignment_label.clone()),
        )
        .on_click(cx.listener(move |this, _, _, cx| this.select_relationship(&id, cx)));
        self.relationship_item_menu(target, node, false, cx)
    }

    fn render_person_profile(
        &self,
        library: &AppSnapshot,
        index: &RelationshipIndex<'_>,
        selected: Option<&RelationshipNode>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(editor) = &self.people.editor {
            return self.render_person_editor(editor, cx).into_any_element();
        }
        let Some(node) = selected else {
            return div()
                .flex_1()
                .p_5()
                .border_l_1()
                .border_color(rgb(LINE))
                .child(muted("Select a person"))
                .into_any_element();
        };
        let note = library
            .note_by_id(&node.note_id)
            .or_else(|| library.note_by_route(&node.href));
        let header_avatar = library.asset_path(&node.avatar_url);
        let body = self.person_profile_body(library, index, node, cx);
        let profile = div()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .border_l_1()
            .border_color(rgb(LINE))
            .bg(rgb(NAV))
            .when(
                self.people.mode == Mode::Split && self.people.browser != Browser::Graph,
                |pane| pane.flex_1(),
            )
            .when(
                self.people.mode != Mode::Split || self.people.browser == Browser::Graph,
                |pane| pane.w(px(PROFILE_WIDTH)).flex_none(),
            )
            .child(
                self.document_drag_source(div().id("person-header"), cx)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .when_some(header_avatar, |row, path| {
                                row.child(img(path).size(px(44.)).rounded_full())
                            })
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::BOLD)
                                    .child(node.label.clone()),
                            ),
                    )
                    .when_some(note, |header, note| {
                        let id = note.id.clone();
                        let profile_id = id.clone();
                        let profile_name = node.label.clone();
                        header.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_2()
                                .when(
                                    node.kind == Kind::Person && self.client.is_some(),
                                    |actions| {
                                        actions.child(
                                            people_button(
                                                "person-edit-profile",
                                                "Edit profile",
                                                true,
                                            )
                                            .on_click(
                                                cx.listener(move |this, _, window, cx| {
                                                    this.open_person_editor(
                                                        profile_id.clone(),
                                                        profile_name.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                }),
                                            ),
                                        )
                                    },
                                )
                                .child(
                                    people_button("person-open-note", "Open note", false).on_click(
                                        cx.listener(move |this, _, window, cx| {
                                            this.navigate(Route::Note(id.clone()), cx);
                                            this.focus_shell(window, cx);
                                        }),
                                    ),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .id("person-profile-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.people.profile_scroll)
                    .p_4()
                    .child(body),
            );
        if self.people.mode == Mode::Split && self.people.browser != Browser::Graph {
            super::motion::floating_panel("profile-in", profile.relative(), px(0.))
                .into_any_element()
        } else {
            profile.into_any_element()
        }
    }

    fn person_profile_body(
        &self,
        library: &AppSnapshot,
        index: &RelationshipIndex<'_>,
        node: &RelationshipNode,
        cx: &mut Context<Self>,
    ) -> Div {
        let note = library
            .note_by_id(&node.note_id)
            .or_else(|| library.note_by_route(&node.href));
        let mut contacts = index
            .peers
            .iter()
            .filter_map(|id| index.nodes.get(id).copied())
            .filter(|node| node.kind == Kind::Person)
            .collect::<Vec<_>>();
        contacts.sort_by(|left, right| castle_runtime::locale_compare(&left.label, &right.label));
        let mut events = library
            .calendar_events
            .iter()
            .filter(|event| {
                event
                    .people
                    .iter()
                    .any(|person| person.note_id == node.note_id)
            })
            .collect::<Vec<_>>();
        events.sort_by(|left, right| right.date.cmp(&left.date));
        let fields = [
            ("Relationship", node.relation_label.as_str()),
            ("Alignment", node.alignment_label.as_str()),
            ("Known from", node.known_from_label.as_str()),
            ("Department", node.department_label.as_str()),
            ("Status", node.status.as_str()),
        ];
        let mut body = div()
            .flex()
            .flex_col()
            .gap_4()
            .when_some(
                note.filter(|note| {
                    !note.excerpt.is_empty() && note.excerpt != castle_runtime::NO_EXCERPT
                }),
                |body, note| {
                    body.child(profile_section("Overview").child(muted(note.excerpt.clone())))
                },
            )
            .child(
                profile_section("Details")
                    .children(
                        fields
                            .into_iter()
                            .filter(|(_, value)| !value.is_empty())
                            .map(|(key, value)| profile_field(key, value.to_owned())),
                    )
                    .child(profile_field("Connections", index.peers.len().to_string()))
                    .child(profile_field("Note links", index.note_links.to_string()))
                    .when_some(note, |details, note| {
                        details.child(profile_field(
                            "Updated",
                            note.modified_at
                                .get(..10)
                                .unwrap_or(&note.modified_at)
                                .to_owned(),
                        ))
                    }),
            );
        if !node.locations.is_empty() {
            body = body.child(profile_section("Locations").children(
                node.locations.iter().enumerate().map(|(index, location)| {
                    self.person_location_link(
                        index,
                        format!("{} · {}", location.label, location.address),
                        &location.maps_url,
                        cx,
                    )
                }),
            ));
        } else if !node.location.is_empty() {
            body = body.child(profile_section("Location").child(self.person_location_link(
                0,
                node.location.clone(),
                &node.maps_url,
                cx,
            )));
        }
        let profile_note = profile_section("Notes");
        let preview = match note.and_then(|note| {
            library
                .note_content(&note.id)
                .map(|content| (&note.id, content))
        }) {
            Some((id, content)) if !content.content.trim().is_empty() => profile_note.children(
                markdown::parse(&content.content)
                    .into_iter()
                    .enumerate()
                    .map(|(index, block)| {
                        div()
                            .id(("person-markdown-block", index))
                            .child(self.render_markdown_block(block, index, None, id, library, cx))
                    }),
            ),
            Some(_) => profile_note.child(muted("This note is empty.")),
            None if note.is_some() => {
                profile_note.child(muted("This person’s note could not be loaded."))
            }
            None => profile_note.child(muted("No note is linked.")),
        };
        body.child(preview)
            .when(!contacts.is_empty(), |body| {
                body.child(
                    profile_section("Connected people").children(contacts.into_iter().map(
                        |contact| self.person_row(contact, &format!("related-{}", contact.id), cx),
                    )),
                )
            })
            .when(!events.is_empty(), |body| {
                body.child(profile_section("Related events").children(
                    events.into_iter().take(4).map(|event| {
                        let id = event.note_id.clone();
                        people_button(
                            SharedString::from(format!("person-event-{}", event.id)),
                            event.title.clone(),
                            false,
                        )
                        .justify_between()
                        .gap_2()
                        .child(muted(format!("{} · {}", event.date, event.start_time)))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.navigate(Route::Note(id.clone()), cx);
                                this.focus_shell(window, cx);
                            },
                        ))
                    }),
                ))
            })
    }

    fn person_location_link(
        &self,
        index: usize,
        title: String,
        raw_url: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Ok(url) = Url::parse(raw_url)
            && matches!(url.scheme(), "http" | "https")
        {
            people_button(("people-location", index), title, false)
                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(url.as_str())))
                .into_any_element()
        } else {
            muted(title).into_any_element()
        }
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

fn people_button(
    id: impl Into<gpui::ElementId>,
    label: impl gpui::IntoElement,
    selected: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .tab_index(0)
        .cursor_pointer()
        .flex()
        .items_center()
        .px_2()
        .py_1()
        .rounded_sm()
        .text_sm()
        .bg(rgb(if selected { ACTIVE } else { PANEL }))
        .text_color(rgb(if selected {
            ACCENT_HOVER
        } else {
            TEXT_SECONDARY
        }))
        .hover(|item| item.bg(rgb(HOVER)))
        .focus(|item| item.bg(rgb(HOVER)))
        .child(label)
}

fn profile_section(label: &'static str) -> Div {
    div().flex().flex_col().gap_2().child(
        div()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .child(label),
    )
}

fn profile_field(label: &'static str, detail: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_start()
        .justify_between()
        .gap_3()
        .child(muted(label).flex_none())
        .child(
            div()
                .text_xs()
                .text_color(rgb(TEXT_SECONDARY))
                .child(detail.into()),
        )
}

fn muted(text: impl Into<SharedString>) -> Div {
    div().text_sm().text_color(rgb(MUTED)).child(text.into())
}
