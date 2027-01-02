//! Task details and focused edits use the same revision-checked draft as the full form.
use gpui::{AnyElement, Role};
use gpui_kit::{base::Popup, component::menu::PopupMenu};

use super::{summary::summary, *};
use crate::ui::{
    controls::{completion_checkbox, panel_button, stone_button, words},
    elastic::ElasticScrollExt,
    panel::{PANEL_INSET, section_heading},
    sentence::ASIDE,
    tasks::{PanelLayout, stone::task_mark},
};
use castle_runtime::{NO_EXCERPT, TaskSubtask};

pub(in crate::ui::tasks) struct StatusMenu {
    popup: Entity<PopupMenu>,
    _dismissed: gpui::Subscription,
    _blur: gpui::Subscription,
}

impl CastleApp {
    pub(in crate::ui::tasks) fn render_task_panel(
        &self,
        library: &AppSnapshot,
        opacity: f32,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let task = self.selected_task();
        if let Some(form) = self.tasks.form.as_ref()
            && form.editing.is_some()
            && (!matches!(form.mode, FormMode::Inline(_)) || task.is_none())
        {
            return Some(self.render_task_form(form, library, PanelLayout::Sidebar, cx));
        }
        Some(self.render_task_inspector(task?, PanelLayout::Sidebar, opacity, cx))
    }

    pub(in crate::ui::tasks) fn render_task_inspector(
        &self,
        task: &Task,
        layout: PanelLayout,
        opacity: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let editable = layout != PanelLayout::Closing
            && self.client.is_some()
            && !self.tasks_busy(&task.id)
            && !self.task_form_edits(&task.id);
        let tasks = self
            .library_state
            .snapshot()
            .map_or(&[][..], |library| library.tasks.as_slice());
        let summary = summary(tasks, task, Local::now().date_naive());
        let written = !task.description.is_empty() && task.description != NO_EXCERPT;
        let details = div()
            .id(SharedString::from(format!("task-detail-{}", task.id)))
            .opacity(opacity)
            .flex_1()
            .min_h_0()
            .px(px(PANEL_INSET))
            .pb(px(24.))
            .flex()
            .flex_col()
            .child(self.inspector_title(task, editable, cx))
            .when(written, |content| {
                content.child(
                    self.render_description(&task.description, &task.note_id, cx)
                        .flex_none()
                        .mt(px(6.))
                        .text_size(px(UI_SIZE))
                        .line_height(px(21.))
                        .text_color(rgb(QUIET)),
                )
            })
            .child(
                self.inline_properties(cx)
                    .unwrap_or_else(|| self.sentence("task-summary", &summary, ASIDE, cx))
                    .flex_none()
                    .mt(px(14.)),
            )
            .child(self.inspector_checklist(task, editable, cx))
            .when(layout != PanelLayout::Closing, |details| {
                details.child(self.render_inspector_relations(task, tasks, cx))
            });
        self.task_panel("task-inspector", layout)
            .child(self.inspector_header(task, layout, editable, opacity, cx))
            .child(details.elastic_scroll())
    }

