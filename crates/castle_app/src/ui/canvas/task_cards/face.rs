//! How a task card looks: its frame in the colour of its status, and a face
//! whose status, title, date, estimate and checklist are edited in place.

use std::time::Duration;

use castle_runtime::{
    AppSnapshot, CanvasNode, NO_EXCERPT, Task, TaskCommand, TaskStatus, TaskSubtask,
};
use chrono::Local;
use gpui::{
    Animation, AnimationExt, AnyElement, BoxShadow, Context, Div, FontWeight, MouseButton, Pixels,
    Role, SharedString, Stateful, Window, div, ease_out_quint, point, prelude::*, px, relative,
    rgb, rgba,
};

use super::{
    super::{
        CanvasText, CastleApp, OpenCanvas, connections::Source, edge_path::Side, geometry::Rect,
        geometry::display, structured::MarkdownLayout, viewport::zoomed_font_size,
    },
    TASK_CARD_SIZE, TaskLink,
    menu::TaskField,
};
use crate::{
    theme::*,
    ui::{
        icons::{icon, motion},
        tasks::{
            due_color, due_label,
            fields::estimate_label,
            readable_status,
            relations::{parent_title, waiting_label},
            status_color, status_icon, task_date,
        },
    },
};

/// Below this zoom the controls are too small to aim at, so the whole card
/// is a handle for selecting and moving it.
pub(in crate::ui::canvas) const CONTROL_ZOOM: f64 = 0.45;
const SURFACE: u32 = 0x151515;
/// A chip that offers to set something, on the card's surface.
const UNSET: u32 = 0x8c8c8c;
const PULSE: Duration = Duration::from_millis(700);

// Board units.
const PADDING: f64 = 13.;
const HEADER: f64 = 20.;
const TITLE_LINE: f64 = 19.;
const LINE: f64 = 18.;
const CHIP: f64 = 22.;
const BAR: f64 = 3.;
const GAP: f64 = 7.;
/// The checkbox and the space after it.
const INDENT: f64 = 27.;

/// The colour a status gives a card's frame and the arrows leaving it.
pub(in crate::ui::canvas) fn status_ink(status: TaskStatus) -> u32 {
    match status {
        // Work not started stays quiet beside work under way.
        TaskStatus::Todo => 0x9a9a9a,
        status => status_color(status),
    }
}

/// A card lit in the colour of the status just chosen on it.
pub(in crate::ui::canvas) struct Pulse {
    task_id: String,
    ink: u32,
    serial: u64,
}

