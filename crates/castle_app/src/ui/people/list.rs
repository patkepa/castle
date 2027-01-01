//! Everyone in a list, or below the groups they belong to.

use std::cell::Cell;

use gpui::{Corners, Role};

use super::*;
use crate::ui::{
    brick::{CORNER, INK, Place, SELECTED, SOFT_INK, pointed},
    controls::{focus_ring, stone_button},
};

/// How far a row is indented for each group above it.
const INDENT: f32 = 14.;
const GAP_BETWEEN: f32 = 2.;
/// Rows are a little lower than the stones above the page.
const LOWER: f32 = 4.;

/// A tree of groups while it is drawn.
struct Tree<'a> {
    index: &'a RelationshipIndex<'a>,
    matches: HashSet<&'a str>,
    searching: bool,
    /// Whether a row has the white already. Someone can be in several groups.
    white: Cell<bool>,
}

impl CastleApp {
    pub(super) fn render_people_list(
        &self,
        people: &[&RelationshipNode],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = people
            .iter()
            .map(|node| self.person_row(node, &node.id, 0, &Cell::new(false), cx));
        let rows = rows.collect::<Vec<_>>();
        self.people_rows("people-list", rows)
    }

    pub(super) fn render_people_hierarchy(
        &self,
        index: &RelationshipIndex<'_>,
        people: &[&RelationshipNode],
        searching: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tree = Tree {
            index,
            matches: people.iter().map(|node| node.id.as_str()).collect(),
            searching,
            white: Cell::new(false),
        };
        let mut rows = Vec::new();
        for node in index.children_of("root:owner") {
            self.add_branch(&tree, node, "", 0, &mut rows, cx);
        }
        self.people_rows("people-hierarchy", rows)
    }

    fn people_rows(&self, id: &'static str, rows: Vec<AnyElement>) -> AnyElement {
        div()
            .id(id)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(GAP_BETWEEN))
            .when(rows.is_empty(), |list| {
                list.child(muted("No matching people").px(px(15.)).py(px(10.)))
            })
            .children(rows)
            .into_any_element()
    }

    /// Adds a person or a group with everyone in it, unless nobody matches.
    fn add_branch(
        &self,
        tree: &Tree,
        node: &RelationshipNode,
        parent: &str,
        depth: usize,
        rows: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        // A person shared by two groups must not revive the hidden branch.
        if node.kind == Kind::Category && !visible_category(node, &self.people.excluded) {
            return;
        }
        let path = format!("{parent}/{}", node.id);
        if node.kind == Kind::Person {
            if tree.matches.contains(node.id.as_str()) {
                rows.push(self.person_row(node, &path, depth, &tree.white, cx));
            }
            return;
        }
        let mut inside = Vec::new();
        for child in tree.index.children_of(&node.id) {
            self.add_branch(tree, child, &path, depth + 1, &mut inside, cx);
        }
        if inside.is_empty() {
            return;
        }
        let expanded = tree.searching || !self.people.collapsed.contains(&path);
        let people = tree.index.people_in(&node.id);
        let people = people
            .iter()
            .filter(|person| tree.matches.contains(person.id.as_str()))
            .count();
        let group = path.clone();
        let toggle = stone_button(SharedString::from(format!("people-expand-{path}")), cx)
            .size(px(24.))
            .p_0()
            .ml(px(-6.))
            .accessibility_label(node.label.clone())
            .aria_expanded(expanded)
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                super::toggle(&mut this.people.collapsed, &group);
                cx.notify();
            }));
        let row = self.people_row(node, &path, depth, &tree.white, |row, on_white| {
            let quiet = if on_white { SOFT_INK } else { MUTED };
            let toggle = toggle.child(motion::disclosure(expanded, 12, quiet));
            row.child(toggle)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(node.label.clone()),
                )
                .child(
                    div()
                        .figures()
                        .flex_none()
                        .text_color(rgb(quiet))
                        .child(people.to_string()),
                )
        });
        rows.push(
            self.people_row_action(row, node, &path, cx)
                .into_any_element(),
        );
        if expanded {
            rows.append(&mut inside);
        }
    }

    fn person_row(
        &self,
        node: &RelationshipNode,
        path: &str,
        depth: usize,
        white: &Cell<bool>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = self.people_row(node, path, depth, white, |row, on_white| {
            row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(node.label.clone()),
            )
            .child(
                div()
                    .max_w(gpui::relative(0.5))
                    .truncate()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(rgb(if on_white { SOFT_INK } else { MUTED }))
                    .child(node.alignment_label.clone()),
            )
        });
        let row = self.people_row_action(row, node, path, cx);
        self.relationship_item_menu(row, node.id.as_str().into(), false, cx)
    }

    /// A stone in a list. The white can only rest on one of the rows of the
    /// selected person: the one that was clicked, or else the first.
    fn people_row(
        &self,
        node: &RelationshipNode,
        path: &str,
        depth: usize,
        white: &Cell<bool>,
        content: impl FnOnce(Stateful<Div>, bool) -> Stateful<Div>,
    ) -> Stateful<Div> {
        let selected = self.people.selected.as_deref() == Some(&node.id);
        let clicked = self
            .people
            .clicked_row
            .as_ref()
            .filter(|(id, _)| *id == node.id)
            .is_none_or(|(_, clicked)| clicked == path);
        let rests_here = selected && clicked && !white.get();
        white.set(white.get() || rests_here);
        let place = Place::Person(path.to_owned().into());
        let on_white = rests_here && self.brick.is_on(&place);
        let base = if selected { SELECTED } else { 0. };
        let stone = self.brick.stone(rests_here.then_some(place)).base(base);
        let person = node.kind == Kind::Person;
        let row = div()
            .id(SharedString::from(format!("people-row-{path}")))
            .group("people-row")
            .relative()
            .flex_none()
            .h(self.metrics().course - px(LOWER))
            .pl(px(15. + INDENT * depth as f32))
            .pr(px(15.))
            .flex()
            .items_center()
            .gap(px(10.))
            .text_size(px(UI_SIZE))
            .line_height(px(UI_LINE))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(match (on_white, person || selected) {
                (true, _) => INK,
                (_, true) => TEXT,
                _ => QUIET,
            }))
            .role(Role::Button)
            .aria_label(node.label.clone())
            .tab_index(0)
            .cursor_pointer()
            .focus_visible(|row| row.shadow(focus_ring()))
            .child(stone)
            .child(pointed("people-row", Corners::all(CORNER)));
        content(row, on_white)
    }

    fn people_row_action(
        &self,
        row: Stateful<Div>,
        node: &RelationshipNode,
        path: &str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (id, path) = (node.id.clone(), path.to_owned());
        row.on_click(cx.listener(move |this, _, _, cx| {
            this.people.clicked_row = Some((id.clone(), path.clone()));
            this.select_relationship(&id, cx);
            cx.notify();
        }))
    }
}
