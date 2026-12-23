//! Tasks as Canvas cards. A task card is a plain JSON Canvas file card that
//! points at a task note, so other Canvas apps still open it; Castle draws
//! it as the live task, edits the task from it, and creates tasks in place.

use castle_runtime::{
    AppSnapshot, CanvasNode, CanvasNodeKind, Task, TaskCommand, TaskRelationKind, TaskStatus,
};
use gpui::{
    AnyElement, Context, Div, Focusable, FontWeight, MouseButton, SharedString, Window, div,
    prelude::*, px, rgb,
};

use super::{
    CastleApp, OpenCanvas, canvas_button,
    cards::{CardDialog, CardPurpose},
    connections::Source,
    geometry::Rect,
    viewport::zoomed_font_size,
};
use crate::{
    theme::*,
    ui::{
        icons::icon,
        tasks::{
            TASK_STATUSES,
            relations::{NewRelatedTask, parent_title, status_text, waiting_label},
            status_color,
        },
        text_input::{TextInput, TextInputKind},
    },
};

/// The size a task card takes when placed with a click.
pub(super) const TASK_CARD_SIZE: (i64, i64) = (300, 170);
/// Board units the title, status line and footer take on a task card.
const TASK_CARD_CHROME: f64 = 88.;
/// Board units one checklist label takes on a task card.
const TASK_CARD_LINE: f64 = 19.;
/// The most matching tasks the add-task dialog lists.
const MAX_MATCHES: usize = 60;

/// The task a card shows, if it points at a task note.
pub(super) fn task_for_node<'a>(library: &'a AppSnapshot, node: &CanvasNode) -> Option<&'a Task> {
    if node.kind != CanvasNodeKind::File {
        return None;
    }
    let note = library.note_by_source(node.text("file")?.trim_start_matches('/'))?;
    if note.section != "tasks" {
        return None;
    }
    library.tasks.iter().find(|task| task.note_id == note.id)
}

/// The library path of a task's note, as a file card stores it.
pub(super) fn task_source_file(library: &AppSnapshot, task: &Task) -> Option<String> {
    library
        .note_by_id(&task.note_id)
        .map(|note| note.source_file.clone())
}

/// How many checklist items fit on a card `height` board units tall.
pub(super) fn checklist_lines(height: i64) -> usize {
    ((height as f64 - TASK_CARD_CHROME) / TASK_CARD_LINE)
        .floor()
        .max(0.) as usize
}

/// A relation a task placed from a wire takes to the task the wire came
/// from, from the placed task's side.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TaskLink {
    pub(super) kind: TaskRelationKind,
    pub(super) task_id: String,
}

impl CastleApp {
    /// Opens the dialog that places a task: an existing one picked from the
    /// list, or a new one titled as typed.
    pub(super) fn request_task_card(
        &mut self,
        bounds: Rect,
        source: Option<Source>,
        link: Option<TaskLink>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.apply_canvas_value(cx) {
            return;
        }
        let input = cx.new(|cx| {
            TextInput::new(
                cx,
                TextInputKind::FormField("canvas-new-task"),
                "New task title, or search tasks",
            )
        });
        cx.observe(&input, |_, _, cx| cx.notify()).detach();
        input.focus_handle(cx).focus(window, cx);
        if let Some(active) = &mut self.canvas.active {
            active.card_dialog = Some(CardDialog {
                kind: CanvasNodeKind::File,
                bounds,
                source,
                input,
                purpose: CardPurpose::Task(link),
            });
        }
        cx.notify();
    }

