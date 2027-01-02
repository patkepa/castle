use gpui::{AnyElement, Context, Div, SharedString, Stateful, point, prelude::*, px};
use gpui_kit::component::menu::ContextMenuExt;

use super::{CastleApp, Kind};
use crate::ui::library_context::{castle_link, popup_copy, popup_item};

impl CastleApp {
    pub(super) fn relationship_item_menu(
        &self,
        target: Stateful<Div>,
        id: SharedString,
        graph: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let app = cx.weak_entity();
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
                    .and_then(|view| view.nodes.iter().find(|node| node.id == id.as_str()))
                else {
                    return menu;
                };

                let mut menu = menu;
                if node.kind == Kind::Person && !node.href.is_empty() {
                    menu = menu.item(popup_copy(
                        &app,
                        cx,
                        "Copy Castle link",
                        castle_link(&node.href),
                        "Castle link copied",
                    ));
                }
                if graph {
                    let id = id.clone();
                    menu = menu.item(popup_item(&app, cx, "Focus node", move |view, _, cx| {
                        view.focus_relationship_node(&id, cx);
                    }));
                }
                if node.kind == Kind::Person
                    && !node.note_id.is_empty()
                    && view.client.is_some()
                    && !view.people_has_editor()
                {
                    let note_id = node.note_id.clone();
                    menu = menu.separator().item(
                        popup_item(&app, cx, "Remove person…", move |view, window, cx| {
                            view.confirm_note_removal(note_id.clone(), window, cx);
                        })
                        .danger(),
                    );
                }
                menu
            })
            .into_any_element()
    }

    pub(super) fn focus_relationship_node(&mut self, id: &str, cx: &mut Context<Self>) {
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
        self.people.auto_fit = false;
        self.people.graph_origin = point(
            viewport.width / 2. - px(x * self.people.zoom),
            viewport.height / 2. - px(y * self.people.zoom),
        );
        cx.notify();
    }
}
