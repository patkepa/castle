//! Everyone in a list, or below the groups they belong to.

use gpui::{Corners, Role};

use super::*;
use crate::ui::{
    brick::{CORNER, INK, Place, SELECTED, SOFT_INK, pointed},
    controls::{focus_ring, stone_button},
    elastic::ElasticScrollExt,
};

/// How far a row is indented for each group above it.
const INDENT: f32 = 14.;
const GAP_BETWEEN: f32 = 2.;
/// Rows are a little lower than the stones above the page.
const LOWER: f32 = 4.;

/// A path identifies one occurrence of someone in multiple groups.
pub(super) struct Entry<'a> {
    pub node: &'a RelationshipNode,
    pub path: String,
    pub depth: usize,
    pub expanded: bool,
}

impl PeopleState {
    /// If filtering or a change of view hides an occurrence, use the first
    /// visible row for that person for both selection and keyboard movement.
    pub(super) fn selected_row(&self, rows: &[Entry]) -> Option<usize> {
        let id = self.selected.as_ref()?;
        self.clicked_row
            .as_ref()
            .filter(|(clicked, _)| clicked == id)
            .and_then(|(_, path)| {
                rows.iter()
                    .position(|row| row.path == *path && row.node.id == *id)
            })
            .or_else(|| rows.iter().position(|row| row.node.id == *id))
    }

    pub(super) fn shows_hierarchy(&self) -> bool {
        self.mode == Mode::Hierarchy || (self.mode == Mode::Split && self.browser == Browser::Tree)
    }

    /// The list renderer and the keyboard follow the same visible branches.
    pub(super) fn hierarchy<'a>(
        &self,
        index: &RelationshipIndex<'a>,
        matches: &HashSet<&'a str>,
        searching: bool,
    ) -> Vec<Entry<'a>> {
        let mut rows = Vec::new();
        let tree = Tree {
            state: self,
            index,
            matches,
            searching,
        };
        for node in index.children_of("root:owner") {
            tree.add(node, "", 0, &mut rows);
        }
        rows
    }
}

struct Tree<'tree, 'a> {
    state: &'tree PeopleState,
    index: &'tree RelationshipIndex<'a>,
    matches: &'tree HashSet<&'a str>,
    searching: bool,
}

impl<'a> Tree<'_, 'a> {
    fn add(
        &self,
        node: &'a RelationshipNode,
        parent: &str,
        depth: usize,
        rows: &mut Vec<Entry<'a>>,
    ) {
        if (node.kind == Kind::Category && !visible_category(node, &self.state.excluded))
            || (node.kind == Kind::Person && !self.matches.contains(node.id.as_str()))
        {
            return;
        }
        let path = format!("{parent}/{}", node.id);
        let expanded = self.searching || !self.state.collapsed.contains(&path);
        let start = rows.len();
        rows.push(Entry {
            node,
            path: path.clone(),
            depth,
            expanded,
        });
        if node.kind == Kind::Person {
            return;
        }
        for child in self.index.children_of(&node.id) {
            self.add(child, &path, depth + 1, rows);
        }
        if rows.len() == start + 1 {
            rows.pop();
        } else if !expanded {
            rows.truncate(start + 1);
        }
    }
}

impl CastleApp {
    pub(super) fn render_people_list(
        &self,
        people: &[&RelationshipNode],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = people.iter().map(|node| {
            self.person_row(
                node,
                &node.id,
                0,
                self.people.selected.as_ref() == Some(&node.id),
                cx,
            )
        });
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
        let matches = people.iter().map(|node| node.id.as_str()).collect();
        let entries = self.people.hierarchy(index, &matches, searching);
        let selected = self.people.selected_row(&entries);
        let rows = entries
            .into_iter()
            .enumerate()
            .map(|(i, entry)| {
                let active = Some(i) == selected;
                if entry.node.kind == Kind::Person {
                    return self.person_row(entry.node, &entry.path, entry.depth, active, cx);
                }
                let count = index
                    .people_in(&entry.node.id)
                    .iter()
                    .filter(|person| matches.contains(person.id.as_str()))
                    .count();
                self.group_row(entry, count, active, cx)
            })
            .collect();
        self.people_rows("people-hierarchy", rows)
    }

    fn people_rows(&self, id: &'static str, rows: Vec<AnyElement>) -> AnyElement {
        div()
            .id(id)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(GAP_BETWEEN))
            .when(rows.is_empty(), |list| {
                list.child(muted("No matching people").px(px(15.)).py(px(10.)))
            })
            .children(rows)
            .elastic_scroll_with(&self.people.list_scroll)
            .into_any_element()
    }

    fn group_row(
        &self,
        entry: Entry,
        people: usize,
        rests_here: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Entry {
            node,
            path,
            depth,
            expanded,
        } = entry;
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
        let row = self.people_row(node, &path, depth, rests_here, |row, on_white| {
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
        self.people_row_action(row, node, &path, cx)
            .into_any_element()
    }

    fn person_row(
        &self,
        node: &RelationshipNode,
        path: &str,
        depth: usize,
        rests_here: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = self.people_row(node, path, depth, rests_here, |row, on_white| {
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
        rests_here: bool,
        content: impl FnOnce(Stateful<Div>, bool) -> Stateful<Div>,
    ) -> Stateful<Div> {
        let selected = self.people.selected.as_deref() == Some(&node.id);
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