/// What the frame of a task card shows besides its status.
#[derive(Clone, Copy)]
pub(in crate::ui::canvas) struct FrameState {
    /// The colour the card was given on the board.
    pub(in crate::ui::canvas) accent: Option<u32>,
    pub(in crate::ui::canvas) selected: bool,
    pub(in crate::ui::canvas) hovered: bool,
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

/// How many lines fit between the title and the chips of a card.
pub(super) fn body_lines(size: (i64, i64), title: &str, progress: bool) -> usize {
    let width = (size.0 as f64 - 2. * PADDING - INDENT).max(1.);
    let title_lines = if title.chars().count() as f64 * 7.6 > width {
        2.
    } else {
        1.
    };
    let bar = if progress { BAR + GAP } else { 0. };
    let taken = 2. * PADDING + HEADER + title_lines * TITLE_LINE + CHIP + bar + 3. * GAP;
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

/// The round status mark on a task card and in its menu.
pub(super) fn status_mark(status: TaskStatus, scale: impl Fn(f64) -> Pixels) -> Div {
    let ink = status_ink(status);
    let mark = div()
        .relative()
        .size(scale(16.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border(scale(1.6))
        .border_color(rgb(ink));
    match status {
        TaskStatus::Todo => mark,
        TaskStatus::InProgress => mark.child(div().size(scale(7.)).rounded_full().bg(rgb(ink))),
        TaskStatus::InReview => mark.child(
            div()
                .size(scale(7.))
                .rounded_full()
                .border(scale(1.6))
                .border_color(rgb(ink)),
        ),
        TaskStatus::Blocked => {
            mark.child(div().w(scale(7.)).h(scale(2.)).rounded_full().bg(rgb(ink)))
        }
        TaskStatus::Done => mark.bg(rgb(ink)),
        TaskStatus::Failed | TaskStatus::Cancelled => mark
            .border_0()
            .child(icon(status_icon(status), 16, ink).size(scale(16.))),
    }
    .child(motion::check(
        status == TaskStatus::Done,
        scale(14.),
        CANVAS,
    ))
}

/// A clickable part of a card, which moves the card only when it is not live.
fn control(name: &str, node: &str, label: String, live: bool, tab_stop: bool) -> Stateful<Div> {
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
                .focus_visible(|control| control.bg(rgba(0xffffff2e)))
        })
}

impl CastleApp {
    /// Gives a card the frame of a task: rounded, raised off the board, and
    /// outlined in the colour of its status.
    pub(in crate::ui::canvas) fn frame_task_card(
        &self,
        card: Stateful<Div>,
        active: &OpenCanvas,
        node: &CanvasNode,
        task: &Task,
        state: FrameState,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let zoom = active.viewport.zoom;
        let scale = |size: f64| px(display(size * zoom));
        let ink = status_ink(task.status);
        let raised = state.hovered || state.selected;
        let shadow = |color: gpui::Rgba, y: f64, blur: f64, spread: f64| BoxShadow {
            color: color.into(),
            offset: point(px(0.), scale(y)),
            blur_radius: scale(blur),
            spread_radius: scale(spread),
            inset: false,
        };
        let mut shadows = vec![if raised {
            shadow(rgba(0x000000b0), 10., 26., 0.)
        } else {
            shadow(rgba(0x00000080), 3., 10., 0.)
        }];
        if raised {
            // Light in the status colour lifts the card under the pointer.
            shadows.push(shadow(rgba(ink << 8 | 0x2e), 0., 22., 1.));
        }
        if state.selected {
            shadows.push(shadow(rgb(ACCENT_HOVER), 0., 0., 1.8));
        }
        let tint = state
            .accent
            .map_or(rgba(ink << 8 | 0x0f), |accent| rgba(accent << 8 | 0x24));
        let id = node.id.clone();
        let pulse = active
            .pulse
            .as_ref()
            .filter(|pulse| pulse.task_id == task.id && !cx.reduce_motion())
            .map(|pulse| {
                div()
                    .absolute()
                    .inset_0()
                    .rounded(scale(11.))
                    .border(scale(2.))
                    .border_color(rgb(pulse.ink))
                    .bg(rgba(pulse.ink << 8 | 0x33))
                    .with_animation(
                        ("canvas-task-pulse", pulse.serial),
                        Animation::new(PULSE).with_easing(ease_out_quint()),
                        |light, shown| light.opacity(1. - shown),
                    )
            });
        card.border(scale(1.2))
            .border_color(rgba(ink << 8 | if raised { 0xe6 } else { 0x73 }))
            .rounded(scale(12.))
            .bg(rgb(SURFACE).blend(tint))
            .shadow(shadows)
            .on_hover(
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
            ink: status_ink(status),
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
        let (done, total) = progress(library, task);
        let ink = status_ink(task.status);
        let rect = active.rect_for(node);
        let lines = body_lines((rect.width, rect.height), &task.title, total > 0);
        let layout = MarkdownLayout {
            zoom,
            width: px((rect.width as f64 - 2. * PADDING - INDENT).max(1.) as f32),
            measuring: false,
            text: window.text_system(),
            heights: None,
        };
        let body = self.task_card_body(library, active, node, task, (layout, lines), cx);
        div()
            .size_full()
            .min_h_0()
            .p(scale(PADDING))
            .flex()
            .flex_col()
            .gap(scale(GAP))
            .child(self.task_card_header(library, active, node, task, window, cx))
            .child(self.task_card_title(active, node, task, window, cx))
            .child(body)
            .when(total > 0, |face| {
                let share = done as f32 / total as f32;
                let ink = if done == total {
                    status_ink(TaskStatus::Done)
                } else {
                    ink
                };
                face.child(
                    div()
                        .flex_none()
                        .h(scale(BAR))
                        .w_full()
                        .rounded_full()
                        .bg(rgba(0xffffff1a))
                        .child(
                            div()
                                .h_full()
                                .w(relative(share))
                                .rounded_full()
                                .bg(rgb(ink)),
                        ),
                )
            })
            .child(self.task_card_chips(active, node, task, (done, total), window, cx))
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
    fn task_card_header(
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
        let ink = status_ink(task.status);
        let selected = active.selected.contains(&node.id);
        let live = self.task_controls_live(active, task);
        let open = active.task_menu_on(&node.id, TaskField::Status);
        let pill = control(
            "status",
            &node.id,
            format!("Status, {}", readable_status(task.status)),
            live,
            selected,
        )
        .h(scale(HEADER))
        .pl(scale(8.))
        .pr(scale(5.))
        .flex()
        .items_center()
        .gap(scale(3.))
        .rounded_full()
        .bg(rgba(ink << 8 | if open { 0x4d } else { 0x26 }))
        .text_color(rgb(ink))
        .text_size(zoomed_font_size(10.5, zoom))
        .line_height(scale(HEADER))
        .font_weight(FontWeight::MEDIUM)
        .child(CanvasText::new(readable_status(task.status), zoom))
        .child(icon("chevron-down", 12, ink).size(scale(11.)))
        .when(live, |pill| {
            pill.hover(|pill| pill.bg(rgba(ink << 8 | 0x47)))
        });
        let shown = active.shows_card_tools(&node.id);
        let tool = |name: &'static str, glyph: &'static str, label: &'static str| {
            control(name, &node.id, label.to_owned(), live && shown, selected)
                .size(scale(HEADER))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(scale(5.))
                .opacity(if shown { 1. } else { 0. })
                .when(live && shown, |tool| {
                    tool.hover(|tool| tool.bg(rgba(0xffffff1f)))
                })
                .child(icon(glyph, 14, TEXT_SECONDARY).size(scale(13.)))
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
            .h(scale(HEADER))
            .flex()
            .items_center()
            .gap(scale(6.))
            .child(self.task_field(
                active,
                node,
                task,
                TaskField::Status,
                live,
                pill,
                window,
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(scale(4.))
                    .text_size(zoomed_font_size(10., zoom))
                    .line_height(scale(HEADER))
                    .text_color(rgb(MUTED))
                    .when_some(parent_title(&library.tasks, task), |row, parent| {
                        row.child(icon("diagram-tree", 11, MUTED).size(scale(10.)))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .child(CanvasText::new(parent.to_owned(), zoom)),
                            )
                    }),
            )
            .when(active.local_path.is_none(), |header| {
                header.child(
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
            })
            .child(
                tool("details", "more", "Task details").when(live && shown, |tool| {
                    tool.on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.activate_canvas_card(&details, window, cx);
                    }))
                }),
            )
    }

    /// The checkbox, which finishes or reopens the task, and the title,
    /// which a double-click renames.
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
            live,
            selected,
        )
        .mt(scale(1.5))
        .flex_none()
        .rounded_full()
        .child(status_mark(task.status, scale))
        .when(live, |check| {
            check
                .hover(|check| check.bg(rgba(status_ink(TaskStatus::Done) << 8 | 0x66)))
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
            .text_size(zoomed_font_size(14.5, zoom))
            .line_height(scale(TITLE_LINE))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(if done { MUTED } else { TEXT }))
            .when(done, |title| title.line_through())
            .line_clamp(2)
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
            .gap(scale(INDENT - 16.))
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
        let scale = |size: f64| px(display(size * zoom));
        let live = self.task_controls_live(active, task);
        let mut body = div()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .pl(scale(INDENT))
            .flex()
            .flex_col()
            .text_size(zoomed_font_size(11.5, zoom))
            .line_height(scale(LINE));
        let row = |glyph: &'static str, size: f64, ink: u32, text: String| {
            div()
                .min_w_0()
                .flex_none()
                .flex()
                .items_center()
                .gap(scale(6.))
                .text_color(rgb(ink))
                .child(
                    div()
                        .w(scale(12.))
                        .flex_none()
                        .flex()
                        .justify_center()
                        .child(icon(glyph, 12, ink).size(scale(size))),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(CanvasText::new(text, zoom)),
                )
        };
        if let Some(waiting) = waiting_label(&library.tasks, task) {
            body = body.child(row("time", 11., WAITING, waiting));
            lines = lines.saturating_sub(1);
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
            let (glyph, size, ink) = if item.completed {
                ("small-tick", 13., MUTED)
            } else {
                ("circle", 9., TEXT_SECONDARY)
            };
            let line = row(glyph, size, ink, item.title.clone());
            body = body.child(
                control(
                    &format!("item-{index}"),
                    &node.id,
                    item.title.clone(),
                    live,
                    false,
                )
                .min_w_0()
                .flex_none()
                .when(item.completed, |line| line.line_through())
                .when(live, |line| {
                    line.hover(|line| line.opacity(0.75)).on_click(cx.listener(
                        move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.mutate_task(
                                task_id.clone(),
                                TaskCommand::ToggleSubtask {
                                    subtask_id: item_id.clone(),
                                },
                                cx,
                            );
                        },
                    ))
                })
                .child(line),
            );
        }
        let hidden = task.subtasks.len() - shown;
        body.when(hidden > 0 && lines > 0, |body| {
            body.child(
                div()
                    .pl(scale(18.))
                    .text_color(rgb(MUTED))
                    .child(CanvasText::new(format!("+{hidden} more"), zoom)),
            )
        })
    }

    /// When the task is due and how long it takes, each opening its editor,
    /// and how much of it is done.
    fn task_card_chips(
        &self,
        active: &OpenCanvas,
        node: &CanvasNode,
        task: &Task,
        (done, total): (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let zoom = active.viewport.zoom;
        let scale = |size: f64| px(display(size * zoom));
        let live = self.task_controls_live(active, task);
        let selected = active.selected.contains(&node.id);
        let today = Local::now().date_naive();
        let chip = |field: TaskField, glyph: &'static str, label: Option<String>, ink: u32| {
            let (name, empty, spoken) = match field {
                TaskField::Due => ("due", "Date", "Due date"),
                _ => ("estimate", "Estimate", "Estimate"),
            };
            let ink = if label.is_some() { ink } else { UNSET };
            let rest = match (&label, ink) {
                (None, _) => rgba(0xffffff00),
                (Some(_), DANGER | ACCENT_HOVER) => rgba(ink << 8 | 0x24),
                (Some(_), _) => rgba(0xffffff12),
            };
            let open = active.task_menu_on(&node.id, field);
            control(
                name,
                &node.id,
                format!("{spoken}, {}", label.as_deref().unwrap_or("not set")),
                live,
                selected,
            )
            .h(scale(CHIP))
            .px(scale(7.))
            .flex()
            .items_center()
            .gap(scale(5.))
            .rounded(scale(6.))
            .bg(if open { rgba(0xffffff2e) } else { rest })
            .text_color(rgb(ink))
            .text_size(zoomed_font_size(11., zoom))
            .line_height(scale(CHIP))
            .when(live, |chip| chip.hover(|chip| chip.bg(rgba(0xffffff24))))
            .child(icon(glyph, 12, ink).size(scale(11.)))
            .child(CanvasText::new(
                label.unwrap_or_else(|| empty.to_owned()),
                zoom,
            ))
        };
        let due = chip(
            TaskField::Due,
            if task.recurrence.is_some() {
                "repeat"
            } else {
                "calendar"
            },
            task_date(task).map(|_| due_label(task, today)),
            match due_color(task, today) {
                MUTED => TEXT_SECONDARY,
                urgent => urgent,
            },
        );
        let estimate = chip(
            TaskField::Estimate,
            "stopwatch",
            (task.estimate_minutes > 0).then(|| estimate_label(task.estimate_minutes)),
            TEXT_SECONDARY,
        );
        div()
            .flex_none()
            .h(scale(CHIP))
            .flex()
            .items_center()
            .gap(scale(6.))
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
            .when(total > 0, |row| {
                row.child(div().flex_1()).child(
                    div()
                        .flex_none()
                        .text_size(zoomed_font_size(11., zoom))
                        .line_height(scale(CHIP))
                        .text_color(rgb(MUTED))
                        .child(CanvasText::new(format!("{done}/{total}"), zoom)),
                )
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
        assert_eq!(body_lines(TASK_CARD_SIZE, title, true), 2);
        assert_eq!(body_lines(TASK_CARD_SIZE, title, false), 3);
        let long = "Sketch the homepage with the new navigation and hero";
        assert!(body_lines(TASK_CARD_SIZE, long, true) < 2);
        assert_eq!(body_lines((300, 80), title, false), 0);
        assert!(body_lines((300, 320), title, true) > 8);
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