    /// Places the chosen task, or the one whose title was typed exactly, or
    /// creates a task with the typed title and places it once it exists.
    pub(super) fn submit_task_card(&mut self, chosen: Option<String>, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(dialog) = active.card_dialog.take() else {
            return;
        };
        let link = match &dialog.purpose {
            CardPurpose::Task(link) => link.clone(),
            CardPurpose::Card | CardPurpose::Note(_) => {
                active.card_dialog = Some(dialog);
                return;
            }
        };
        let title = dialog.input.read(cx).text().trim().to_owned();
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let existing = chosen
            .as_deref()
            .and_then(|id| library.tasks.iter().find(|task| task.id == id))
            .or_else(|| {
                library
                    .tasks
                    .iter()
                    .find(|task| !title.is_empty() && task.title.eq_ignore_ascii_case(&title))
            });
        if let Some(task) = existing {
            let (id, path) = (task.id.clone(), task_source_file(library, task));
            if let Some(path) = path {
                self.place_canvas_task(dialog.bounds, dialog.source, link.is_none(), &path, cx);
            }
            if let Some(link) = link {
                self.add_task_relation(id, link.kind, link.task_id, cx);
            }
            return;
        }
        if title.is_empty() {
            if let Some(active) = &mut self.canvas.active {
                active.card_dialog = Some(dialog);
            }
            return;
        }
        let new = NewRelatedTask {
            title,
            relations: link
                .iter()
                .map(|link| (link.kind, link.task_id.clone()))
                .collect(),
        };
        let (bounds, source, plain) = (dialog.bounds, dialog.source, link.is_none());
        self.create_related_task(new, cx, move |this, saved, cx| {
            this.place_canvas_task(bounds, source, plain, &saved.source.source_file, cx);
        });
    }

    /// Adds a file card for the task note at `path`. A card placed from a
    /// wire gets a plain arrow from its source, unless it was placed as a
    /// relation; that relation's arrow is drawn once the library has it.
    fn place_canvas_task(
        &mut self,
        bounds: Rect,
        source: Option<Source>,
        connect: bool,
        path: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let id = active.unique_id("node");
        let mut node = CanvasNode {
            id: id.clone(),
            kind: CanvasNodeKind::File,
            x: bounds.x,
            y: bounds.y,
            width: bounds.width,
            height: bounds.height,
            properties: Default::default(),
        };
        node.set_text("file", path);
        active.remember();
        active.document.data.nodes.push(node);
        if connect && let Some(source) = source {
            active.append_connection(source, &id, None);
        }
        self.canvas.error = None;
        self.change_canvas(cx);
        self.select_canvas_node(&id, cx);
    }

