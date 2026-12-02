mod context_menu;
mod editor;
mod map;
mod model;
mod phone;
mod simulation;
pub(super) use editor::LeavePersonEditor;

use std::collections::{BTreeMap, HashMap, HashSet};

use castle_runtime::{
    AppSnapshot, RelationshipEdge, RelationshipEdgeKind as Edge, RelationshipNode,
    RelationshipNodeKind as Kind, RelationshipView,
};
use gpui::{
    AnyElement, Context, Div, Entity, FocusHandle, FontWeight, MouseButton, MouseDownEvent,
    MouseMoveEvent, PathBuilder, Pixels, Point, ScrollEvent, ScrollHandle, ScrollSource,
    SharedString, Stateful, Window, canvas, div, img, point, prelude::*, px, rgb,
};
use url::Url;

use super::{
    CastleApp,
    actions::{
        FitPeopleGraph, OpenSelected, TogglePeopleSimulation, ZoomInPeopleGraph, ZoomOutPeopleGraph,
    },
    markdown,
    text_input::{TextInput, TextInputKind},
};
use crate::{route::Route, theme::*};
use model::{RelationshipIndex, matches_query, visible_category};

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
    /// Space before the graph, so a graph smaller than its viewport can be
    /// centered where a scroll offset cannot reach.
    graph_pad: Point<Pixels>,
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
    pub(super) fn new(on_phone: bool, cx: &mut Context<CastleApp>) -> Self {
        let search = cx.new(|cx| {
            let input = TextInput::new(cx, TextInputKind::PeopleSearch, "Search people");
            if on_phone { input.fill_width() } else { input }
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
            phone_view: on_phone.then_some(phone::PhoneView::Contacts),
            phone_profile: false,
            phone_list_scroll: ScrollHandle::new(),
            auto_fit: false,
            graph_pad: Point::default(),
        }
    }

    pub(super) fn reset(&mut self, cx: &mut Context<CastleApp>) {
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
        self.graph_pad = Point::default();
        self.profile_scroll = ScrollHandle::new();
        self.zoom = 0.62;
        self.editor = None;
        self.map.reset();
        if self.phone_view.is_some() {
            self.phone_view = Some(phone::PhoneView::Contacts);
        }
        self.phone_profile = false;
        self.phone_list_scroll = ScrollHandle::new();
        self.auto_fit = false;
    }

    fn set_grouping(&mut self, grouping: &'static str) {
        self.grouping = grouping;
        self.excluded.clear();
        self.collapsed.clear();
        self.reset_simulation();
        self.drag = None;
    }

    fn reset_simulation(&mut self) {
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

    /// Frames the laid-out graph in its viewport; returns whether it could.
    fn fit_graph(&mut self) -> bool {
        let Some(((left, top), (right, bottom))) = self.simulation.extent(&self.pins) else {
            return false;
        };
        let size = self.graph_scroll.bounds().size;
        let width = f32::from(size.width);
        let height = f32::from(size.height);
        if width < 1. || height < 1. {
            return false;
        }
        // Labels sit to the right of their dots and keep their size at any
        // zoom, so leave room for them beside the rightmost nodes.
        const LABEL: f32 = 110.;
        let scale = ((width - 40. - LABEL).max(40.) / (right - left).max(64.))
            .min((height - 72.).max(40.) / (bottom - top).max(64.))
            .clamp(0.15, 1.8);
        self.zoom = scale;
        self.set_graph_origin(point(
            px((width - LABEL) / 2. - (left + right) * 0.5 * scale),
            px(height / 2. - (top + bottom) * 0.5 * scale),
        ));
        true
    }

    /// Places the graph's top-left corner in the viewport, padding the graph
    /// where scrolling alone cannot move it right or down.
    fn set_graph_origin(&mut self, origin: Point<Pixels>) {
        self.graph_pad = point(origin.x.max(px(0.)), origin.y.max(px(0.)));
        self.graph_scroll
            .set_offset(point(origin.x.min(px(0.)), origin.y.min(px(0.))));
    }

    fn graph_origin(&self) -> Point<Pixels> {
        self.graph_scroll.offset() + self.graph_pad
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
    pub(super) fn animate_people_graph(&mut self, window: &mut Window) {
        if self.route != Route::RelationshipGraph
            || !self.people.graph_visible()
            || self.library_chooser_visible
            || self.library_state.error().is_some()
            || self.search_palette.is_some()
        {
            return;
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
            let edges = self.people.graph_edges(view, &visible);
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
            if !framed || self.people.simulation_running && self.people.simulation.active() {
                window.request_animation_frame();
            } else {
                self.people.auto_fit = false;
            }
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
        let previous = self.people.zoom;
        self.people.zoom = (previous * factor).clamp(0.15, 1.8);
        let ratio = self.people.zoom / previous;
        let old = self.people.graph_origin();
        self.people.set_graph_origin(point(
            anchor.x + (old.x - anchor.x) * ratio,
            anchor.y + (old.y - anchor.y) * ratio,
        ));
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

    fn select_relationship(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.people.selected.as_deref() == Some(id)
            || !self.leave_person_editor(LeavePersonEditor::Select(id.to_owned()), cx)
        {
            return;
        }
        self.people.selected = Some(id.to_owned());
        self.people.profile_scroll = ScrollHandle::new();
        cx.notify();
    }

    fn set_people_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if mode == self.people.mode {
            return;
        }
        if !self.leave_person_editor(LeavePersonEditor::View(mode), cx) {
            return;
        }
        self.people.mode = mode;
        if mode == Mode::Split {
            self.people.set_grouping("known_from");
        }
        self.people.map.end_drag();
        cx.notify();
    }

    fn people_view_tabs(&self, cx: &mut Context<Self>) -> Vec<gpui::Stateful<Div>> {
        [
            (Mode::Split, "Split view"),
            (Mode::Hierarchy, "Hierarchy view"),
            (Mode::Graph, "Graph view"),
            (Mode::Map, "Map"),
        ]
        .into_iter()
        .map(|(choice, label)| {
            people_button(label, label, self.people.mode == choice)
                .on_click(cx.listener(move |this, _, _, cx| this.set_people_mode(choice, cx)))
        })
        .collect()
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
                        .children(self.people_view_tabs(cx)),
                )
                .child(self.render_people_map(view, cx));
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
        let search_match = (!query.is_empty())
            .then(|| {
                if self.people.mode == Mode::Graph {
                    view.nodes
                        .iter()
                        .find(|node| self.people.node_visible(node) && matches_query(node, &query))
                } else {
                    people.first().copied()
                }
            })
            .flatten()
            .map(|node| {
                let (x, y) = self.people.graph_position(node);
                (node.id.clone(), x, y)
            });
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
                div()
                    .id("people-toolbar")
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .on_action(cx.listener(move |this, _: &OpenSelected, _, cx| {
                        if let Some((id, x, y)) = &search_match {
                            this.select_relationship(id, cx);
                            if this.people.mode == Mode::Graph
                                || this.people.browser == Browser::Graph
                            {
                                let scale = this.people.zoom;
                                let viewport = this.people.graph_scroll.bounds().size;
                                this.people.set_graph_origin(point(
                                    viewport.width / 2. - px(x * scale),
                                    viewport.height / 2. - px(y * scale),
                                ));
                            }
                        }
                    }))
                    .children(self.people_view_tabs(cx))
                    .child(div().flex_1())
                    .when(mode == Mode::Graph, |toolbar| {
                        toolbar.child(
                            people_button("people-controls", "Filters", self.people.controls_open)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.people.controls_open = !this.people.controls_open;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(self.people.search.clone())
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(format!("{} people", people.len())),
                    )
                    .child(
                        people_button("people-open-sources", "People notes", false).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.navigate(Route::from_path("/browse/people", |_| None), cx);
                                this.focus_shell(window, cx);
                            }),
                        ),
                    ),
            )
            .when(
                mode != Mode::Graph || self.people.controls_open,
                |workspace| workspace.child(self.render_people_filters(view, cx)),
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
                    .when(
                        mode == Mode::Split || selected.is_some() || self.people.editor.is_some(),
                        |workspace| {
                            workspace
                                .child(self.render_person_profile(library, &index, selected, cx))
                        },
                    ),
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
        let mut filters = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(rgb(LINE))
            .children(
                [("known_from", "Known from"), ("relation", "Relationship")].map(|(key, label)| {
                    people_button(label, label, self.people.grouping == key).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.people.set_grouping(key);
                            cx.notify();
                        },
                    ))
                }),
            )
            .child(
                people_button(
                    "people-all-categories",
                    "All groups",
                    self.people.excluded.is_empty(),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.people.excluded.is_empty() {
                        this.people.excluded.clone_from(&category_ids);
                    } else {
                        this.people.excluded.clear();
                    }
                    this.people.filter_revision += 1;
                    cx.notify();
                })),
            )
            .children(view.categories.iter().map(|category| {
                let key = category.id.clone();
                people_button(
                    SharedString::from(format!("people-filter-{key}")),
                    category.label.clone(),
                    !self.people.excluded.contains(&key),
                )
                .border_l_2()
                .border_color(rgb(parse_color(&category.color)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    toggle(&mut this.people.excluded, &key);
                    this.people.filter_revision += 1;
                    cx.notify();
                }))
            }));
        if is_graph {
            for (label, flag) in [
                ("Connections", PeopleFlag::Connections),
                ("Departments", PeopleFlag::Departments),
                ("Person relations", PeopleFlag::Relations),
                ("Note links", PeopleFlag::Links),
            ] {
                filters = filters.child(
                    people_button(label, label, flag.get(&self.people)).on_click(cx.listener(
                        move |this, _, _, cx| {
                            let value = flag.get_mut(&mut this.people);
                            *value = !*value;
                            this.people.filter_revision += 1;
                            cx.notify();
                        },
                    )),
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
        let mut lines = BTreeMap::<(bool, u32), Vec<_>>::new();
        for (source, target, edge) in self.people.graph_edges(view, &visible) {
            let (Some(from), Some(to)) = (index.nodes.get(source), index.nodes.get(target)) else {
                continue;
            };
            let active = Some(source) == selected || Some(target) == selected;
            let color = if edge.color.is_empty() {
                if active { ACCENT_HOVER } else { LINE }
            } else {
                parse_color(&edge.color)
            };
            let (x1, y1) = self.people.graph_position(from);
            let (x2, y2) = self.people.graph_position(to);
            lines.entry((active, color)).or_default().push((
                x1 * scale,
                y1 * scale,
                x2 * scale,
                y2 * scale,
            ));
        }
        let width = px(view.width * scale);
        let height = px(view.height * scale);
        #[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
        let pinch_owner = cx.entity().downgrade();
        let edge_canvas = canvas(
            move |_, _window, _cx| {
                #[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
                super::canvas::listen_magnify(pinch_owner.clone(), _window, _cx);
            },
            move |bounds, (), window, _| {
                for ((active, color), group) in lines {
                    let mut path = PathBuilder::stroke(px(if active { 2. } else { 1. }));
                    for (x1, y1, x2, y2) in group {
                        path.move_to(bounds.origin + point(px(x1), px(y1)));
                        path.line_to(bounds.origin + point(px(x2), px(y2)));
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgb(color));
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
            .relative()
            .flex_none()
            .ml(self.people.graph_pad.x)
            .mt(self.people.graph_pad.y)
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
                        let radius = (simulation::node_radius(node.kind) * scale).clamp(3., 22.);
                        let active = Some(node.id.as_str()) == selected;
                        let highlight = !query.is_empty() && matches_query(node, query);
                        let target = div()
                            .id(SharedString::from(format!("people-graph-node-{id}")))
                            .tab_index(0)
                            .flex()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .hover(|mark| mark.bg(rgb(HOVER)))
                            .focus(|mark| mark.bg(rgb(HOVER)))
                            .child(
                                div()
                                    .size(px(radius * 2.))
                                    .rounded_full()
                                    .bg(rgb(parse_color(&node.color)))
                                    .when(active || highlight, |dot| {
                                        dot.border_2().border_color(rgb(TEXT))
                                    }),
                            )
                            .child(
                                div()
                                    .px_1()
                                    .rounded_sm()
                                    .bg(rgb(CANVAS))
                                    .text_xs()
                                    .text_color(rgb(if active || highlight { TEXT } else { MUTED }))
                                    .child(node.label.clone()),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _, _| {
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
                            .on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.select_relationship(&id, cx)
                                }),
                            );
                        div()
                            .absolute()
                            .left(px(x * scale - radius))
                            .top(px(y * scale - radius))
                            .child(self.relationship_item_menu(target, node, true, cx))
                    }),
            );
        div()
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
                    .overflow_scroll()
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
                            this.people.drag = Some(GraphDrag {
                                start: event.position,
                                target: DragTarget::Background(this.people.graph_scroll.offset()),
                            });
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                        if event.pressed_button != Some(MouseButton::Left) {
                            this.people.drag = None;
                            return;
                        }
                        let Some(drag) = &this.people.drag else {
                            return;
                        };
                        let distance = event.position - drag.start;
                        match &drag.target {
                            DragTarget::Background(origin) => {
                                let next = *origin + distance;
                                let maximum = this.people.graph_scroll.max_offset();
                                this.people.graph_scroll.set_offset(point(
                                    next.x.clamp(-maximum.x, px(0.)),
                                    next.y.clamp(-maximum.y, px(0.)),
                                ));
                            }
                            DragTarget::Node { id, x, y } => {
                                let next_x = (*x + f32::from(distance.x) / scale)
                                    .clamp(0., f32::from(width) / scale);
                                let next_y = (*y + f32::from(distance.y) / scale)
                                    .clamp(0., f32::from(height) / scale);
                                this.people.pins.insert(id.clone(), (next_x, next_y));
                                this.people.simulation.reheat();
                            }
                        }
                        cx.notify();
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
                            // A finger pans the graph; pinching zooms it.
                            this.people.auto_fit = false;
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
                page.child(self.render_people_graph_footer(visible.len(), cx))
            })
            .into_any_element()
    }

    fn render_people_graph_footer(&self, nodes: usize, cx: &mut Context<Self>) -> Div {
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
                    .child(format!("{nodes} nodes")),
            )
            .child(muted(if !self.people.simulation_running {
                "Layout paused"
            } else if self.people.simulation.active() {
                "Layout running"
            } else {
                "Layout settled"
            }))
            .child(div().flex_1())
            .children(
                [("Zoom out", 0.84), ("Zoom in", 1.2)].map(|(label, factor)| {
                    people_button(label, label, false).on_click(
                        cx.listener(move |this, _, _, cx| this.zoom_people_graph(factor, cx)),
                    )
                }),
            )
            .child(
                people_button("people-fit-graph", "Fit graph", false)
                    .on_click(cx.listener(|this, _, _, cx| this.fit_people_graph(cx))),
            )
            .child(
                people_button("people-reset-layout", "Reset layout", false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.people.reset_simulation();
                        this.people.zoom = 0.62;
                        this.people.graph_scroll = ScrollHandle::new();
                        this.people.graph_pad = Point::default();
                        cx.notify();
                    },
                )),
            )
            .child(
                people_button(
                    "people-toggle-simulation",
                    if self.people.simulation_running {
                        "Pause simulation"
                    } else {
                        "Resume simulation"
                    },
                    self.people.simulation_running,
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_people_simulation(cx))),
            )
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
                            people_button(
                                SharedString::from(format!("people-expand-{path}")),
                                super::icons::icon(
                                    if expanded {
                                        "chevron-down"
                                    } else {
                                        "chevron-right"
                                    },
                                    12,
                                    TEXT_SECONDARY,
                                ),
                                false,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    toggle(&mut this.people.collapsed, &group);
                                    cx.notify();
                                },
                            )),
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
        div()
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
                |pane| pane.w(px(365.)).flex_none(),
            )
            .child(
                div()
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
                        let edit_id = id.clone();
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
                                )
                                .child(
                                    people_button("person-edit-note", "Edit Markdown", false)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            let route = Route::Note(edit_id.clone());
                                            this.navigate(route.clone(), cx);
                                            if this.route == route {
                                                this.start_editing(window, cx);
                                            }
                                        })),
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
            )
            .into_any_element()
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
                    !note.excerpt.is_empty() && note.excerpt != "Open this note to read more."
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
