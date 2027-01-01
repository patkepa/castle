//! Browse people without moving focus into the profile or its controls.
use super::{list::Entry, *};
use crate::ui::actions::BrowsePeople;

impl CastleApp {
    pub(in crate::ui) fn people_browse_keys(&self, shell: Div, cx: &mut Context<Self>) -> Div {
        if self.route != Route::RelationshipGraph
            || self.on_phone()
            || !self.can_navigate_from_shell()
            || self.people.shows_map()
            || self.people.editor.is_some()
            || self.people.drag.is_some()
            || cx.has_active_drag()
        {
            return shell;
        }
        shell
            .key_context("Castle CastlePeople")
            .on_action(cx.listener(Self::browse_people))
    }

    fn browse_people(
        &mut self,
        movement: &BrowsePeople,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use BrowsePeople::*;
        let Some(view) = self
            .library_state
            .snapshot()
            .and_then(|library| self.people_view(library))
        else {
            return;
        };
        let state = &self.people;
        let query = state.search.read(cx).text().trim().to_lowercase();
        let people = model::people(view, &state.excluded, &query);
        let tree = state.shows_hierarchy();
        let rows = if tree {
            let index = RelationshipIndex::new(view, true, None);
            let matches = people.iter().map(|node| node.id.as_str()).collect();
            state.hierarchy(&index, &matches, !query.is_empty())
        } else {
            people
                .into_iter()
                .map(|node| Entry {
                    node,
                    path: node.id.clone(),
                    depth: 0,
                    expanded: false,
                })
                .collect()
        };
        if rows.is_empty() {
            return;
        }
        let current = state
            .clicked_row
            .as_ref()
            .filter(|(id, _)| Some(id) == state.selected.as_ref())
            .and_then(|(_, path)| rows.iter().position(|row| row.path == *path))
            .or_else(|| {
                rows.iter()
                    .position(|row| Some(&row.node.id) == state.selected.as_ref())
            });
        let last = rows.len() - 1;
        let target = match (*movement, current) {
            (First, _) => 0,
            (Last, _) => last,
            (Left | Up, None) => last,
            (Right | Down, None) => 0,
            (Left | Right, Some(i)) if tree => {
                let row = &rows[i];
                let group = row.node.kind != Kind::Person;
                if group && query.is_empty() && row.expanded == (*movement == Left) {
                    toggle(&mut self.people.collapsed, &row.path);
                    cx.notify();
                    return;
                }
                if *movement == Left {
                    rows[..i]
                        .iter()
                        .rposition(|r| r.depth < row.depth)
                        .unwrap_or(i)
                } else if group && row.expanded {
                    (i + 1).min(last)
                } else {
                    i
                }
            }
            (Up | Left, Some(i)) => i.saturating_sub(1),
            (Down | Right, Some(i)) => (i + 1).min(last),
        };
        let row = &rows[target];
        let id = row.node.id.clone();
        let path = row.path.clone();
        self.people.clicked_row = Some((id.clone(), path));
        if self.people.uses_graph() {
            self.people.graph_focus.focus(window, cx);
            self.focus_relationship_node(&id, cx);
        } else {
            self.focus_shell(window, cx);
            self.select_relationship(&id, cx);
            self.people.list_scroll.scroll_to_item(target);
        }
        cx.stop_propagation();
        cx.notify();
    }
}
