//! Relations between tasks: a parent and its sub-tasks, blockers and the
//! tasks they block, and related tasks. Each is stored once, in one task's
//! frontmatter, and the library fills in the other side; see
//! `castle_core::tasks`. This module lists them on the task screens and
//! runs the picker that adds one.

use std::collections::{HashMap, HashSet};

use castle_runtime::{
    CreateTaskInput, MutateTaskInput, Task, TaskCommand, TaskFields, TaskMutationResult,
    TaskRelationKind, TaskStatus,
};
use gpui::{
    AnyElement, Context, Div, Entity, Focusable, FontWeight, SharedString, Window, div, prelude::*,
    px, rgb,
};
use gpui_kit::component::{
    Sizable,
    button::{Button, ButtonVariants},
    input::{InputEvent, InputState},
    menu::{DropdownMenu, PopupMenuItem},
};

use super::{CastleApp, TaskEdit, readable_status, status_color, status_icon};
use crate::{
    theme::*,
    ui::{actions::SaveNote, controls::form_input, icons::icon},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum RelationLayout {
    Inline,
    Inspector,
}

/// The relations in the order the Add relation menu offers them.
pub(in crate::ui) const RELATION_KINDS: [TaskRelationKind; 5] = [
    TaskRelationKind::Child,
    TaskRelationKind::Parent,
    TaskRelationKind::BlockedBy,
    TaskRelationKind::Blocking,
    TaskRelationKind::Related,
];

/// The most tasks the picker lists at once.
const MAX_CANDIDATES: usize = 40;

/// The heading over a task's relations of one kind.
pub(in crate::ui) fn relation_heading(kind: TaskRelationKind) -> &'static str {
    match kind {
        TaskRelationKind::Parent => "Parent",
        TaskRelationKind::Child => "Sub-tasks",
        TaskRelationKind::BlockedBy => "Blocked by",
        TaskRelationKind::Blocking => "Blocking",
        TaskRelationKind::Related => "Related",
    }
}

/// The Add relation menu's item for a kind.
pub(in crate::ui) fn relation_menu_label(kind: TaskRelationKind) -> &'static str {
    match kind {
        TaskRelationKind::Parent => "Parent task…",
        TaskRelationKind::Child => "Sub-task…",
        TaskRelationKind::BlockedBy => "Blocked by…",
        TaskRelationKind::Blocking => "Blocking…",
        TaskRelationKind::Related => "Related task…",
    }
}

pub(in crate::ui) fn relation_icon(kind: TaskRelationKind) -> &'static str {
    match kind {
        TaskRelationKind::Parent => "arrow-top-right",
        TaskRelationKind::Child => "diagram-tree",
        TaskRelationKind::BlockedBy => "time",
        TaskRelationKind::Blocking => "arrow-right",
        TaskRelationKind::Related => "link",
    }
}

/// The ids of the tasks `task` has as `kind`.
pub(in crate::ui) fn related_ids(task: &Task, kind: TaskRelationKind) -> Vec<&str> {
    match kind {
        TaskRelationKind::Parent => Some(task.parent_task_id.as_str())
            .filter(|id| !id.is_empty())
            .into_iter()
            .collect(),
        TaskRelationKind::Child => task.child_task_ids.iter().map(String::as_str).collect(),
        TaskRelationKind::BlockedBy => task
            .blocked_by_task_ids
            .iter()
            .map(String::as_str)
            .collect(),
        TaskRelationKind::Blocking => task.blocking_task_ids.iter().map(String::as_str).collect(),
        TaskRelationKind::Related => task.related_task_ids.iter().map(String::as_str).collect(),
    }
}

/// The unfinished tasks `task` waits on.
pub(in crate::ui) fn waiting_on<'a>(tasks: &'a [Task], task: &Task) -> Vec<&'a Task> {
    task.blocked_by_task_ids
        .iter()
        .filter_map(|id| tasks.iter().find(|other| &other.id == id))
        .filter(|blocker| blocker.status != TaskStatus::Done)
        .collect()
}

