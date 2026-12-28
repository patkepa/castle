//! The menu of what an arrow between two tasks means. It opens on a new wire
//! between two task cards, and on any arrow already joining two.

use castle_runtime::CanvasEdge;
use gpui::{
    AnyElement, Context, DismissEvent, Entity, Focusable, Pixels, Point, Subscription, WeakEntity,
    Window, anchored, deferred, div, point, prelude::*, px, rgb,
};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};

use super::{
    super::{CastleApp, OpenCanvas, connections::Connection, geometry::canvas_coordinate},
    EdgeRelation,
};
use crate::{
    theme::*,
    ui::{icons::icon, tasks::relations::parent_title},
};

/// Clears the pointer, so a double-click never lands on the first choice.
const OFFSET: f32 = 12.;

pub(in crate::ui::canvas) struct RelationMenu {
    popup: Entity<PopupMenu>,
    /// Where it opened, in board coordinates.
    at: (i64, i64),
    _dismissed: Subscription,
}

impl RelationMenu {
    pub(in crate::ui::canvas) fn render(&self, active: &OpenCanvas) -> AnyElement {
        let position = active.scroll.bounds().origin
            + active.viewport.position(self.at.0, self.at.1)
            + point(px(OFFSET), px(OFFSET));
        deferred(
            anchored()
                .position(position)
                .snap_to_window_with_margin(px(8.))
                .child(crate::ui::motion::popover(
                    "relation-in",
                    div().occlude().child(self.popup.clone()),
                )),
        )
        .into_any_element()
    }
}

/// A task title in quotes, cut to leave room for the sentence around it.
fn short_title(title: &str) -> String {
    const LONGEST: usize = 28;
    if title.chars().count() <= LONGEST {
        return format!("“{title}”");
    }
    let start = title.chars().take(LONGEST - 1).collect::<String>();
    format!("“{}…”", start.trim_end())
}

/// What picking a choice does.
#[derive(Clone)]
enum Choice {
    /// Gives a new wire its meaning, or draws it as a plain arrow.
    Wire(Option<EdgeRelation>),
    /// Changes what an arrow means, or leaves a plain arrow.
    Arrow {
        edge: String,
        relation: Option<EdgeRelation>,
        swap: bool,
    },
    Line,
    Remove,
}

fn choice(
    app: &WeakEntity<CastleApp>,
    selector: &'static str,
    glyph: &'static str,
    label: &'static str,
    detail: String,
    act: Choice,
) -> PopupMenuItem {
    let app = app.clone();
    let spoken = if detail.is_empty() {
        label.to_owned()
    } else {
        format!("{label}. {detail}")
    };
    PopupMenuItem::element(move |_, _| {
        div()
            .debug_selector(move || selector.to_owned())
            .w(px(260.))
            .py_1()
            .flex()
            .items_start()
            .gap_2()
            .child(div().pt(px(2.)).child(icon(glyph, 14, MUTED)))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(label)
                    .when(!detail.is_empty(), |text| {
                        text.child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(17.))
                                .text_color(rgb(MUTED))
                                .whitespace_normal()
                                .child(detail.clone()),
                        )
                    }),
            )
    })
    .accessibility_label(spoken)
    .on_click(move |_, window, cx| {
        let _ = app.update(cx, |this, cx| this.choose_relation(act.clone(), window, cx));
    })
}

impl CastleApp {
    /// Asks what a wire dropped between two task cards means.
    pub(in crate::ui::canvas) fn open_wire_menu(
        &mut self,
        at: (i64, i64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Connection::Relate { source, target, .. }) =
            self.canvas.active.as_ref().map(|active| &active.connection)
        else {
            return;
        };
        let (from, to) = (source.id.clone(), target.clone());
        self.open_relation_menu(&from, &to, None, at, window, cx);
    }

    /// Handles a press on an arrow. One selects it, and two open its label
    /// and line.
    pub(in crate::ui::canvas) fn press_canvas_edge(
        &mut self,
        id: &str,
        position: Point<Pixels>,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if clicks == 2 {
            self.select_canvas_edge(id, cx);
            // The board's default focus would take the label's.
            window.prevent_default();
            self.open_edge_details(window, cx);
        } else {
            self.click_canvas_edge(id, position, window, cx);
        }
    }

