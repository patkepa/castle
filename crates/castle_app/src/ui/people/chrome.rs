//! The stones above the people: the ways to look at them, and the graph's
//! tools.

use gpui::Role;
use gpui_kit::base::{Checkbox, CheckboxState};

use super::*;
use crate::ui::controls::glyph_button;

impl CastleApp {
    pub(super) fn people_toolbar(
        &self,
        library: &AppSnapshot,
        view: &RelationshipView,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (mode, browser) = (self.people.mode, self.people.browser);
        let people = view.nodes.iter().filter(|node| node.kind == Kind::Person);
        let people = count(people.count() as i64, "1 person", "people");
        let groups = count(view.categories.len() as i64, "1 group", "groups");
        let summary = match mode {
            Mode::Map => self.people_map_summary(library, view, cx),
            _ => format!("{people} in {groups}"),
        };
        let browsers = [
            (Browser::Tree, "Tree"),
            (Browser::List, "List"),
            (Browser::Graph, "Graph"),
        ];
        let browsers = browsers.map(|(choice, label)| {
            let button = choice_button(label, label, browser == choice, cx)
                .toggled(browser == choice)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.people.browser = choice;
                    this.people.auto_fit = true;
                    if choice != Browser::Graph {
                        this.people.set_grouping("known_from");
                    }
                    cx.notify();
                }));
            self.on_choice(button, browser == choice)
        });
        self.document_drag_source(
            self.course()
                .id("people-toolbar")
                .debug_selector(|| "people-toolbar".into()),
            cx,
        )
        .child(self.people_view_tabs(cx))
        .child(
            self.brick
                .slab()
                .flex_1()
                .h(self.metrics().course)
                .px(px(15.))
                .flex()
                .items_center()
                .overflow_hidden()
                .child(aside(summary).truncate()),
        )
        .when(mode == Mode::Split, |bar| bar.children(browsers))
        .when(self.people.uses_graph(), |bar| {
            bar.children(self.graph_tools(cx))
        })
    }

    fn graph_tools(&self, cx: &mut Context<Self>) -> [Div; 5] {
        let running = self.people.simulation_running;
        let tool = |id, icon, label| glyph_button(id, icon, label, false, cx);
        let (still, moves) = (("play", "Resume simulation"), ("pause", "Pause simulation"));
        let (icon, label) = if running { moves } else { still };
        [
            tool("graph-zoom-in", "zoom-in", "Zoom in")
                .on_click(cx.listener(|this, _, _, cx| this.zoom_people_graph(1.2, cx))),
            tool("graph-zoom-out", "zoom-out", "Zoom out")
                .on_click(cx.listener(|this, _, _, cx| this.zoom_people_graph(0.84, cx))),
            tool("graph-fit", "zoom-to-fit", "Fit graph")
                .on_click(cx.listener(|this, _, _, cx| this.fit_people_graph(cx))),
            tool("graph-toggle", icon, label)
                .on_click(cx.listener(|this, _, _, cx| this.toggle_people_simulation(cx))),
            tool("graph-reset", "refresh", "Reset layout").on_click(cx.listener(
                |this, _, _, cx| {
                    this.people.reset_simulation();
                    cx.notify();
                },
            )),
        ]
        .map(|button| self.on_stone(button))
    }

    /// What the graph and the lists show: the grouping, its groups and the
    /// lines between people.
    pub(super) fn people_filters(
        &self,
        view: &RelationshipView,
        cx: &mut Context<Self>,
    ) -> Filters {
        let choices = [("known_from", "Known from"), ("relation", "Relation")];
        let groupings = choices.map(|(key, label)| {
            let chosen = self.people.grouping == key;
            div()
                .id(label)
                .role(Role::Button)
                .aria_label(label)
                .aria_selected(chosen)
                .tab_index(0)
                .cursor_pointer()
                .h(self.metrics().sidebar_row)
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .text_size(px(UI_SIZE))
                .text_color(rgb(if chosen { TEXT } else { QUIET }))
                .map(|choice| match chosen {
                    true => choice.bg(rgb(ACTIVE)),
                    false => choice.hover(|choice| choice.bg(rgb(ROW_POINTED))),
                })
                .focus_visible(|choice| choice.bg(rgb(LINE)))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.people.set_grouping(key);
                    cx.notify();
                }))
        });
        let ids = view.categories.iter().map(|category| category.id.clone());
        let ids = ids.collect::<HashSet<_>>();
        let everything = self.people.excluded.is_empty();
        let label = if everything { "Hide all" } else { "Show all" };
        let all = div()
            .id("people-all-categories")
            .role(Role::Button)
            .aria_label(label)
            .tab_index(0)
            .cursor_pointer()
            .px(px(4.))
            .mx(px(-4.))
            .rounded(px(5.))
            .hover(|all| all.text_color(rgb(TEXT)))
            .focus_visible(|all| all.bg(rgb(LINE)).text_color(rgb(TEXT)))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.people.excluded.is_empty() {
                    this.people.excluded.clone_from(&ids);
                } else {
                    this.people.excluded.clear();
                }
                this.people.filter_revision += 1;
                cx.notify();
            }));
        let groups = view.categories.iter().map(|category| {
            let people = view.nodes.iter().filter(|node| {
                node.kind == Kind::Person && node.category_ids.contains(&category.id)
            });
            let key = category.id.clone();
            self.sidebar_filter(
                SharedString::from(format!("people-filter-{key}")),
                category.label.clone(),
                Some(people.count()),
                !self.people.excluded.contains(&key),
            )
            .on_change(self.changes_people(cx, move |people| {
                toggle(&mut people.excluded, &key);
            }))
        });
        let groups = groups.collect();
        let selected = self.people.selected.as_ref();
        let selected = selected.and_then(|id| view.nodes.iter().find(|node| node.id == *id));
        let selected = selected.map(|node| node.kind);
        let lines = [
            ("Show hierarchy", "Hierarchy", PeopleFlag::Connections),
            ("Show departments", "Departments", PeopleFlag::Departments),
            (
                "Person relations",
                "Person relations",
                PeopleFlag::Relations,
            ),
            ("Note links", "Note links", PeopleFlag::Links),
        ]
        .map(|(id, label, flag)| {
            let shown = flag.get(&self.people);
            self.sidebar_filter(id, label, None, shown)
                .on_change(self.changes_people(cx, move |people| {
                    *flag.get_mut(people) = !shown;
                    // What is no longer drawn can't stay selected.
                    let gone = match flag {
                        PeopleFlag::Connections => matches!(
                            selected,
                            Some(Kind::Category | Kind::Company | Kind::Department)
                        ),
                        PeopleFlag::Departments => selected == Some(Kind::Department),
                        _ => false,
                    };
                    if shown && gone {
                        people.selected = None;
                    }
                }))
        });
        Filters {
            groupings,
            all,
            groups,
            lines: self.people.uses_graph().then_some(lines),
        }
    }

    fn changes_people(
        &self,
        cx: &Context<Self>,
        change: impl Fn(&mut PeopleState) + 'static,
    ) -> impl Fn(CheckboxState, &gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static {
        let app = cx.weak_entity();
        move |_, _, _, cx| {
            let changed = app.update(cx, |app, cx| {
                change(&mut app.people);
                app.people.filter_revision += 1;
                cx.notify();
            });
            changed.ok();
        }
    }
}

/// The parts of the filters. The sidebar stacks them, a phone puts them in rows.
pub(super) struct Filters {
    pub groupings: [Stateful<Div>; 2],
    /// Shows or hides every group.
    pub all: Stateful<Div>,
    pub groups: Vec<Checkbox>,
    /// What a graph shows besides the people.
    pub lines: Option<[Checkbox; 4]>,
}
