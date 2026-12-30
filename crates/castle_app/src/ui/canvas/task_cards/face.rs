//! How a task card looks: its mark and title, then what is known about it.
//! Status, title, date, estimate and checklist are edited in place.

use std::time::Duration;

use castle_runtime::{
    AppSnapshot, CanvasNode, NO_EXCERPT, Task, TaskCommand, TaskStatus, TaskSubtask,
};
use chrono::Local;
use gpui::{
    Animation, AnimationExt, AnyElement, Context, Div, FontWeight, MouseButton, Role, SharedString,
    Stateful, Window, div, ease_out_quint, prelude::*, px, rgb, rgba,
};

use super::{
    super::{
        CanvasText, CastleApp, OpenCanvas,
        connections::Source,
        edge_path::Side,
        frame::CARD_BORDER,
        geometry::{Rect, display},
        structured::{CARD_LINE, CARD_SIDES, CARD_TEXT, CARD_TOP, MarkdownLayout},
        viewport::zoomed_font_size,
    },
    TASK_CARD_SIZE, TaskLink,
    menu::TaskField,
};
use crate::{
    theme::*,
    ui::{
        brick::{INK, Inks},
        icons::icon,
        tasks::{
            fields::estimate_label,
            readable_status,
            relations::{parent_title, waiting_label},
            stone,
        },
    },
};

/// Below this zoom the controls are too small to aim at, so the whole card
/// is a handle for selecting and moving it.
pub(in crate::ui::canvas) const CONTROL_ZOOM: f64 = 0.45;
const PULSE: Duration = Duration::from_millis(700);

// Board units.
const TITLE_LINE: f64 = 20.;
/// The status and the task this one is part of.
const DETAILS: f64 = 20.;
const LINE: f64 = CARD_LINE as f64;
/// The date, the estimate and the steps at the bottom of the card.
const FOOT: f64 = 22.;
const GAP: f64 = 5.;
/// The mark and the space after it.
const INDENT: f64 = 25.;
/// How far the ground of a word reaches beyond it.
const REACH: f64 = 6.;

/// A card lit because a status was just chosen on it.
pub(in crate::ui::canvas) struct Pulse {
    task_id: String,
    serial: u64,
}

/// How far a task has come: its sub-tasks and checklist items done, of all.
pub(super) fn progress(library: &AppSnapshot, task: &Task) -> (usize, usize) {
    let children = task
        .child_task_ids
        .iter()
        .filter_map(|id| library.tasks.iter().find(|other| &other.id == id));
    let (mut done, mut total) = (0, 0);
    for finished in children
        .map(|child| child.status == TaskStatus::Done)
        .chain(task.subtasks.iter().map(|item| item.completed))
    {
        total += 1;
        done += usize::from(finished);
    }
    (done, total)
}

/// How wide the words on a card can be.
fn text_width(width: i64) -> f64 {
    (width as f64 - 2. * (CARD_BORDER + CARD_SIDES as f64) - INDENT).max(1.)
}

/// How many lines fit between the status and the date of a card.
pub(super) fn body_lines(size: (i64, i64), title: &str) -> usize {
    let title_lines = if title.chars().count() as f64 * 8.4 > text_width(size.0) {
        2.
    } else {
        1.
    };
    let around = 2. * (CARD_BORDER + CARD_TOP as f64);
    let taken = around + title_lines * TITLE_LINE + DETAILS + FOOT + 2. * GAP;
    ((size.1 as f64 - taken) / LINE).floor().max(0.) as usize
}

/// How many of `items` checklist items to list in `lines`, leaving a line to
/// count the rest when they don't all fit.
pub(super) fn listed(items: usize, lines: usize) -> usize {
    if items <= lines {
        items
    } else {
        lines.saturating_sub(1)
    }
}

/// The checklist items to show when only `shown` fit, in their order: what is
/// left to do comes before what is done.
fn next_items(items: &[TaskSubtask], shown: usize) -> Vec<(usize, &TaskSubtask)> {
    let mut listed = items.iter().enumerate().collect::<Vec<_>>();
    listed.sort_by_key(|(_, item)| item.completed);
    listed.truncate(shown);
    listed.sort_by_key(|(index, _)| *index);
    listed
}

/// A clickable part of a card, which moves the card only when it is not live.
fn control(
    name: &str,
    node: &str,
    label: String,
    inks: Inks,
    live: bool,
    tab_stop: bool,
) -> Stateful<Div> {
    let id = SharedString::from(format!("canvas-task-{name}-{node}"));
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(label)
        .when(live, |control| {
            control
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        })
        .when(live && tab_stop, |control| {
            control
                .tab_index(0)
                .focus_visible(move |control| control.bg(rgba(inks.pointed)))
        })
}

