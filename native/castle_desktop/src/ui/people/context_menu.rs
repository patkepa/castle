use castle_runtime::RelationshipNode;
use gpui::{AnyElement, Context, Div, Stateful, point, prelude::*, px};
use gpui_kit::component::menu::ContextMenuExt;

use super::{CastleApp, Kind};
use crate::{
    route::Route,
    ui::library_context::{castle_link, obsidian_link, popup_copy, popup_item},
};

impl CastleApp {
    pub(super) fn relationship_item_menu(
        &self,
        target: Stateful<Div>,
        node: &RelationshipNode,
        graph: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let app = cx.weak_entity();
        let id = node.id.clone();
        target
            .key_context("CastlePeopleItem")
            .context_menu(move |menu, _, cx| {
                let Some(app) = app.upgrade() else {
                    return menu;
                };
                if graph {
                    app.update(cx, |view, cx| view.select_relationship(&id, cx));
                }
                let view = app.read(cx);
                let Some(library) = view.library_state.snapshot() else {
                    return menu;
                };
                let Some(node) = library
                    .relationship_views()
                    .and_then(|graph| graph.views.get(view.people.grouping))
                    .and_then(|view| view.nodes.iter().find(|node| node.id == id))
                else {
                    return menu;
                };

                let mut menu = menu;
                if node.kind == Kind::Person && !node.href.is_empty() {
                    let route = Route::from_library_path(&node.href, library);
                    if route != Route::NotFound {
                        menu = menu
                            .item(popup_item(&app, cx, "Open", move |view, window, cx| {
                                view.follow_reader_route(route.clone(), None, window, cx);
                            }))
                            .separator();
                    }
                    menu = menu.item(popup_copy(
                        &app,
                        cx,
                        "Copy Castle link",
                        castle_link(&node.href),
                        "Castle link copied",
                    ));
                    if let Some(note) = library
                        .note_by_id(&node.note_id)
                        .or_else(|| library.note_by_route(&node.href))
                    {
                        menu = menu.item(popup_copy(
                            &app,
                            cx,
                            "Copy Obsidian link",
                            obsidian_link(&note.source_file, &node.label),
                            "Obsidian link copied",
                        ));
                    }
                }
                if node.kind == Kind::Person {
                    menu = menu.item(popup_copy(
                        &app,
                        cx,
                        "Copy record ID",
                        id.clone(),
                        "Person ID copied",
                    ));
                } else {
                    menu = menu.item(popup_copy(
                        &app,
                        cx,
                        "Copy node ID",
                        id.clone(),
                        "Node ID copied",
                    ));
                }
                if graph {
                    let id = id.clone();
                    menu = menu.separator().item(popup_item(
                        &app,
                        cx,
                        "Focus node",
                        move |view, _, cx| {
                            view.focus_relationship_node(&id, cx);
                        },
                    ));
                }
                menu
            })
            .into_any_element()
    }

    fn focus_relationship_node(&mut self, id: &str, cx: &mut Context<Self>) {
        self.select_relationship(id, cx);
        if self.people.selected.as_deref() != Some(id) {
            return;
        }
        let Some(node) = self
            .library_state
            .snapshot()
            .and_then(|library| library.relationship_views())
            .and_then(|graph| graph.views.get(self.people.grouping))
            .and_then(|view| view.nodes.iter().find(|node| node.id == id))
        else {
            return;
        };
        let (x, y) = self.people.graph_position(node);
        let viewport = self.people.graph_scroll.bounds().size;
        let max = self.people.graph_scroll.max_offset();
        self.people.graph_scroll.set_offset(point(
            (viewport.width / 2. - px(x * self.people.zoom)).clamp(-max.x, px(0.)),
            (viewport.height / 2. - px(y * self.people.zoom)).clamp(-max.y, px(0.)),
        ));
        cx.notify();
    }
}