    pub(super) fn render_task_card_dialog(
        &self,
        dialog: &CardDialog,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let query = dialog.input.read(cx).text().trim().to_lowercase();
        let placed = self
            .canvas
            .active
            .as_ref()
            .map(|active| {
                active
                    .document
                    .data
                    .nodes
                    .iter()
                    .filter_map(|node| task_for_node(library, node))
                    .map(|task| task.id.as_str())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut matches = library
            .tasks
            .iter()
            .filter(|task| query.is_empty() || task.title.to_lowercase().contains(&query))
            .collect::<Vec<_>>();
        matches.sort_by_key(|task| task.status == TaskStatus::Done);
        let exact = matches
            .iter()
            .any(|task| task.title.to_lowercase() == query);
        let heading = match &dialog.purpose {
            CardPurpose::Task(Some(link)) => match link.kind {
                TaskRelationKind::Parent => "Add sub-task",
                TaskRelationKind::BlockedBy => "Add next step",
                TaskRelationKind::Blocking => "Add blocker",
                TaskRelationKind::Child => "Add parent task",
                TaskRelationKind::Related => "Add related task",
            },
            _ => "Add task",
        };
        div()
            .on_action(
                cx.listener(|this, _: &crate::ui::actions::SaveNote, _, cx| {
                    this.submit_task_card(None, cx)
                }),
            )
            .p_3()
            .bg(rgb(PANEL))
            .flex()
            .flex_col()
            .gap_2()
            .child(heading)
            .child(div().h(px(32.)).child(dialog.input.clone()))
            .child(
                div()
                    .id("canvas-task-matches")
                    .max_h(px(180.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .when(!query.is_empty() && !exact, |list| {
                        list.child(
                            canvas_button(
                                "canvas-create-task",
                                format!("New task “{}”", dialog.input.read(cx).text().trim()),
                                true,
                            )
                            .on_click(
                                cx.listener(|this, _, _, cx| this.submit_task_card(None, cx)),
                            ),
                        )
                    })
                    .children(matches.into_iter().take(MAX_MATCHES).map(|task| {
                        let id = task.id.clone();
                        let on_canvas = placed.contains(&task.id.as_str());
                        canvas_button(
                            SharedString::from(format!("choose-task-{}", task.id)),
                            format!(
                                "{} · {}{}",
                                task.title,
                                status_text(task.status),
                                if on_canvas { " · on this canvas" } else { "" }
                            ),
                            false,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.submit_task_card(Some(id.clone()), cx)
                        }))
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        canvas_button("confirm-new-task-card", "Add task", true).on_click(
                            cx.listener(|this, _, _, cx| this.submit_task_card(None, cx)),
                        ),
                    )
                    .child(
                        canvas_button("cancel-new-task-card", "Cancel", false).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.cancel_canvas_action(window, cx);
                            }),
                        ),
                    ),
            )
    }

    /// Places cards for the tasks related to the one on `node_id` that the
    /// canvas lacks: its parent above, sub-tasks in a row below, blockers to
    /// the left and the tasks it blocks and related ones to the right. The
    /// arrows follow from the relations.
    pub(super) fn show_related_task_cards(&mut self, node_id: &str, cx: &mut Context<Self>) {
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(node) = active
            .document
            .data
            .nodes
            .iter()
            .find(|node| node.id == node_id)
        else {
            return;
        };
        let Some(task) = task_for_node(library, node) else {
            return;
        };
        let missing = missing_related(library, &active.document.data, task);
        if missing.is_empty() {
            return;
        }
        let origin = Rect::from(node);
        let placements = related_layout(origin, &missing);
        active.remember();
        for (path, rect) in placements {
            let id = active.unique_id("node");
            let mut card = CanvasNode {
                id: id.clone(),
                kind: CanvasNodeKind::File,
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
                properties: Default::default(),
            };
            card.set_text("file", path);
            active.document.data.nodes.push(card);
        }
        self.change_canvas(cx);
        self.sync_canvas_task_relations(cx);
    }

    /// Marks a task done, or back to do.
    fn toggle_canvas_task(&mut self, task_id: String, done: bool, cx: &mut Context<Self>) {
        self.mutate_task(
            task_id,
            TaskCommand::ChangeStatus {
                status: if done {
                    TaskStatus::Todo
                } else {
                    TaskStatus::Done
                },
            },
            cx,
        );
    }

    /// The body of a task card: a checkbox and the title, its status and
    /// parent, its checklist items as labels, and what it waits on.
    pub(super) fn render_canvas_task_body(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        node: &CanvasNode,
        task: &Task,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let zoom = active.viewport.zoom;
        let scale = |size: f64| px(super::geometry::display(size * zoom));
        let text = |size: f64| zoomed_font_size(size, zoom);
        let done = task.status == TaskStatus::Done;
        let editable = self.client.is_some()
            && active.tool.is_none()
            && !active.connection.picking()
            && !self.tasks_busy(&task.id);
        let fits = checklist_lines(active.rect_for(node).height);
        let shown = task.subtasks.len().min(fits);
        let hidden = task.subtasks.len() - shown;
        let complete = task.subtasks.iter().filter(|item| item.completed).count();
        let line = |content: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(scale(6.))
                .min_w_0()
                .text_size(text(11.))
                .line_height(scale(TASK_CARD_LINE))
                .child(content)
        };
        let checkbox_id = task.id.clone();
        let checkbox = div()
            .id(SharedString::from(format!("canvas-task-check-{}", node.id)))
            .size(scale(18.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border(scale(1.5))
            .border_color(rgb(status_color(task.status)))
            .when(done, |check| check.bg(rgb(status_color(task.status))))
            .when(done, |check| {
                check.child(icon("tick", 12, CANVAS).size(scale(12.)))
            })
            .when(editable, |check| {
                check
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_canvas_task(checkbox_id.clone(), done, cx);
                    }))
            });
        let mut body = div()
            .size_full()
            .min_h_0()
            .px(scale(14.))
            .py(scale(12.))
            .flex()
            .flex_col()
            .gap(scale(4.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(scale(9.))
                    .child(checkbox)
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(text(14.))
                            .line_height(scale(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(if done { MUTED } else { TEXT }))
                            .when(done, |title| title.line_through())
                            .line_clamp(2)
                            .child(super::CanvasText::new(task.title.clone(), zoom)),
                    )
                    .when(!task.target_date.is_empty(), |row| {
                        row.child(
                            div()
                                .flex_none()
                                .text_size(text(10.))
                                .line_height(scale(18.))
                                .text_color(rgb(ACCENT_HOVER))
                                .child(super::CanvasText::new(
                                    format!("{} {}", task.target_date, task.target_time)
                                        .trim_end()
                                        .to_owned(),
                                    zoom,
                                )),
                        )
                    }),
            )
            .child(
                div()
                    .pl(scale(27.))
                    .flex()
                    .items_center()
                    .gap(scale(8.))
                    .text_size(text(10.))
                    .line_height(scale(14.))
                    .child(
                        div()
                            .text_color(rgb(status_color(task.status)))
                            .child(super::CanvasText::new(status_text(task.status), zoom)),
                    )
                    .when_some(parent_title(&library.tasks, task), |row, parent| {
                        row.child(
                            div()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(scale(3.))
                                .text_color(rgb(MUTED))
                                .child(icon("diagram-tree", 11, MUTED).size(scale(11.)))
                                .child(
                                    div()
                                        .truncate()
                                        .child(super::CanvasText::new(parent.to_owned(), zoom)),
                                ),
                        )
                    }),
            );
        let mut items = div().pl(scale(27.)).pt(scale(2.)).flex().flex_col();
        for (index, item) in task.subtasks.iter().take(shown).enumerate() {
            let (task_id, item_id) = (task.id.clone(), item.id.clone());
            let color = if item.completed {
                MUTED
            } else {
                TEXT_SECONDARY
            };
            items = items.child(line(
                div()
                    .id(SharedString::from(format!(
                        "canvas-task-item-{}-{index}",
                        node.id
                    )))
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(scale(6.))
                    .text_color(rgb(color))
                    .when(item.completed, |label| label.line_through())
                    .when(editable, |label| {
                        label
                            .cursor_pointer()
                            .hover(|label| label.text_color(rgb(TEXT)))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.mutate_task(
                                    task_id.clone(),
                                    TaskCommand::ToggleSubtask {
                                        subtask_id: item_id.clone(),
                                    },
                                    cx,
                                );
                            }))
                    })
                    .child(
                        icon(
                            if item.completed {
                                "small-tick"
                            } else {
                                "circle"
                            },
                            12,
                            color,
                        )
                        .size(scale(if item.completed { 12. } else { 8. })),
                    )
                    .child(
                        div()
                            .truncate()
                            .child(super::CanvasText::new(item.title.clone(), zoom)),
                    )
                    .into_any_element(),
            ));
        }
        if hidden > 0 {
            items = items.child(line(
                div()
                    .text_color(rgb(MUTED))
                    .child(super::CanvasText::new(format!("+{hidden} more"), zoom))
                    .into_any_element(),
            ));
        }
        body = body.child(items).child(div().flex_1());
        let waiting = waiting_label(&library.tasks, task);
        if waiting.is_some() || !task.subtasks.is_empty() || !task.child_task_ids.is_empty() {
            let children_done = task
                .child_task_ids
                .iter()
                .filter_map(|id| library.tasks.iter().find(|other| &other.id == id))
                .filter(|child| child.status == TaskStatus::Done)
                .count();
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(scale(10.))
                    .text_size(text(10.))
                    .line_height(scale(14.))
                    .when_some(waiting, |row, waiting| {
                        row.child(
                            div()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(scale(4.))
                                .text_color(rgb(WAITING))
                                .child(icon("time", 11, WAITING).size(scale(11.)))
                                .child(
                                    div()
                                        .truncate()
                                        .child(super::CanvasText::new(waiting, zoom)),
                                ),
                        )
                    })
                    .child(div().flex_1())
                    .when(!task.child_task_ids.is_empty(), |row| {
                        row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(scale(3.))
                                .text_color(rgb(MUTED))
                                .child(icon("diagram-tree", 11, MUTED).size(scale(11.)))
                                .child(super::CanvasText::new(
                                    format!("{children_done}/{}", task.child_task_ids.len()),
                                    zoom,
                                )),
                        )
                    })
                    .when(!task.subtasks.is_empty(), |row| {
                        row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(scale(3.))
                                .text_color(rgb(MUTED))
                                .child(icon("small-tick", 11, MUTED).size(scale(11.)))
                                .child(super::CanvasText::new(
                                    format!("{complete}/{}", task.subtasks.len()),
                                    zoom,
                                )),
                        )
                    }),
            );
        }
        body.into_any_element()
    }

    /// The inspector's task controls: its status, the Tasks page, and its
    /// relations with the Add relation menu.
    pub(super) fn render_canvas_task_inspector(
        &self,
        library: &AppSnapshot,
        node: &CanvasNode,
        task: &Task,
        cx: &mut Context<Self>,
    ) -> Div {
        let editable = self.client.is_some() && !self.tasks_busy(&task.id);
        let open = task.id.clone();
        let missing_count = self.canvas.active.as_ref().map_or(0, |active| {
            missing_related(library, &active.document.data, task).len()
        });
        let bounds = Rect::from(node);
        let below = Rect {
            x: bounds.x,
            y: bounds.y + bounds.height + 80,
            width: TASK_CARD_SIZE.0,
            height: TASK_CARD_SIZE.1,
        };
        let beside = Rect {
            x: bounds.x + bounds.width + 120,
            ..below
        };
        let beside = Rect {
            y: bounds.y,
            ..beside
        };
        let source = |side| Source {
            id: node.id.clone(),
            side,
        };
        let (sub_link, next_link) = (
            TaskLink {
                kind: TaskRelationKind::Parent,
                task_id: task.id.clone(),
            },
            TaskLink {
                kind: TaskRelationKind::BlockedBy,
                task_id: task.id.clone(),
            },
        );
        let (sub_source, next_source) = (
            source(super::edge_path::Side::Bottom),
            source(super::edge_path::Side::Right),
        );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .on_action(
                cx.listener(|this, _: &crate::ui::actions::SaveNote, _, cx| {
                    if this.tasks_relation_picker_open() {
                        this.submit_relation_picker(cx);
                    } else {
                        cx.propagate();
                    }
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(TASK_STATUSES.map(|status| {
                        let id = task.id.clone();
                        canvas_button(
                            SharedString::from(format!("canvas-task-status-{}", status.as_str())),
                            status_text(status),
                            task.status == status,
                        )
                        .when(
                            editable && task.status != status,
                            |button| {
                                button.on_click(cx.listener(move |this, _, _, cx| {
                                    this.mutate_task(
                                        id.clone(),
                                        TaskCommand::ChangeStatus { status },
                                        cx,
                                    )
                                }))
                            },
                        )
                    })),
            )
            .child(
                canvas_button("canvas-open-task", "Open in Tasks", false).on_click(cx.listener(
                    move |this, _, window, cx| this.show_task_in_tasks(&open, window, cx),
                )),
            )
            .when(missing_count > 0, |pane| {
                let node_id = node.id.clone();
                pane.child(
                    canvas_button(
                        "canvas-show-related",
                        format!("Show related tasks ({missing_count})"),
                        false,
                    )
                    .on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.show_related_task_cards(&node_id, cx)
                        }),
                    ),
                )
            })
            .when(editable, |pane| {
                pane.child(
                    canvas_button("canvas-add-subtask-card", "Add sub-task card", false).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.request_task_card(
                                below,
                                Some(sub_source.clone()),
                                Some(sub_link.clone()),
                                window,
                                cx,
                            )
                        }),
                    ),
                )
                .child(
                    canvas_button("canvas-add-next-step", "Add next step", false).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.request_task_card(
                                beside,
                                Some(next_source.clone()),
                                Some(next_link.clone()),
                                window,
                                cx,
                            )
                        }),
                    ),
                )
            })
            .child(self.render_task_relations_section(task, &library.tasks, cx))
    }
}

