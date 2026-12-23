use super::*;

impl CastleApp {
    /// The search field above the filters. Enter selects the first match, and
    /// centers it in a graph.
    pub(in crate::ui) fn people_sidebar_search(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let query = self.people.search.read(cx).text().trim().to_lowercase();
        let graph = self.people.mode == Mode::Graph;
        let view = self.people_view(library);
        let (first, count) = view.map_or((None, 0), |view| {
            if graph {
                let mut matches = view
                    .nodes
                    .iter()
                    .filter(|node| self.people.node_visible(node) && matches_query(node, &query));
                let first = matches.next().map(|node| node.id.clone());
                let count = usize::from(first.is_some()) + matches.count();
                (first, count)
            } else {
                let people = model::people(view, &self.people.excluded, &query);
                (people.first().map(|node| node.id.clone()), people.len())
            }
        });
        let searching = !query.is_empty();
        let first = first.filter(|_| searching);
        div()
            .on_action(cx.listener(move |this, _: &OpenSelected, _, cx| {
                cx.stop_propagation();
                let Some(id) = &first else {
                    return;
                };
                if this.people.mode == Mode::Graph
                    || (this.people.mode == Mode::Split && this.people.browser == Browser::Graph)
                {
                    this.focus_relationship_node(id, cx);
                } else {
                    this.select_relationship(id, cx);
                }
            }))
            .child(self.people.search.clone())
            .when(searching || !graph, |search| {
                let unit = match (searching, count) {
                    (true, 1) => "match",
                    (true, _) => "matches",
                    (false, 1) => "person",
                    (false, _) => "people",
                };
                search.child(muted(format!("{count} {unit}")).px_2().pt_2())
            })
    }

    pub(in crate::ui) fn people_sidebar(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        self.people_view(library)
            .map_or_else(div, |view| self.render_people_filters(view, cx))
    }

    fn people_view<'a>(&self, library: &'a AppSnapshot) -> Option<&'a RelationshipView> {
        library
            .relationship_views()
            .and_then(|graph| graph.views.get(self.people.grouping))
    }

    pub(in crate::ui) fn people_search_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        gpui::Focusable::focus_handle(&self.people.search, cx).is_focused(window)
    }
}
