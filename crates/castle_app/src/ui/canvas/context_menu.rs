use super::{CastleApp, PlacementTool};
use crate::{route::Route, ui::library_context::popup_item};
use castle_runtime::CanvasNodeKind;
use gpui::{Context, Div, IntoElement, Stateful};
use gpui_kit::component::menu::ContextMenuExt;

impl CastleApp {
    pub(super) fn canvas_context_menu(
        &self,
        target: Stateful<Div>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let owner = cx.weak_entity();
        target.context_menu(move |menu, window, cx| {
            let Some(app) = owner.upgrade() else {
                return menu;
            };
            let view = app.read(cx);
            let Some(active) = &view.canvas.active else {
                return menu;
            };
            if view.route != Route::Canvas
                || view.canvas.creating
                || view.canvas.opening
                || active.card_dialog.is_some()
            {
                return menu;
            }
            let point = active.canvas_world_point(Some(window.mouse_position()));
            // The surface paints all groups first, then cards in document order.
            let hit = active
                .document
                .data
                .nodes
                .iter()
                .filter(|node| {
                    point.0 >= node.x as f64
                        && point.0 <= (node.x + node.width) as f64
                        && point.1 >= node.y as f64
                        && point.1 <= (node.y + node.height) as f64
                })
                .max_by_key(|node| node.kind != CanvasNodeKind::Group)
                .map(|node| node.id.clone());
            let managed = active.local_path.is_none();
            let board = active.focus.clone();
            if !app.update(cx, |this, cx| {
                if !this.apply_canvas_value(cx) {
                    return false;
                }
                let Some(active) = &mut this.canvas.active else {
                    return false;
                };
                active.cancel_gesture();
                if let Some(id) = &hit
                    && !active.selected.contains(id)
                {
                    this.select_canvas_node(id, cx);
                }
                cx.notify();
                true
            }) {
                return menu;
            }
            let current = move |this: &CastleApp| {
                this.route == Route::Canvas
                    && !this.canvas.opening
                    && this
                        .canvas
                        .active
                        .as_ref()
                        .is_some_and(|a| a.focus == board)
            };
            if hit.is_none() {
                let mut menu = menu;
                for (label, tool) in [
                    ("Text card", PlacementTool::Card(CanvasNodeKind::Text)),
                    ("Note or file…", PlacementTool::Card(CanvasNodeKind::File)),
                    ("Map…", PlacementTool::Map),
                    ("Task…", PlacementTool::Task),
                    ("Image, PDF, or 3D model…", PlacementTool::Media),
                    ("Web link…", PlacementTool::Card(CanvasNodeKind::Link)),
                    ("Group", PlacementTool::Card(CanvasNodeKind::Group)),
                ] {
                    if !managed && matches!(tool, PlacementTool::Task | PlacementTool::Media) {
                        continue;
                    }
                    let current = current.clone();
                    menu = menu.item(popup_item(&app, cx, label, move |this, window, cx| {
                        if current(this) {
                            this.place_canvas_tool(tool, tool.bounds(point, point), window, cx);
                        }
                    }));
                }
                if managed {
                    menu = menu.separator().item(popup_item(
                        &app,
                        cx,
                        "Paste image",
                        move |this, window, cx| {
                            if current(this) {
                                this.paste_canvas_image(Some(point), window, cx);
                            }
                        },
                    ));
                }
                return menu;
            }
            let item = |label, action: fn(&mut Self, &mut Context<Self>)| {
                let current = current.clone();
                popup_item(&app, cx, label, move |this, window, cx| {
                    if current(this) {
                        if let Some(active) = &this.canvas.active {
                            active.focus.focus(window, cx);
                        }
                        action(this, cx);
                    }
                })
            };
            let mut menu = menu.item(item("Duplicate", Self::duplicate_canvas_selection));
            if app
                .read(cx)
                .canvas
                .active
                .as_ref()
                .is_some_and(|a| a.selected.len() > 1)
            {
                menu = menu.item(item("Group selection", Self::group_canvas_selection));
            }
            menu.item(item("Zoom to selection", |this, cx| {
                this.focus_canvas(true, cx)
            }))
            .separator()
            .item(item("Bring to front", |this, cx| {
                this.reorder_canvas_selection(true, cx)
            }))
            .item(item("Send to back", |this, cx| {
                this.reorder_canvas_selection(false, cx)
            }))
            .separator()
            .item(item("Delete", Self::delete_canvas_selection).danger())
        })
    }

    fn reorder_canvas_selection(&mut self, front: bool, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let last = |node: &castle_runtime::CanvasNode| active.selected.contains(&node.id) == front;
        if active.document.data.nodes.is_sorted_by_key(last) {
            return;
        }
        active.remember();
        // Keep relative stacking within the selection and within the other cards.
        active
            .document
            .data
            .nodes
            .sort_by_key(|node| active.selected.contains(&node.id) == front);
        self.change_canvas(cx);
    }
}