/// Where the related tasks a canvas lacks sit around a task's card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Around {
    Above,
    Below,
    Left,
    Right,
}

/// The related tasks of `task` with no card on the canvas, as their note
/// paths and where each goes.
fn missing_related(
    library: &AppSnapshot,
    data: &castle_runtime::JsonCanvas,
    task: &Task,
) -> Vec<(String, Around)> {
    let placed = data
        .nodes
        .iter()
        .filter_map(|node| task_for_node(library, node))
        .map(|task| task.id.as_str())
        .collect::<std::collections::HashSet<_>>();
    let groups = [
        (Around::Above, vec![task.parent_task_id.as_str()]),
        (
            Around::Below,
            task.child_task_ids.iter().map(String::as_str).collect(),
        ),
        (
            Around::Left,
            task.blocked_by_task_ids
                .iter()
                .map(String::as_str)
                .collect(),
        ),
        (
            Around::Right,
            task.blocking_task_ids
                .iter()
                .chain(&task.related_task_ids)
                .map(String::as_str)
                .collect(),
        ),
    ];
    let mut seen = std::collections::HashSet::new();
    let mut missing = Vec::new();
    for (around, ids) in groups {
        for id in ids {
            if id.is_empty() || placed.contains(id) || !seen.insert(id) {
                continue;
            }
            if let Some(path) = library
                .tasks
                .iter()
                .find(|other| other.id == id)
                .and_then(|other| task_source_file(library, other))
            {
                missing.push((path, around));
            }
        }
    }
    missing
}

