use super::*;
use gpui_kit::component::button::{Button, ButtonVariants};

fn tool(id: &'static str, icon: &'static str, label: &'static str) -> Button {
    Button::new(id)
        .debug_selector(move || id.into())
        .ghost()
        .size(px(34.))
        .accessibility_label(label)
        .tooltip(label)
        .child(super::super::icons::icon(icon, 16, TEXT_SECONDARY))
}

fn panel() -> Div {
    div()
        .bg(rgb(0x1e1e1e))
        .border_1()
        .border_color(rgb(LINE))
        .rounded_sm()
        .shadow_sm()
        .occlude()
}

impl CastleApp {
    pub(super) fn graph_tool_strip(&self, cx: &Context<Self>) -> Div {
        let running = self.people.simulation_running;
        panel()
            .absolute()
            .right_4()
            .bottom(px(52.))
            .flex()
            .flex_col()
            .child(
                tool("graph-zoom-in", "zoom-in", "Zoom in")
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_people_graph(1.2, cx))),
            )
            .child(
                tool("graph-zoom-out", "zoom-out", "Zoom out")
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_people_graph(0.84, cx))),
            )
            .child(
                tool("graph-fit", "zoom-to-fit", "Fit graph")
                    .on_click(cx.listener(|this, _, _, cx| this.fit_people_graph(cx))),
            )
            .child(
                tool(
                    "graph-toggle",
                    if running { "pause" } else { "play" },
                    if running {
                        "Pause simulation"
                    } else {
                        "Resume simulation"
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_people_simulation(cx))),
            )
            .child(
                tool("graph-reset", "refresh", "Reset layout").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.people.reset_simulation();
                        cx.notify();
                    },
                )),
            )
    }

    pub(super) fn render_graph_workspace(
        &self,
        view: &RelationshipView,
        index: &RelationshipIndex<'_>,
        query: &str,
        selected: Option<&RelationshipNode>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut matches = view.nodes.iter().filter(|node| {
            !query.is_empty() && self.people.node_visible(node) && matches_query(node, query)
        });
        let first = matches.next().map(|node| node.id.clone());
        let count = usize::from(first.is_some()) + matches.count();
        let search = panel()
            .id("graph-search")
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .on_action(cx.listener(move |this, _: &OpenSelected, _, cx| {
                if let Some(id) = &first {
                    this.focus_relationship_node(id, cx);
                }
            }))
            .child(self.people.search.clone())
            .when(!query.is_empty(), |row| {
                row.child(muted(format!(
                    "{count} {}",
                    if count == 1 { "match" } else { "matches" }
                )))
            })
            .child(
                tool("graph-filters", "filter", "Graph filters").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.people.controls_open = !this.people.controls_open;
                        cx.notify();
                    },
                )),
            );
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .children(self.people_view_tabs(cx))
                    .child(div().flex_1())
                    .child(
                        Button::new("graph-people-notes")
                            .ghost()
                            .label("People notes")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.navigate(Route::from_path("/browse/people", |_| None), cx);
                                this.focus_shell(window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.render_people_graph(view, index, query, false, cx))
                    .child(div().absolute().top_4().left_4().child(search))
                    .when(self.people.controls_open, |stage| {
                        stage.child(
                            panel()
                                .id("graph-filter-panel")
                                .absolute()
                                .top(px(62.))
                                .left_4()
                                .w(px(250.))
                                .max_h(gpui::relative(0.65))
                                .overflow_y_scroll()
                                .child(self.render_people_filters(view, cx)),
                        )
                    })
                    .when_some(
                        selected.filter(|node| self.people.node_visible(node)),
                        |stage, node| {
                            stage.child(self.graph_inspector(
                                node,
                                index,
                                view.categories.len(),
                                cx,
                            ))
                        },
                    ),
            )
    }

    fn graph_inspector(
        &self,
        node: &RelationshipNode,
        index: &RelationshipIndex<'_>,
        groups: usize,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let kind = match node.kind {
            Kind::Root => "Graph root",
            Kind::Category => "Group",
            Kind::Company => "Company",
            Kind::Department => "Department",
            Kind::Person => "Person",
        };
        panel()
            .id("graph-inspector")
            .debug_selector(|| "graph-inspector".into())
            .absolute()
            .top(px(62.))
            .right_4()
            .w(px(250.))
            .max_h(gpui::relative(0.5))
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(muted("Details"))
                    .child(
                        tool("graph-close-inspector", "cross", "Close details").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.people.selected = None;
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(node.label.clone()),
                    )
                    .when_some(self.people.avatars.get(&node.id), |row, path| {
                        row.child(img(path.clone()).size(px(32.)).rounded_full())
                    }),
            )
            .when(!node.category_label.is_empty(), |card| {
                card.child(muted(node.category_label.clone()))
            })
            .child(profile_field("Type", kind))
            .when(node.kind == Kind::Root, |card| {
                card.child(profile_field("Groups", groups.to_string()))
            })
            .child(profile_field("Connections", index.peers.len().to_string()))
            .child(profile_field("Note links", index.note_links.to_string()))
            .when(!node.status.is_empty(), |card| {
                card.child(profile_field("Status", node.status.clone()))
            })
            .when(node.kind == Kind::Person, |card| {
                card.child(
                    Button::new("graph-open-profile")
                        .ghost()
                        .label("Open profile")
                        .on_click(
                            cx.listener(|this, _, _, cx| this.set_people_mode(Mode::Split, cx)),
                        ),
                )
            })
    }
}