    /// The status, and what can be done with the task.
    fn inspector_header(
        &self,
        task: &Task,
        layout: PanelLayout,
        editable: bool,
        opacity: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex_none()
            .h(px(48.))
            // The words line up with the text below, not their button.
            .pl(px(PANEL_INSET - 9.))
            .pr(px(10.))
            .flex()
            .items_center()
            .child(self.inspector_status(task, editable, opacity, cx))
            .map(|row| {
                if let Some(form) = self.inline_title_form() {
                    return row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.task_form_actions(form, cx)),
                    );
                }
                row.child(div().flex_1())
                    .child(self.inspector_actions(task, editable, cx))
            })
            .when(
                layout == PanelLayout::Sidebar && self.inline_title_form().is_none(),
                |row| {
                    row.child(
                        panel_button("close-task-inspector", "cross", "Close task details", cx)
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.can_leave_task_form(cx) {
                                    this.tasks.form = None;
                                    this.tasks.relation_picker = None;
                                    this.tasks.selected = None;
                                    this.tasks.inspector_dismissed = true;
                                    this.task_list_focus.focus(window, cx);
                                    cx.notify();
                                }
                            })),
                    )
                },
            )
    }

    fn inspector_title(&self, task: &Task, editable: bool, cx: &mut Context<Self>) -> AnyElement {
        let heading = || {
            div()
                .flex_1()
                .min_w_0()
                .font_family(HEAD_FONT)
                .text_size(px(21.))
                .line_height(px(27.))
        };
        if let Some(form) = self.inline_title_form() {
            let title = heading().map(|title| {
                if form.busy {
                    title.child(form.inputs[0].text(cx).to_owned())
                } else {
                    title.child(form.inputs[0].clone())
                }
            });
            return div()
                .flex_none()
                .flex()
                .flex_col()
                .child(
                    div()
                        .debug_selector(|| "task-editing-title".into())
                        .flex()
                        .gap_2()
                        .child(title)
                        .child(div().flex_none().w(px(14.))),
                )
                .when_some(form.error.as_ref(), |row, error| {
                    row.child(form_error(error))
                })
                .into_any_element();
        }
        let id = task.id.clone();
        let pencil = div()
            .flex_none()
            .pt(px(6.))
            .opacity(0.)
            .group_hover("task-title", |pencil| pencil.opacity(1.))
            .child(icon("edit", 14, MUTED));
        div()
            .id("task-edit-title")
            .group("task-title")
            .flex_none()
            .flex()
            .gap_2()
            .child(heading().child(task.title.clone()))
            .when(editable, |title| {
                title
                    .debug_selector(|| "task-edit-title".into())
                    .role(Role::Button)
                    .aria_label("Edit title")
                    .tab_index(0)
                    .cursor_pointer()
                    .rounded(px(5.))
                    .focus_visible(|title| title.bg(rgb(HOVER)))
                    .child(pencil)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let mode = FormMode::Inline(InspectorField::Title);
                        this.start_task_form(Some(&id), mode, window, cx);
                    }))
            })
            .into_any_element()
    }

    pub(in crate::ui) fn edit_task_due(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = FormMode::Inline(InspectorField::Schedule);
        self.start_task_form(Some(id), mode, window, cx);
    }

    pub(in crate::ui) fn edit_task_estimate(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mode = FormMode::Inline(InspectorField::Estimate);
        self.start_task_form(Some(id), mode, window, cx);
    }

    fn inline_title_form(&self) -> Option<&TaskForm> {
        self.tasks
            .form
            .as_ref()
            .filter(|form| form.mode == FormMode::Inline(InspectorField::Title))
    }

    fn inline_properties(&self, cx: &mut Context<Self>) -> Option<Div> {
        let form = self.tasks.form.as_ref()?;
        let FormMode::Inline(field) = form.mode else {
            return None;
        };
        let index = match field {
            InspectorField::Title => return None,
            InspectorField::Schedule => 2,
            InspectorField::Estimate => 5,
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(property_label(FIELDS[index].1))
                .child(form.input(index, self, cx))
                .when(field == InspectorField::Schedule, |row| {
                    row.child(self.task_date_choices(form.busy, cx))
                        .child(property_label("Due time"))
                        .child(form.input(3, self, cx))
                })
                .when_some(form.error.as_ref(), |row, error| {
                    row.child(form_error(error))
                })
                .child(self.task_form_actions(form, cx)),
        )
    }

    fn inspector_status(
        &self,
        task: &Task,
        editable: bool,
        opacity: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let status = task.status;
        let trigger = stone_button("inspector-status", cx)
            .h(self.metrics().task_relation_row)
            .px(px(9.))
            .rounded(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .opacity(opacity)
                    .child(task_mark(task, false))
                    .child(
                        words(readable_status(status))
                            .text_color(rgb(stone::status_tone(status).ink(false))),
                    ),
            )
            .accessibility_label(format!("Status, {}", readable_status(status)))
            .tooltip("Change status (S)")
            .disabled(!editable)
            .on_click(cx.listener(|this, _, window, cx| this.open_task_status_menu(window, cx)));
        Popup::new("task-status-menu", trigger)
            .offset(px(crate::ui::brick::GAP))
            .when(self.task_selected(&task.id), |popup| {
                popup.when_some(self.tasks.status_menu.as_ref(), |popup, menu| {
                    popup.content(menu.popup.clone())
                })
            })
    }

    pub(in crate::ui::tasks) fn open_task_status_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self
            .selected_task()
            .filter(|task| self.task_editable(&task.id))
        else {
            return;
        };
        let id = task.id.clone();
        let status = task.status;
        // The trigger lives in the inspector, which can be hidden on narrow screens.
        if let Some(selected) = &mut self.tasks.selected {
            selected.automatic = false;
        }
        let app = cx.weak_entity();
        let focus = self.task_list_focus.clone();
        let dropdown = self.dropdown();
        let popup = PopupMenu::build(window, cx, move |menu, window, _| {
            let menu = dropdown
                .menu(menu, window)
                .action_context(focus)
                .accessibility_label("Change status")
                .min_w(px(180.));
            TASK_STATUSES.into_iter().fold(menu, |menu, next| {
                let app = app.clone();
                let id = id.clone();
                menu.item(
                    stone::status_item(next, dropdown)
                        .checked(status == next)
                        .disabled(status == next)
                        .on_click(move |_, _, cx| {
                            let _ = app.update(cx, |view, cx| {
                                if view.task_selected(&id) && view.task_editable(&id) {
                                    view.change_task_status(id.clone(), next, cx);
                                }
                            });
                        }),
                )
            })
        });
        let focus = popup.focus_handle(cx);
        let dismissed = cx.subscribe(&popup, |this, _, _: &gpui::DismissEvent, cx| {
            this.tasks.status_menu = None;
            cx.notify();
        });
        let blur = cx.on_blur(&focus, window, |this, _, cx| {
            this.tasks.status_menu = None;
            cx.notify();
        });
        self.tasks.status_menu = Some(StatusMenu {
            popup,
            _dismissed: dismissed,
            _blur: blur,
        });
        focus.focus(window, cx);
        cx.notify();
    }

    fn inspector_actions(
        &self,
        task: &Task,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let app = cx.weak_entity();
        let id = task.id.clone();
        let confirm = self.tasks.pending_delete.as_deref() == Some(id.as_str());
        panel_button("task-actions", "more", "Task actions", cx)
            .disabled(!editable)
            .dropdown_menu(move |menu, _, _| {
                let (edit, delete) = (app.clone(), app.clone());
                let (edit_id, delete_id) = (id.clone(), id.clone());
                menu.item(
                    PopupMenuItem::new("Edit task…").on_click(move |_, window, cx| {
                        let _ = edit.update(cx, |view, cx| {
                            view.open_task_form(Some(&edit_id), window, cx)
                        });
                    }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(if confirm {
                        "Confirm move to Trash"
                    } else {
                        "Move to Trash…"
                    })
                    .danger()
                    .on_click(move |_, _, cx| {
                        let _ = delete.update(cx, |view, cx| {
                            view.request_delete_task(delete_id.clone(), cx)
                        });
                    }),
                )
            })
    }

    fn inspector_checklist(&self, task: &Task, editable: bool, cx: &mut Context<Self>) -> Div {
        let selection = self.tasks.selected.as_ref().filter(|_| editable);
        let done = task.subtasks.iter().filter(|step| step.completed).count();
        let count = match task.subtasks.len() {
            0 => String::new(),
            count => format!("{done} of {count}"),
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(section_heading("Checklist").child(div().figures().child(count)))
            .children(
                task.subtasks
                    .iter()
                    .map(|step| self.checklist_step(task, step, editable, cx)),
            )
            .when_some(selection, |section, selection| {
                section.child(
                    div()
                        .flex()
                        .items_center()
                        .mt_1()
                        .gap_2()
                        .child(div().min_w_0().flex_1().child(selection.checklist.clone()))
                        .child(
                            Button::new("submit-task-checklist")
                                .small()
                                .ghost()
                                .label("Add")
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.add_task_checklist_item(cx)),
                                ),
                        ),
                )
            })
    }

    fn checklist_step(
        &self,
        task: &Task,
        step: &TaskSubtask,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (task_id, step_id) = (task.id.clone(), step.id.clone());
        let (remove_task, remove_step) = (task_id.clone(), step_id.clone());
        let app = cx.weak_entity();
        let menu = Button::new(SharedString::from(format!("checklist-options-{}", step.id)))
            .ghost()
            .xsmall()
            .disabled(!editable)
            .child(icon("more", 14, MUTED))
            .accessibility_label(format!("Actions for {}", step.title))
            .dropdown_menu(move |menu, _, _| {
                let app = app.clone();
                let (task_id, subtask_id) = (remove_task.clone(), remove_step.clone());
                menu.item(
                    PopupMenuItem::new("Remove checklist item")
                        .danger()
                        .on_click(move |_, _, cx| {
                            let (task_id, subtask_id) = (task_id.clone(), subtask_id.clone());
                            let _ = app.update(cx, |view, cx| {
                                let command = TaskCommand::RemoveSubtask { subtask_id };
                                view.mutate_task(task_id, command, cx)
                            });
                        }),
                )
            });
        let toggle = completion_checkbox(
            format!("inspector-toggle-{step_id}"),
            step.title.clone(),
            step.completed,
            !editable,
            cx.listener(move |this, _, _, cx| {
                this.toggle_subtask(task_id.clone(), step_id.clone(), cx)
            }),
        );
        let quiet = step.completed;
        self.detail_row(format!("step-{}", step.id))
            .child(
                toggle.gap(px(11.)).flex_1().min_w_0().child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_color(rgb(if quiet { MUTED } else { TEXT }))
                        .child(step.title.clone()),
                ),
            )
            .child(self.revealed(format!("step-{}", step.id)).child(menu))
    }
}

fn property_label(text: &'static str) -> Div {
    div()
        .flex_none()
        .text_size(px(12.5))
        .line_height(px(18.))
        .text_color(rgb(MUTED))
        .child(text)
}