impl CastleApp {
    /// Lets a card know when it is pointed at, and lights it for a moment
    /// when its status changes.
    pub(in crate::ui::canvas) fn frame_task_card(
        &self,
        card: Stateful<Div>,
        active: &OpenCanvas,
        node: &CanvasNode,
        task: &Task,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = node.id.clone();
        let light = self.card_inks(node).title << 8 | 0x3a;
        let pulse = active
            .pulse
            .as_ref()
            .filter(|pulse| pulse.task_id == task.id && !cx.reduce_motion())
            .map(|pulse| {
                div().absolute().inset_0().bg(rgba(light)).with_animation(
                    ("canvas-task-pulse", pulse.serial),
                    Animation::new(PULSE).with_easing(ease_out_quint()),
                    |light, shown| light.opacity(1. - shown),
                )
            });
        card.on_hover(
            cx.listener(move |this, over: &bool, _, cx| this.hover_task_card(&id, *over, cx)),
        )
        .children(pulse)
    }

    fn hover_task_card(&mut self, node: &str, over: bool, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let here = active.hovered.as_deref() == Some(node);
        if over == here || (!over && active.hovered.is_some() && !here) {
            return;
        }
        active.hovered = over.then(|| node.to_owned());
        cx.notify();
    }

    /// Changes a task's status from its card, and lights the card.
    pub(super) fn set_canvas_task_status(
        &mut self,
        task_id: &str,
        status: TaskStatus,
        cx: &mut Context<Self>,
    ) {
        if !self.task_editable(task_id) {
            return;
        }
        self.mutate_task(task_id.to_owned(), TaskCommand::ChangeStatus { status }, cx);
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let serial = active.pulse.as_ref().map_or(0, |pulse| pulse.serial) + 1;
        active.pulse = Some(Pulse {
            task_id: task_id.to_owned(),
            serial,
        });
        let timer = cx.background_executor().timer(PULSE);
        cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(active) = &mut this.canvas.active
                    && active
                        .pulse
                        .as_ref()
                        .is_some_and(|pulse| pulse.serial == serial)
                {
                    active.pulse = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The face of a task card.
    pub(in crate::ui::canvas) fn render_task_face(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        node: &CanvasNode,
        task: &Task,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let zoom = active.viewport.zoom;
        let scale = |size: f64| px(display(size * zoom));
        let rect = active.rect_for(node);
        let lines = body_lines((rect.width, rect.height), &task.title);
        let layout = MarkdownLayout {
            zoom,
            width: px(text_width(rect.width) as f32),
            measuring: false,
            inks: self.card_inks(node),
            text: window.text_system(),
            heights: None,
        };
        let body = self.task_card_body(library, active, node, task, (layout, lines), cx);
        div()
            .size_full()
            .min_h_0()
            .px(scale(CARD_SIDES.into()))
            .py(scale(CARD_TOP.into()))
            .flex()
            .flex_col()
            .child(self.task_card_title(active, node, task, window, cx))
            .child(self.task_card_details(library, active, node, task, window, cx))
            .child(body)
            .child(self.task_card_foot(library, active, node, task, window, cx))
            .into_any_element()
    }

    /// Whether the controls on a task's card take clicks.
    fn task_controls_live(&self, active: &OpenCanvas, task: &Task) -> bool {
        active.viewport.zoom >= CONTROL_ZOOM
            && active.tool.is_none()
            && !active.connection.picking()
            && !active.inline_text
            && self.task_editable(&task.id)
    }

    /// The status, which opens the other statuses, then the parent's title
    /// and, under the pointer, a sub-task to add and the task's details.
    fn task_card_details(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        node: &CanvasNode,
        task: &Task,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let zoom = active.viewport.zoom;
        let scale = |size: f64| px(display(size * zoom));
        let inks = self.card_inks(node);
        let selected = active.selected.contains(&node.id);
        let live = self.task_controls_live(active, task);
        let open = active.task_menu_on(&node.id, TaskField::Status);
        let status = control(
            "status",
            &node.id,
            format!("Status, {}", readable_status(task.status)),
            inks,
            live,
            selected,
        )
        .px(scale(REACH))
        .rounded(scale(5.))
        .when(open, |status| status.bg(rgba(inks.pointed)))
        .text_color(rgb(inks.status(stone::status_tone(task.status))))
        .font_weight(FontWeight::MEDIUM)
        .child(CanvasText::new(readable_status(task.status), zoom))
        .when(live && !open, |status| {
            status.hover(move |status| status.bg(rgba(inks.pointed)))
        });
        let shown = active.shows_card_tools(&node.id);
        let tool = |name: &'static str, glyph: &'static str, label: &'static str| {
            control(
                name,
                &node.id,
                label.to_owned(),
                inks,
                live && shown,
                selected,
            )
            .size(scale(DETAILS))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(scale(5.))
            .opacity(if shown { 1. } else { 0. })
            .when(live && shown, |tool| {
                tool.hover(move |tool| tool.bg(rgba(inks.pointed)))
            })
            .child(icon(glyph, 14, inks.body).size(scale(13.)))
        };
        let bounds = Rect::from(node);
        let below = Rect {
            y: bounds.y + bounds.height + 80,
            width: TASK_CARD_SIZE.0,
            height: TASK_CARD_SIZE.1,
            ..bounds
        };
        let source = Source {
            id: node.id.clone(),
            side: Side::Bottom,
        };
        let link = TaskLink {
            kind: castle_runtime::TaskRelationKind::Parent,
            task_id: task.id.clone(),
        };
        let details = node.id.clone();
        div()
            .flex_none()
            .h(scale(DETAILS))
            .pl(scale(INDENT - REACH))
            .flex()
            .items_center()
            .text_size(zoomed_font_size(12., zoom))
            .line_height(scale(DETAILS))
            .child(self.task_field(
                active,
                node,
                task,
                TaskField::Status,
                live,
                status,
                window,
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(inks.faint))
                    .children(
                        parent_title(&library.tasks, task)
                            .map(|parent| CanvasText::new(format!("Part of {parent}"), zoom)),
                    ),
            )
            .child(
                tool("add", "plus", "Add a sub-task").when(live && shown, |tool| {
                    tool.on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.request_task_card(
                            below,
                            Some(source.clone()),
                            Some(link.clone()),
                            window,
                            cx,
                        );
                    }))
                }),
            )
            .child(tool("details", "more", "Task details").mr(scale(-4.)).when(
                live && shown,
                |tool| {
                    tool.on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.activate_canvas_card(&details, window, cx);
                    }))
                },
            ))
    }

    /// The mark, which finishes or reopens the task, and the title, which a
    /// double-click renames.
    fn task_card_title(
        &self,
        active: &OpenCanvas,
        node: &CanvasNode,
        task: &Task,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let zoom = active.viewport.zoom;
        let scale = |size: f64| px(display(size * zoom));
        let inks = self.card_inks(node);
        let done = task.status == TaskStatus::Done;
        let live = self.task_controls_live(active, task);
        let selected = active.selected.contains(&node.id);
        let task_id = task.id.clone();
        let check = control(
            "check",
            &node.id,
            if done {
                format!("Mark {} as not done", task.title)
            } else {
                format!("Complete {}", task.title)
            },
            inks,
            live,
            selected,
        )
        // The ground of the mark reaches 3 beyond it on each side.
        .mx(scale(-3.))
        .size(scale(TITLE_LINE))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(scale(6.))
        .child(stone::scaled_task_mark(
            task,
            inks == Inks::ON_WHITE,
            zoom as f32,
        ))
        .when(live, |check| {
            check
                .hover(move |check| check.bg(rgba(inks.pointed)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let next = if done {
                        TaskStatus::Todo
                    } else {
                        TaskStatus::Done
                    };
                    this.set_canvas_task_status(&task_id, next, cx);
                }))
        });
        let node_id = node.id.clone();
        // Not a control: a press on the title still moves the card.
        let title = div()
            .id(SharedString::from(format!("canvas-task-title-{node_id}")))
            .debug_selector({
                let selector = format!("canvas-task-title-{node_id}");
                move || selector
            })
            .min_w_0()
            .font_family(HEAD_FONT)
            .text_size(zoomed_font_size(15., zoom))
            .line_height(scale(TITLE_LINE))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(
                match (inks == Inks::ON_WHITE, task.status.is_closed()) {
                    (false, true) => inks.faint,
                    _ => inks.title,
                },
            ))
            .line_clamp(2)
            .text_ellipsis()
            .child(CanvasText::new(task.title.clone(), zoom))
            .when(live, |title| {
                title.on_click(
                    cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                        if event.click_count() == 2 {
                            cx.stop_propagation();
                            this.open_task_menu(&node_id, TaskField::Title, window, cx);
                        }
                    }),
                )
            });
        div()
            .flex_none()
            .flex()
            .items_start()
            .gap(scale(INDENT - 14.))
            .child(check)
            .child(
                div()
                    .relative()
                    .min_w_0()
                    .flex_1()
                    .child(title)
                    .children(self.render_task_menu(
                        active,
                        node,
                        task,
                        TaskField::Title,
                        window,
                        cx,
                    )),
            )
    }

    /// What the task waits on and its checklist, or its notes without one.
    fn task_card_body(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        node: &CanvasNode,
        task: &Task,
        (layout, mut lines): (MarkdownLayout, usize),
        cx: &mut Context<Self>,
    ) -> Div {
        let zoom = layout.zoom;
        let inks = layout.inks;
        let on_white = inks == Inks::ON_WHITE;
        let scale = |size: f64| px(display(size * zoom));
        let live = self.task_controls_live(active, task);
        let mut body = div()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .mt(scale(GAP))
            .mb(scale(GAP))
            .pl(scale(INDENT))
            .flex()
            .flex_col()
            .text_size(zoomed_font_size(CARD_TEXT.into(), zoom))
            .line_height(scale(LINE))
            .text_color(rgb(inks.body));
        let words = |text: String| {
            div()
                .min_w_0()
                .truncate()
                .child(CanvasText::new(text, zoom))
        };
        if let Some(waiting) = waiting_label(&library.tasks, task).filter(|_| lines > 0) {
            body = body.child(
                words(waiting)
                    .flex_none()
                    .text_color(rgb(StatusTone::Waiting.ink(on_white))),
            );
            lines -= 1;
        }
        if task.subtasks.is_empty() {
            let written = !task.description.is_empty() && task.description != NO_EXCERPT;
            return body.when(lines > 0 && written, |body| {
                let blocks = active.markdown.borrow_mut().blocks_for(&task.description);
                body.child(
                    div()
                        .flex()
                        .flex_col()
                        .max_h(scale(LINE * lines as f64))
                        .overflow_hidden()
                        .line_clamp(lines)
                        .children(self.canvas_markdown_children(
                            &blocks[..blocks.len().min(lines)],
                            &task.note_id,
                            library,
                            layout,
                            None,
                            cx,
                        )),
                )
            });
        }
        let shown = listed(task.subtasks.len(), lines);
        for (index, item) in next_items(&task.subtasks, shown) {
            let (task_id, item_id) = (task.id.clone(), item.id.clone());
            let line = div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(scale(9.))
                .child(stone::step_square(item.completed, on_white, zoom as f32))
                .child(words(item.title.clone()));
            body = body.child(
                control(
                    &format!("item-{index}"),
                    &node.id,
                    item.title.clone(),
                    inks,
                    live,
                    false,
                )
                .min_w_0()
                .flex_none()
                .rounded(scale(4.))
                .when(item.completed, |line| line.text_color(rgb(inks.faint)))
                .when(live, |line| {
                    let ground = rgba(inks.ground);
                    line.hover(move |line| line.bg(ground))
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
                .child(line),
            );
        }
        let hidden = task.subtasks.len() - shown;
        body.when(hidden > 0 && lines > 0, |body| {
            body.child(
                div()
                    .pl(scale(18.))
                    .text_color(rgb(inks.faint))
                    .child(CanvasText::new(format!("{hidden} more"), zoom)),
            )
        })
    }

    /// When the task is due and how long it takes, each opening its editor,
    /// and how much of it is done.
    fn task_card_foot(
        &self,
        library: &AppSnapshot,
        active: &OpenCanvas,
        node: &CanvasNode,
        task: &Task,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let zoom = active.viewport.zoom;
        let scale = |size: f64| px(display(size * zoom));
        let inks = self.card_inks(node);
        let on_white = inks == Inks::ON_WHITE;
        let live = self.task_controls_live(active, task);
        let selected = active.selected.contains(&node.id);
        let shown = active.shows_card_tools(&node.id);
        let today = Local::now().date_naive();
        let late = stone::is_late(task, today);
        let word = |field: TaskField, label: Option<String>| {
            let (name, empty, spoken) = match field {
                TaskField::Due => ("due", "Date", "Due date"),
                _ => ("estimate", "Estimate", "Estimate"),
            };
            let open = active.task_menu_on(&node.id, field);
            // What isn't set only offers itself on the card in use.
            let there = label.is_some() || shown || open;
            let live = live && there;
            let late = late && field == TaskField::Due;
            control(
                name,
                &node.id,
                format!("{spoken}, {}", label.as_deref().unwrap_or("not set")),
                inks,
                live,
                selected,
            )
            .h(scale(FOOT))
            .px(scale(REACH))
            .rounded(scale(5.))
            .text_size(zoomed_font_size(12.5, zoom))
            .line_height(scale(FOOT))
            .text_color(rgb(match &label {
                Some(_) => inks.body,
                None => inks.faint,
            }))
            .opacity(if there { 1. } else { 0. })
            .when(late, |date| {
                // A date that has passed sits a little crooked.
                date.top(scale(3.))
                    .left(scale(2.))
                    .px(scale(9.))
                    .bg(rgb(if on_white { INK } else { stone::LOOSE_CARD }))
                    .text_color(rgb(DANGER))
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(open && !late, |word| word.bg(rgba(inks.pointed)))
            .when(live && !open && !late, |word| {
                word.hover(move |word| word.bg(rgba(inks.pointed)))
            })
            .child(CanvasText::new(
                label.unwrap_or_else(|| empty.to_owned()),
                zoom,
            ))
        };
        let due = word(TaskField::Due, stone::due_word(task, today));
        let estimate = word(
            TaskField::Estimate,
            (task.estimate_minutes > 0).then(|| estimate_label(task.estimate_minutes)),
        );
        let (done, total) = progress(library, task);
        div()
            .flex_none()
            .h(scale(FOOT))
            .pl(scale(INDENT - REACH))
            .flex()
            .items_center()
            .gap(scale(4.))
            .child(self.task_field(active, node, task, TaskField::Due, live, due, window, cx))
            .child(self.task_field(
                active,
                node,
                task,
                TaskField::Estimate,
                live,
                estimate,
                window,
                cx,
            ))
            .child(div().flex_1())
            .when(total > stone::MOST_STEPS, |foot| {
                foot.child(
                    div()
                        .flex_none()
                        .text_size(zoomed_font_size(12.5, zoom))
                        .line_height(scale(FOOT))
                        .text_color(rgb(inks.faint))
                        .child(CanvasText::new(format!("{done} of {total}"), zoom)),
                )
            })
            .when((1..=stone::MOST_STEPS).contains(&total), |foot| {
                let steps = (0..total).map(|step| step < done);
                foot.child(stone::squares(steps, on_white, zoom as f32).flex_none())
            })
    }

    /// A control with the editor it opens, anchored beneath it.
    #[allow(clippy::too_many_arguments)]
    fn task_field(
        &self,
        active: &OpenCanvas,
        node: &CanvasNode,
        task: &Task,
        field: TaskField,
        live: bool,
        control: Stateful<Div>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = node.id.clone();
        // The press that dismisses an open editor must not open it again, so
        // its control takes no click until the editor is gone.
        let opens = live && !active.task_menu_on(&node.id, field);
        div()
            .relative()
            .flex_none()
            .child(control.when(opens, |control| {
                control.on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.open_task_menu(&id, field, window, cx);
                }))
            }))
            .children(self.render_task_menu(active, node, task, field, window, cx))
    }
}