/// Lays cards out around `origin`, each side's cards in a line.
pub(super) fn related_layout(origin: Rect, cards: &[(String, Around)]) -> Vec<(String, Rect)> {
    let (width, height) = TASK_CARD_SIZE;
    let (gap_x, gap_y, step) = (140, 100, 40);
    let mut counts = std::collections::HashMap::new();
    cards
        .iter()
        .map(|(path, around)| {
            let index = counts.entry(*around).or_insert(0i64);
            let n = *index;
            *index += 1;
            let (x, y) = match around {
                Around::Above => (origin.x + n * (width + step), origin.y - height - gap_y),
                Around::Below => (
                    origin.x + n * (width + step),
                    origin.y + origin.height + gap_y,
                ),
                Around::Left => (origin.x - width - gap_x, origin.y + n * (height + step)),
                Around::Right => (
                    origin.x + origin.width + gap_x,
                    origin.y + n * (height + step),
                ),
            };
            (
                path.clone(),
                Rect {
                    x,
                    y,
                    width,
                    height,
                },
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn related_cards_line_up_on_their_side() {
        let origin = Rect {
            x: 0,
            y: 0,
            width: 300,
            height: 170,
        };
        let cards = [
            ("a.md".to_owned(), Around::Below),
            ("b.md".to_owned(), Around::Below),
            ("c.md".to_owned(), Around::Left),
            ("d.md".to_owned(), Around::Above),
        ];
        let placed = related_layout(origin, &cards)
            .into_iter()
            .map(|(_, rect)| (rect.x, rect.y))
            .collect::<Vec<_>>();
        assert_eq!(placed, [(0, 270), (340, 270), (-440, 0), (0, -270)]);
    }

    #[test]
    fn taller_task_cards_show_more_checklist_items() {
        assert_eq!(checklist_lines(TASK_CARD_SIZE.1), 4);
        assert_eq!(checklist_lines(80), 0);
        assert_eq!(checklist_lines(300), 11);
    }
}