/// A short line naming what an unfinished task waits on, if anything.
pub(in crate::ui) fn waiting_label(tasks: &[Task], task: &Task) -> Option<String> {
    if !task.waiting {
        return None;
    }
    let blockers = waiting_on(tasks, task);
    Some(match blockers.as_slice() {
        [] => "Waiting".to_owned(),
        [only] => format!("Waiting on {}", only.title),
        [first, rest @ ..] => format!("Waiting on {} and {} more", first.title, rest.len()),
    })
}

/// The title of `task`'s parent, if it has one in the library.
pub(in crate::ui) fn parent_title<'a>(tasks: &'a [Task], task: &Task) -> Option<&'a str> {
    (!task.parent_task_id.is_empty())
        .then(|| tasks.iter().find(|other| other.id == task.parent_task_id))
        .flatten()
        .map(|parent| parent.title.as_str())
}

/// Whether following `next` from `start` reaches `goal`.
fn reaches<'a>(
    tasks: &HashMap<&'a str, &'a Task>,
    start: &'a str,
    goal: &str,
    next: impl Fn(&'a Task) -> Vec<&'a str>,
) -> bool {
    let mut pending = vec![start];
    let mut visited = HashSet::new();
    while let Some(id) = pending.pop() {
        if id == goal {
            return true;
        }
        if visited.insert(id)
            && let Some(task) = tasks.get(id)
        {
            pending.extend(next(task).into_iter().filter(|id| !id.is_empty()));
        }
    }
    false
}

/// Whether relating `task` to `target` as `kind` would close a loop, which
/// the library refuses.
pub(in crate::ui) fn would_loop(
    tasks: &[Task],
    task: &Task,
    target: &Task,
    kind: TaskRelationKind,
) -> bool {
    let by_id = tasks
        .iter()
        .map(|task| (task.id.as_str(), task))
        .collect::<HashMap<_, _>>();
    fn parent(task: &Task) -> Vec<&str> {
        vec![task.parent_task_id.as_str()]
    }
    fn blockers(task: &Task) -> Vec<&str> {
        task.blocked_by_task_ids
            .iter()
            .map(String::as_str)
            .collect()
    }
    match kind {
        TaskRelationKind::Parent => reaches(&by_id, &target.id, &task.id, parent),
        TaskRelationKind::Child => reaches(&by_id, &task.id, &target.id, parent),
        TaskRelationKind::BlockedBy => reaches(&by_id, &target.id, &task.id, blockers),
        TaskRelationKind::Blocking => reaches(&by_id, &task.id, &target.id, blockers),
        TaskRelationKind::Related => false,
    }
}

/// The tasks the picker offers for relating `task` as `kind`: not the task
/// itself, not one it already has that way, and none that would close a
/// loop. Unfinished tasks come first, then by title.
pub(in crate::ui) fn relation_candidates<'a>(
    tasks: &'a [Task],
    task: &Task,
    kind: TaskRelationKind,
    query: &str,
) -> Vec<&'a Task> {
    let existing = related_ids(task, kind);
    let query = query.trim().to_lowercase();
    let mut candidates = tasks
        .iter()
        .filter(|other| other.id != task.id && !existing.contains(&other.id.as_str()))
        .filter(|other| query.is_empty() || other.title.to_lowercase().contains(&query))
        .filter(|other| !would_loop(tasks, task, other, kind))
        .collect::<Vec<_>>();
    candidates.sort_by(|left, right| {
        left.status
            .is_closed()
            .cmp(&right.status.is_closed())
            .then_with(|| castle_runtime::locale_compare(&left.title, &right.title))
    });
    candidates.truncate(MAX_CANDIDATES);
    candidates
}

/// The picker that relates the task it was opened on to another.
pub(in crate::ui) struct RelationPicker {
    pub(in crate::ui) task_id: String,
    pub(in crate::ui) kind: TaskRelationKind,
    pub(in crate::ui) query: Entity<InputState>,
}

/// What a new task made from a relation is to be, from its own side.
#[derive(Clone)]
pub(in crate::ui) struct NewRelatedTask {
    pub(in crate::ui) title: String,
    pub(in crate::ui) relations: Vec<(TaskRelationKind, String)>,
}