impl OpenCanvas {
    /// Whether a task card shows the tools that wait for the pointer. A
    /// finger has no pointer, so a selected card shows them too.
    fn shows_card_tools(&self, node: &str) -> bool {
        self.hovered.as_deref() == Some(node) || self.selected.contains(node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taller_cards_and_shorter_titles_leave_more_lines() {
        let title = "Sketch the homepage";
        assert_eq!(body_lines(TASK_CARD_SIZE, title), 3);
        let long = "Sketch the homepage with the new navigation and hero";
        assert_eq!(body_lines(TASK_CARD_SIZE, long), 2);
        assert_eq!(body_lines((300, 80), title), 0);
        assert!(body_lines((300, 320), title) > 8);
    }

    #[test]
    fn a_long_checklist_keeps_a_line_for_the_rest() {
        assert_eq!(listed(3, 3), 3);
        assert_eq!(listed(4, 3), 2);
        assert_eq!(listed(2, 0), 0);
    }

    #[test]
    fn a_short_checklist_shows_what_is_left_to_do() {
        let items = [true, false, true, false].map(|completed| TaskSubtask {
            id: String::new(),
            title: String::new(),
            completed,
        });
        let shown = |count| {
            let items = next_items(&items, count);
            items.iter().map(|(index, _)| *index).collect::<Vec<_>>()
        };
        assert_eq!(shown(2), [1, 3]);
        assert_eq!(shown(3), [0, 1, 3]);
        assert_eq!(shown(4), [0, 1, 2, 3]);
    }
}