    /// Opens the label and line of the selected arrow.
    fn open_edge_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(active) = &mut self.canvas.active
            && active.selected_edge.is_some()
            && let Some(input) = &active.value
        {
            active.details_open = true;
            active.relation_menu = None;
            input.focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    /// Selects an arrow and, when it joins two tasks, offers what it means.
    fn click_canvas_edge(
        &mut self,
        id: &str,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_canvas_edge(id, cx);
        let Some(active) = &self.canvas.active else {
            return;
        };
        let Some(edge) = active.selected_edge().filter(|edge| edge.id == id).cloned() else {
            return;
        };
        let (x, y) = active.canvas_world_point(Some(position));
        let at = (canvas_coordinate(x), canvas_coordinate(y));
        if self.card_tasks(&edge.from_node, &edge.to_node).is_some() {
            let (from, to) = (edge.from_node.clone(), edge.to_node.clone());
            self.open_relation_menu(&from, &to, Some(edge), at, window, cx);
        }
    }

    fn open_relation_menu(
        &mut self,
        from: &str,
        to: &str,
        edge: Option<CanvasEdge>,
        at: (i64, i64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((from, to)) = self.card_tasks(from, to) else {
            return;
        };
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let find = |id: &str| library.tasks.iter().find(|task| task.id == id);
        let (Some(from), Some(to)) = (find(&from), find(&to)) else {
            return;
        };
        let titles = (short_title(&from.title), short_title(&to.title));
        // A task has one parent, so a new one takes the place of another.
        let moves = (!to.parent_task_id.is_empty() && to.parent_task_id != from.id)
            .then(|| parent_title(&library.tasks, to))
            .flatten()
            .map(|parent| format!("{} moves here from {}.", titles.1, short_title(parent)));
        let current = edge.as_ref().and_then(EdgeRelation::of);
        let app = cx.weak_entity();
        let popup = PopupMenu::build(window, cx, move |menu, _, _| {
            let act = |relation| match &edge {
                Some(edge) => Choice::Arrow {
                    edge: edge.id.clone(),
                    relation,
                    swap: false,
                },
                None => Choice::Wire(relation),
            };
            let menu = [
                (EdgeRelation::Blocks, "canvas-relate-blocks", "Blocks"),
                (EdgeRelation::Subtask, "canvas-relate-subtask", "Parent of"),
                (EdgeRelation::Related, "canvas-relate-related", "Related to"),
            ]
            .into_iter()
            .fold(
                menu.accessibility_label("What this arrow means")
                    .label("This arrow means"),
                |menu, (relation, selector, label)| {
                    let detail = match (&moves, relation) {
                        (Some(moves), EdgeRelation::Subtask) => moves.clone(),
                        _ => relation.describe(&titles.0, &titles.1),
                    };
                    menu.item(
                        choice(
                            &app,
                            selector,
                            relation.glyph(),
                            label,
                            detail,
                            act(Some(relation)),
                        )
                        .checked(current == Some(relation)),
                    )
                },
            )
            .item(
                choice(
                    &app,
                    "canvas-relate-plain",
                    "arrow-top-right",
                    "Just an arrow",
                    String::new(),
                    act(None),
                )
                .checked(edge.is_some() && current.is_none()),
            );
            let Some(edge) = edge else {
                return menu;
            };
            let directed = current.filter(|relation| *relation != EdgeRelation::Related);
            menu.separator()
                .when_some(directed, |menu, relation| {
                    menu.item(choice(
                        &app,
                        "canvas-relate-swap",
                        "exchange",
                        "Swap direction",
                        relation.describe(&titles.1, &titles.0),
                        Choice::Arrow {
                            edge: edge.id.clone(),
                            relation: Some(relation),
                            swap: true,
                        },
                    ))
                })
                .item(choice(
                    &app,
                    "canvas-relate-line",
                    "label",
                    "Label and line…",
                    String::new(),
                    Choice::Line,
                ))
                .item(choice(
                    &app,
                    "canvas-relate-remove",
                    "trash",
                    if current.is_some() {
                        "Remove relation"
                    } else {
                        "Delete arrow"
                    },
                    String::new(),
                    Choice::Remove,
                ))
        });
        let dismissed = cx.subscribe_in(&popup, window, |this, _, _: &DismissEvent, window, cx| {
            this.close_relation_menu(window, cx)
        });
        popup.focus_handle(cx).focus(window, cx);
        // The press that opens the menu would otherwise focus the board.
        window.prevent_default();
        if let Some(active) = &mut self.canvas.active {
            active.task_menu = None;
            active.relation_menu = Some(RelationMenu {
                popup,
                at,
                _dismissed: dismissed,
            });
        }
        cx.notify();
    }

    /// Closes the menu. A wire left without a meaning is dropped.
    fn close_relation_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if active.relation_menu.take().is_none() {
            return;
        }
        if matches!(active.connection, Connection::Relate { .. }) {
            active.connection = Connection::Idle;
        }
        // The line's label takes the focus when the menu opened its editor.
        if !active.details_open {
            active.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn choose_relation(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        match choice {
            Choice::Wire(relation) => self.relate_wired_cards(relation, cx),
            Choice::Arrow {
                edge,
                relation,
                swap,
            } => self.change_edge_relation(&edge, relation, swap, cx),
            Choice::Line => self.open_edge_details(window, cx),
            Choice::Remove => self.delete_canvas_edge(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_titles_are_cut_in_the_menu() {
        assert_eq!(short_title("Move the domain"), "“Move the domain”");
        let short = short_title("Build the pages and connect the contact form");
        assert_eq!(short, "“Build the pages and connect…”");
    }
}
