use super::*;
use crate::ui::sidebar::{sidebar_label, sidebar_message};

impl CastleApp {
    /// The search field above the filters. Enter selects the first match, and
    /// centers it in a graph.
    pub(in crate::ui) fn people_sidebar_search(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let query = self.people.search.read(cx).text().trim();
        let searching = !query.is_empty();
        let graph = self.people.mode == Mode::Graph;
        let (first, count) = if self.people.uses_graph() {
            let data = &self.people.graph;
            (data.first_match.clone(), data.match_count)
        } else {
            self.people_view(library).map_or((None, 0), |view| {
                let people = model::people(view, &self.people.excluded, &query.to_lowercase());
                let first = people
                    .first()
                    .filter(|_| searching)
                    .map(|node| node.id.clone());
                (first, people.len())
            })
        };
        div()
            .on_action(cx.listener(move |this, _: &OpenSelected, _, cx| {
                cx.stop_propagation();
                let Some(id) = &first else {
                    return;
                };
                if this.people.uses_graph() {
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
                search.child(sidebar_message(format!("{count} {unit}")).pt_2())
            })
    }

    pub(in crate::ui) fn people_sidebar(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(view) = self.people_view(library) else {
            return div();
        };
        let filters = self.people_filters(view, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(sidebar_label("Group by"))
            .child(div().flex().gap(px(2.)).children(filters.groupings))
            .child(sidebar_label("Groups").child(filters.all))
            .children(filters.groups)
            .when_some(filters.lines, |filters, lines| {
                filters.child(sidebar_label("Show")).children(lines)
            })
    }

    pub(super) fn people_view<'a>(&self, library: &'a AppSnapshot) -> Option<&'a RelationshipView> {
        library
            .relationship_views()
            .and_then(|graph| graph.views.get(self.people.grouping))
    }

    pub(in crate::ui) fn people_search_focused(&self, window: &Window, cx: &gpui::App) -> bool {
        gpui::Focusable::focus_handle(&self.people.search, cx).is_focused(window)
    }
}