impl NewRelatedTask {
    /// A new task related to `task_id` the way the picker's `kind` reads
    /// from `task_id`'s side.
    pub(in crate::ui) fn for_picker(title: String, task_id: &str, kind: TaskRelationKind) -> Self {
        let inverse = match kind {
            TaskRelationKind::Parent => TaskRelationKind::Child,
            TaskRelationKind::Child => TaskRelationKind::Parent,
            TaskRelationKind::BlockedBy => TaskRelationKind::Blocking,
            TaskRelationKind::Blocking => TaskRelationKind::BlockedBy,
            TaskRelationKind::Related => TaskRelationKind::Related,
        };
        Self {
            title,
            relations: vec![(inverse, task_id.to_owned())],
        }
    }
}

impl CastleApp {
    pub(in crate::ui) fn open_relation_picker(
        &mut self,
        task_id: String,
        kind: TaskRelationKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = cx
            .new(|cx| InputState::new(window, cx).placeholder("Search tasks or type a new title"));
        cx.subscribe(&query, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        query.focus_handle(cx).focus(window, cx);
        self.tasks.relation_picker = Some(RelationPicker {
            task_id,
            kind,
            query,
        });
        cx.notify();
    }

    pub(in crate::ui) fn close_relation_picker(&mut self, cx: &mut Context<Self>) {
        if self.tasks.relation_picker.take().is_some() {
            cx.notify();
        }
    }

    pub(in crate::ui) fn add_task_relation(
        &mut self,
        task_id: String,
        kind: TaskRelationKind,
        target_task_id: String,
        cx: &mut Context<Self>,
    ) {
        self.tasks.relation_picker = None;
        self.mutate_task(
            task_id,
            TaskCommand::AddRelation {
                relation: kind,
                target_task_id,
            },
            cx,
        );
    }

    pub(in crate::ui) fn remove_task_relation(
        &mut self,
        task_id: String,
        kind: TaskRelationKind,
        target_task_id: String,
        cx: &mut Context<Self>,
    ) {
        self.mutate_task(
            task_id,
            TaskCommand::RemoveRelation {
                relation: kind,
                target_task_id,
            },
            cx,
        );
    }

    /// Replaces how two tasks relate, keeping the old relation if the library
    /// refuses the new one.
    pub(in crate::ui) fn change_task_relation(
        &mut self,
        task_id: String,
        target_task_id: String,
        from: TaskRelationKind,
        to: TaskRelationKind,
        cx: &mut Context<Self>,
    ) {
        self.run_task_edit(
            task_id,
            TaskEdit::Relation {
                target_task_id,
                from,
                to,
            },
            cx,
        );
    }

    /// Picks the first task the picker lists, or creates one titled as typed.
    pub(in crate::ui) fn submit_relation_picker(&mut self, cx: &mut Context<Self>) {
        let Some(picker) = self.tasks.relation_picker.as_ref() else {
            return;
        };
        let query = picker.query.read(cx).value().trim().to_owned();
        let (task_id, kind) = (picker.task_id.clone(), picker.kind);
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let Some(task) = library.tasks.iter().find(|task| task.id == task_id) else {
            return;
        };
        let exact = relation_candidates(&library.tasks, task, kind, &query)
            .into_iter()
            .find(|candidate| candidate.title.eq_ignore_ascii_case(&query))
            .map(|candidate| candidate.id.clone());
        if let Some(target) = exact {
            self.add_task_relation(task_id, kind, target, cx);
        } else if !query.is_empty() {
            self.tasks.relation_picker = None;
            self.create_related_task(
                NewRelatedTask::for_picker(query, &task_id, kind),
                cx,
                |_, _, _| {},
            );
        }
    }

    /// Creates a to-do task and relates it as `new` says, then runs `created`
    /// with it. The relations are written to the new task's side, one after
    /// another, before the library reloads.
    pub(in crate::ui) fn create_related_task(
        &mut self,
        new: NewRelatedTask,
        cx: &mut Context<Self>,
        created: impl FnOnce(&mut Self, &TaskMutationResult, &mut Context<Self>) + 'static,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move {
                    let mut saved = client.create_task(CreateTaskInput {
                        fields: TaskFields {
                            title: new.title,
                            status: TaskStatus::Todo,
                            ..TaskFields::default()
                        },
                    })?;
                    for (relation, target_task_id) in new.relations {
                        saved = client.mutate_task(MutateTaskInput {
                            task_id: saved.task.id.clone(),
                            command: TaskCommand::AddRelation {
                                relation,
                                target_task_id,
                            },
                        })?;
                    }
                    anyhow::Ok(saved)
                })
                .await;
            let _ = this.update(&mut *cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                match result {
                    Ok(saved) => created(this, &saved, cx),
                    Err(reason) => {
                        this.report_task_result(Some(format!(
                            "Could not create the task: {reason:#}"
                        )));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The Add relation menu, as a compact Kit button.
    pub(in crate::ui) fn relation_menu_button(
        &self,
        task_id: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let app = cx.weak_entity();
        let task_id = task_id.to_owned();
        Button::new(SharedString::from(format!("task-add-relation-{task_id}")))
            .ghost()
            .small()
            .label("Add relation")
            .dropdown_caret(true)
            .accessibility_label("Add relation")
            .dropdown_menu(move |menu, _, _| {
                RELATION_KINDS
                    .into_iter()
                    .fold(menu.min_w(px(200.)), |menu, kind| {
                        let app = app.clone();
                        let task_id = task_id.clone();
                        menu.item(PopupMenuItem::new(relation_menu_label(kind)).on_click(
                            move |_, window, cx| {
                                let _ = app.update(cx, |view, cx| {
                                    view.open_relation_picker(task_id.clone(), kind, window, cx);
                                });
                            },
                        ))
                    })
            })
    }

    /// The task's relations, each kind under its heading, with the Add
    /// relation menu and, while it is open, the picker.
    pub(in crate::ui) fn render_task_relations_section(
        &self,
        task: &Task,
        tasks: &[Task],
        cx: &mut Context<Self>,
    ) -> Div {
        self.relations_section(task, tasks, RelationLayout::Inline, cx)
    }

    pub(super) fn render_inspector_relations(
        &self,
        task: &Task,
        tasks: &[Task],
        cx: &mut Context<Self>,
    ) -> Div {
        self.relations_section(task, tasks, RelationLayout::Inspector, cx)
    }

    fn relations_section(
        &self,
        task: &Task,
        tasks: &[Task],
        layout: RelationLayout,
        cx: &mut Context<Self>,
    ) -> Div {
        let row_height = self.metrics().task_relation_row;
        let editable = self.client.is_some()
            && !self.tasks.busy.contains(&task.id)
            && !self.task_form_edits(&task.id);
        let mut section = div().flex().flex_col().gap_2().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Relations"),
                )
                .when(editable, |row| {
                    row.child(self.relation_menu_button(&task.id, cx))
                }),
        );
        if layout == RelationLayout::Inline
            && let Some(label) = waiting_label(tasks, task)
        {
            section = section.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(rgb(WAITING))
                    .child(icon("time", 12, WAITING))
                    .child(label),
            );
        }
        for kind in RELATION_KINDS {
            let ids = related_ids(task, kind);
            if ids.is_empty() {
                continue;
            }
            let related = ids
                .iter()
                .filter_map(|id| tasks.iter().find(|other| other.id == *id))
                .collect::<Vec<_>>();
            let heading = match kind {
                TaskRelationKind::Child => format!(
                    "{} · {}/{} done",
                    relation_heading(kind),
                    related
                        .iter()
                        .filter(|other| other.status == TaskStatus::Done)
                        .count(),
                    related.len()
                ),
                _ => relation_heading(kind).to_owned(),
            };
            section = section.child(
                div()
                    .pt_1()
                    .text_size(px(10.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(MUTED))
                    .child(heading.to_uppercase()),
            );
            for other in related {
                section =
                    section.child(self.relation_row(task, kind, other, row_height, editable, cx));
            }
        }
        if let Some(picker) = self
            .tasks
            .relation_picker
            .as_ref()
            .filter(|picker| picker.task_id == task.id)
        {
            let picker = self.render_relation_picker(task, tasks, picker, cx);
            section = match layout {
                RelationLayout::Inline => section.child(picker),
                RelationLayout::Inspector => {
                    let popup = picker
                        .w(px(328.))
                        .bg(rgb(RAISED))
                        .shadow_lg()
                        .occlude()
                        .on_mouse_down_out(
                            cx.listener(|this, _, _, cx| this.close_relation_picker(cx)),
                        );
                    section.relative().child(
                        div()
                            .absolute()
                            .top(row_height)
                            .right_0()
                            .child(gpui::deferred(
                                gpui::anchored()
                                    .anchor(gpui::Anchor::TopRight)
                                    .snap_to_window()
                                    .child(popup),
                            )),
                    )
                }
            };
        }
        section
    }

    fn relation_row(
        &self,
        task: &Task,
        kind: TaskRelationKind,
        other: &Task,
        height: gpui::Pixels,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = other.id.clone();
        let (task_id, other_id) = (task.id.clone(), other.id.clone());
        let done = other.status == TaskStatus::Done;
        div()
            .id(SharedString::from(format!(
                "task-relation-{}-{:?}-{}",
                task.id, kind, other.id
            )))
            .min_h(height)
            .flex()
            .items_center()
            .gap_2()
            .child(icon(
                status_icon(other.status),
                10,
                status_color(other.status),
            ))
            .child(
                div()
                    .id(SharedString::from(format!(
                        "open-related-{}-{}",
                        task.id, other.id
                    )))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .cursor_pointer()
                    .text_color(rgb(if done { MUTED } else { TEXT }))
                    .when(done, |title| title.line_through())
                    .hover(|style| style.text_color(rgb(ACCENT_HOVER)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.close_relation_picker(cx);
                        this.select_task(&open, window, cx);
                    }))
                    .child(other.title.clone()),
            )
            .when(other.waiting, |row| row.child(icon("time", 12, WAITING)))
            .when(editable, |row| {
                row.child(
                    Button::new(SharedString::from(format!(
                        "remove-relation-{}-{:?}-{}",
                        task.id, kind, other.id
                    )))
                    .ghost()
                    .xsmall()
                    .child(icon("small-cross", 14, MUTED))
                    .accessibility_label(format!(
                        "Remove {} from {}",
                        other.title,
                        relation_heading(kind)
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.remove_task_relation(task_id.clone(), kind, other_id.clone(), cx)
                    })),
                )
            })
            .into_any_element()
    }

    fn render_relation_picker(
        &self,
        task: &Task,
        tasks: &[Task],
        picker: &RelationPicker,
        cx: &mut Context<Self>,
    ) -> Div {
        let query = picker.query.read(cx).value().trim().to_owned();
        let kind = picker.kind;
        let candidates = relation_candidates(tasks, task, kind, &query);
        let exact = candidates
            .iter()
            .any(|candidate| candidate.title.eq_ignore_ascii_case(&query));
        let row_height = self.metrics().task_relation_row;
        let mut list = div()
            .id("task-relation-candidates")
            .max_h(px(240.))
            .overflow_y_scroll()
            .flex()
            .flex_col();
        if !query.is_empty() && !exact {
            let new = NewRelatedTask::for_picker(query.clone(), &task.id, kind);
            list = list.child(
                div()
                    .id("task-relation-create")
                    .role(gpui::Role::Button)
                    .aria_label(format!("Create task {query}"))
                    .tab_index(0)
                    .min_h(row_height)
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(rgb(ACCENT_HOVER))
                    .hover(|row| row.bg(rgb(HOVER)))
                    .active(|row| row.bg(rgb(HOVER)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tasks.relation_picker = None;
                        this.create_related_task(new.clone(), cx, |_, _, _| {});
                    }))
                    .child(icon("small-plus", 14, ACCENT_HOVER))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!("New task “{query}”")),
                    ),
            );
        }
        for candidate in candidates {
            let (task_id, target) = (task.id.clone(), candidate.id.clone());
            list = list.child(
                div()
                    .id(SharedString::from(format!(
                        "task-relation-choice-{}",
                        candidate.id
                    )))
                    .role(gpui::Role::Button)
                    .aria_label(format!(
                        "{}, {}",
                        candidate.title,
                        readable_status(candidate.status)
                    ))
                    .tab_index(0)
                    .min_h(row_height)
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .cursor_pointer()
                    .hover(|row| row.bg(rgb(HOVER)))
                    .active(|row| row.bg(rgb(HOVER)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.add_task_relation(task_id.clone(), kind, target.clone(), cx)
                    }))
                    .child(icon(
                        status_icon(candidate.status),
                        10,
                        status_color(candidate.status),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .text_color(rgb(if candidate.status == TaskStatus::Done {
                                MUTED
                            } else {
                                TEXT
                            }))
                            .child(candidate.title.clone()),
                    )
                    .when(candidate.status != TaskStatus::Todo, |row| {
                        row.child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(rgb(status_color(candidate.status)))
                                .child(readable_status(candidate.status)),
                        )
                    }),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .border_1()
            .border_color(rgb(LINE))
            .rounded(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon(relation_icon(kind), 14, MUTED))
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(TEXT_SECONDARY))
                            .child(relation_menu_label(kind).trim_end_matches('…').to_owned()),
                    )
                    .child(
                        Button::new("task-relation-cancel")
                            .ghost()
                            .xsmall()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.close_relation_picker(cx))),
                    ),
            )
            .child(form_input(
                &picker.query,
                "task-relation-search",
                "Search tasks or type a new title",
                SaveNote,
            ))
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str, status: TaskStatus) -> Task {
        Task {
            id: id.into(),
            note_id: id.into(),
            title: id.to_uppercase(),
            status,
            ..Default::default()
        }
    }

    fn library() -> Vec<Task> {
        let mut launch = task("launch", TaskStatus::Todo);
        let mut design = task("design", TaskStatus::Done);
        let mut build = task("build", TaskStatus::Todo);
        let mut ship = task("ship", TaskStatus::Todo);
        launch.child_task_ids = vec!["design".into(), "build".into()];
        design.parent_task_id = "launch".into();
        design.blocking_task_ids = vec!["build".into()];
        build.parent_task_id = "launch".into();
        build.blocked_by_task_ids = vec!["design".into()];
        build.blocking_task_ids = vec!["ship".into()];
        ship.blocked_by_task_ids = vec!["build".into()];
        ship.waiting = true;
        vec![launch, design, build, ship]
    }

    fn ids(tasks: Vec<&Task>) -> Vec<&str> {
        tasks.into_iter().map(|task| task.id.as_str()).collect()
    }

    #[test]
    fn the_picker_leaves_out_the_task_its_relations_and_loops() {
        let tasks = library();
        let launch = &tasks[0];
        let ship = &tasks[3];
        // Launch can't sit under its own sub-tasks, and has no parent yet.
        assert_eq!(
            ids(relation_candidates(
                &tasks,
                launch,
                TaskRelationKind::Parent,
                ""
            )),
            ["ship"]
        );
        // Ship already waits on Build, and waits on Design through it.
        assert_eq!(
            ids(relation_candidates(
                &tasks,
                &tasks[1],
                TaskRelationKind::BlockedBy,
                ""
            )),
            ["launch"]
        );
        assert_eq!(
            ids(relation_candidates(
                &tasks,
                ship,
                TaskRelationKind::BlockedBy,
                ""
            )),
            ["launch", "design"]
        );
        assert_eq!(
            ids(relation_candidates(
                &tasks,
                ship,
                TaskRelationKind::Related,
                "des"
            )),
            ["design"]
        );
    }

    #[test]
    fn unfinished_candidates_come_before_finished_ones() {
        let tasks = library();
        assert_eq!(
            ids(relation_candidates(
                &tasks,
                &tasks[3],
                TaskRelationKind::Related,
                ""
            )),
            ["build", "launch", "design"]
        );
    }

    #[test]
    fn waiting_names_the_unfinished_blockers() {
        let tasks = library();
        assert_eq!(
            waiting_label(&tasks, &tasks[3]).as_deref(),
            Some("Waiting on BUILD")
        );
        assert_eq!(waiting_label(&tasks, &tasks[2]), None);
        assert_eq!(parent_title(&tasks, &tasks[2]), Some("LAUNCH"));
        assert_eq!(parent_title(&tasks, &tasks[0]), None);
    }

    #[test]
    fn a_new_task_from_the_picker_takes_the_opposite_side() {
        let new = NewRelatedTask::for_picker("Write".into(), "launch", TaskRelationKind::Child);
        assert_eq!(
            new.relations,
            [(TaskRelationKind::Parent, "launch".to_owned())]
        );
        let new = NewRelatedTask::for_picker("Write".into(), "ship", TaskRelationKind::BlockedBy);
        assert_eq!(
            new.relations,
            [(TaskRelationKind::Blocking, "ship".to_owned())]
        );
    }
}
