use std::collections::{HashMap, HashSet};

use castle_runtime::{
    AppSnapshot, CastleCreation, SessionEpoch, TaskDropEdge, TaskProjectChange, TaskProjectTab,
    ordered_task_project_ids,
};
use gpui::{
    Context, Div, Entity, Focusable, MouseButton, Render, Stateful, Window, div, prelude::*, px,
    rgb,
};

use super::{
    CastleApp,
    browser::selectable,
    icon,
    presentation::{PERSONAL, TaskGroup},
};
use crate::{
    theme::*,
    ui::{
        library_creation::button,
        text_input::{TextInput, TextInputKind},
    },
};

#[derive(Default)]
pub(super) struct ProjectTabsState {
    pub(super) pending_project: Option<(String, String)>,
    marked: HashSet<String>,
    open_folder: Option<String>,
    editor: Option<ProjectEditor>,
    busy: bool,
    error: Option<String>,
}

#[derive(Clone)]
enum ProjectEditorKind {
    NewProject,
    NewFolder(Vec<String>),
    RenameFolder(String),
}

struct ProjectEditor {
    kind: ProjectEditorKind,
    input: Entity<TextInput>,
}

struct DraggedProjectTab {
    epoch: SessionEpoch,
    tab: TaskProjectTab,
    title: String,
}

struct ProjectDragPreview(String);

impl Render for ProjectDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(250.))
            .truncate()
            .px_3()
            .py_2()
            .rounded_sm()
            .border_1()
            .border_color(rgb(ACCENT))
            .bg(rgb(PANEL))
            .text_sm()
            .child(self.0.clone())
    }
}

impl CastleApp {
    pub(super) fn render_task_workspaces(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut panel = div()
            .id("task-project-tabs")
            .flex()
            .flex_none()
            .flex_col()
            .bg(rgb(NAV))
            .border_b_1()
            .border_color(rgb(LINE));
        let Some(library) = self.library_state.snapshot() else {
            return panel;
        };
        let preferences = self.library_state.preferences();
        let state = &self.tasks.project_tabs;
        let selected = self.task_workspace(library);
        let mut projects = library
            .projects
            .iter()
            .map(|project| (project.id.as_str(), project.title.as_str()))
            .collect::<Vec<_>>();
        if let Some((id, title)) = &state.pending_project
            && !projects.iter().any(|(candidate, _)| *candidate == id)
        {
            projects.push((id, title));
        }
        let titles: HashMap<_, _> = projects.iter().copied().collect();
        let grouped: HashSet<_> = preferences
            .task_project_folders
            .iter()
            .flat_map(|folder| folder.project_ids.iter().map(String::as_str))
            .collect();
        let group = preferences.task_project_folders.iter().find(|folder| {
            Some(&folder.id) == state.open_folder.as_ref()
                && folder
                    .project_ids
                    .iter()
                    .any(|id| titles.contains_key(id.as_str()))
        });
        let can_edit = self.client.is_some() && !state.busy;
        let tabs = div()
            .id("task-workspaces")
            .flex()
            .overflow_x_scroll()
            .items_center()
            .gap_1()
            .px_3()
            .py_1()
            .child(
                selectable("task-workspace-personal".into(), selected == PERSONAL)
                    .flex_none()
                    .child("Personal")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.select_task_workspace(None, cx);
                    })),
            )
            .children(
                preferences
                    .task_project_folders
                    .iter()
                    .filter(|folder| {
                        folder
                            .project_ids
                            .iter()
                            .any(|id| titles.contains_key(id.as_str()))
                    })
                    .map(|folder| {
                        let id = folder.id.clone();
                        let tab = selectable(
                            format!("task-project-folder-{id}"),
                            folder.project_ids.iter().any(|id| id == selected),
                        )
                        .flex_none()
                        .child(icon("folder-close", 14, TEXT_SECONDARY))
                        .child(folder.title.clone())
                        .child(icon("chevron-down", 12, MUTED))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let open = &mut this.tasks.project_tabs.open_folder;
                            *open = (open.as_ref() != Some(&id)).then(|| id.clone());
                            cx.notify();
                        }));
                        self.reorder_project_tab(
                            tab,
                            TaskProjectTab::Folder(folder.id.clone()),
                            &folder.title,
                            false,
                            cx,
                        )
                    }),
            )
            .children(
                ordered_task_project_ids(
                    &projects.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
                    &preferences.task_project_order,
                )
                .into_iter()
                .filter(|id| !grouped.contains(id))
                .map(|id| {
                    self.render_project_tab(id, titles[id], selected == id, false, library, cx)
                }),
            )
            .when(can_edit && state.editor.is_none(), |tabs| {
                tabs.child(
                    button("create-task-project", "New project")
                        .flex_none()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_project_tab_editor(
                                ProjectEditorKind::NewProject,
                                "",
                                window,
                                cx,
                            )
                        })),
                )
                .when(!state.marked.is_empty(), |tabs| {
                    tabs.child(
                        button("group-task-projects", "New folder")
                            .flex_none()
                            .on_click(cx.listener(|this, _, window, cx| {
                                let Some(library) = this.library_state.snapshot() else {
                                    return;
                                };
                                let ids = library
                                    .projects
                                    .iter()
                                    .filter(|project| {
                                        this.tasks.project_tabs.marked.contains(&project.id)
                                    })
                                    .map(|project| project.id.clone())
                                    .collect::<Vec<_>>();
                                this.open_project_tab_editor(
                                    ProjectEditorKind::NewFolder(ids),
                                    "",
                                    window,
                                    cx,
                                );
                            })),
                    )
                })
            });
        panel = panel.child(tabs);
        if let Some(folder) = group {
            let rename = folder.id.clone();
            let remove = folder.id.clone();
            let title = folder.title.clone();
            panel =
                panel.child(
                    div()
                        .flex()
                        .gap_4()
                        .items_start()
                        .px_3()
                        .pb_2()
                        .child(
                            div()
                                .id("task-project-folder-contents")
                                .max_h(px(150.))
                                .w(px(250.))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .children(folder.project_ids.iter().filter_map(|id| {
                                    let title = titles.get(id.as_str())?;
                                    Some(self.render_project_tab(
                                        id,
                                        title,
                                        selected == id,
                                        true,
                                        library,
                                        cx,
                                    ))
                                })),
                        )
                        .when(can_edit, |line| {
                            line.child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(
                                        button("rename-task-project-folder", "Rename folder")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_project_tab_editor(
                                                    ProjectEditorKind::RenameFolder(rename.clone()),
                                                    &title,
                                                    window,
                                                    cx,
                                                )
                                            })),
                                    )
                                    .child(
                                        button("remove-task-project-folder", "Remove folder")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.update_task_project_tabs(
                                                    TaskProjectChange::RemoveFolder {
                                                        id: remove.clone(),
                                                    },
                                                    cx,
                                                )
                                            })),
                                    ),
                            )
                        }),
                );
        }
        if let Some(editor) = &state.editor {
            let label = match editor.kind {
                ProjectEditorKind::NewProject => "Create project",
                ProjectEditorKind::NewFolder(_) => "Create folder",
                ProjectEditorKind::RenameFolder(_) => "Rename folder",
            };
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .pb_2()
                    .child(div().w(px(220.)).child(editor.input.clone()))
                    .when(!state.busy, |line| {
                        line.child(button("submit-task-project-editor", label).on_click(
                            cx.listener(|this, _, _, cx| this.submit_task_project_editor(cx)),
                        ))
                        .child(
                            button("cancel-task-project-editor", "Cancel").on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.dismiss_project_tab_overlay(cx);
                                    this.focus_shell(window, cx);
                                },
                            )),
                        )
                    })
                    .when(state.busy, |line| {
                        line.child(div().text_xs().text_color(rgb(MUTED)).child("Saving…"))
                    }),
            );
        }
        panel.when_some(state.error.as_ref(), |panel, error| {
            panel.child(
                div()
                    .px_3()
                    .pb_2()
                    .text_xs()
                    .text_color(rgb(DANGER))
                    .child(error.clone()),
            )
        })
    }

    fn render_project_tab(
        &self,
        id: &str,
        title: &str,
        active: bool,
        vertical: bool,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let picked = id.to_owned();
        let context = picked.clone();
        let can_organize =
            self.client.is_some() && library.projects.iter().any(|project| project.id == id);
        let tab = selectable(format!("task-workspace-{id}"), active)
            .flex_none()
            .when(self.tasks.project_tabs.marked.contains(id), |tab| {
                tab.border_1().border_color(rgb(ACCENT))
            })
            .child(title.to_owned())
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                if can_organize && event.modifiers().shift {
                    let marked = &mut this.tasks.project_tabs.marked;
                    if !marked.remove(&picked) {
                        marked.insert(picked.clone());
                    }
                    cx.notify();
                    return;
                }
                this.select_task_workspace(Some(picked.clone()), cx);
            }))
            .when(can_organize, |tab| {
                tab.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, window, cx| {
                        let marked = &this.tasks.project_tabs.marked;
                        let ids = if marked.contains(&context) {
                            this.library_state
                                .snapshot()
                                .into_iter()
                                .flat_map(|library| library.projects.iter())
                                .filter(|project| marked.contains(&project.id))
                                .map(|project| project.id.clone())
                                .collect()
                        } else {
                            vec![context.clone()]
                        };
                        this.open_project_tab_editor(
                            ProjectEditorKind::NewFolder(ids),
                            "",
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                )
            });
        if can_organize {
            self.reorder_project_tab(
                tab,
                TaskProjectTab::Project(id.to_owned()),
                title,
                vertical,
                cx,
            )
        } else {
            tab
        }
    }

    fn select_task_workspace(&mut self, workspace: Option<String>, cx: &mut Context<Self>) {
        if !self.can_leave_task_form(cx) {
            return;
        }
        self.tasks.project_tabs.marked.clear();
        self.tasks.project_tabs.open_folder = None;
        if self.tasks.workspace != workspace {
            self.tasks.form = None;
            self.tasks.group_draft = None;
            self.tasks.workspace = workspace;
            self.tasks.group = TaskGroup::All;
            self.tasks.filter = None;
            self.task_search_input
                .update(cx, |input, cx| input.clear(cx));
            self.reset_task_selection(cx);
        }
        cx.notify();
    }

    fn open_project_tab_editor(
        &mut self,
        kind: ProjectEditorKind,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tasks.project_tabs.busy
            || self.tasks.project_tabs.editor.is_some()
            || !self.can_leave_task_form(cx)
            || self.client.is_none()
        {
            return;
        }
        let placeholder = if matches!(kind, ProjectEditorKind::NewProject) {
            "Project name"
        } else {
            "Folder name"
        };
        let input = cx.new(|cx| {
            let mut input = TextInput::new(
                cx,
                TextInputKind::FormField("task-project-editor"),
                placeholder,
            );
            input.set_text(title, cx);
            input
        });
        window.focus(&input.focus_handle(cx), cx);
        self.tasks.project_tabs.error = None;
        self.tasks.project_tabs.editor = Some(ProjectEditor { kind, input });
        cx.notify();
    }

    pub(super) fn submit_project_tab_if_focused(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .tasks
            .project_tabs
            .editor
            .as_ref()
            .is_some_and(|editor| editor.input.focus_handle(cx).is_focused(window))
        {
            self.submit_task_project_editor(cx);
            return true;
        }
        false
    }

    fn submit_task_project_editor(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.tasks.project_tabs.editor.as_ref() else {
            return;
        };
        let title = editor.input.read(cx).text().trim().to_owned();
        if title.is_empty() || self.tasks.project_tabs.busy {
            return;
        }
        match editor.kind.clone() {
            ProjectEditorKind::NewProject => self.create_task_project(title, cx),
            ProjectEditorKind::NewFolder(project_ids) => self.update_task_project_tabs(
                TaskProjectChange::CreateFolder { title, project_ids },
                cx,
            ),
            ProjectEditorKind::RenameFolder(id) => {
                self.update_task_project_tabs(TaskProjectChange::RenameFolder { id, title }, cx)
            }
        }
    }

    fn create_task_project(&mut self, title: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let epoch = client.epoch();
        self.tasks.project_tabs.busy = true;
        self.tasks.project_tabs.error = None;
        let name = title.clone();
        let job = cx
            .background_executor()
            .spawn(async move { client.run_creation_action(CastleCreation::CreateProject(name)) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.tasks.project_tabs.busy = false;
                match result {
                    Ok(project) => {
                        this.tasks.project_tabs.editor = None;
                        if this.route.is_tasks() {
                            if !this.library_state.snapshot().is_some_and(|library| {
                                library
                                    .projects
                                    .iter()
                                    .any(|entry| entry.id == project.note_id)
                            }) {
                                this.tasks.project_tabs.pending_project =
                                    Some((project.note_id.clone(), title));
                            }
                            this.select_task_workspace(Some(project.note_id), cx);
                        }
                    }
                    Err(error) => this.tasks.project_tabs.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn update_task_project_tabs(&mut self, change: TaskProjectChange, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        if self.tasks.project_tabs.busy {
            return;
        }
        let editing = !matches!(change, TaskProjectChange::Move { .. });
        let epoch = client.epoch();
        self.tasks.project_tabs.busy = true;
        self.tasks.project_tabs.error = None;
        let job = cx
            .background_executor()
            .spawn(async move { client.organize_task_projects(change) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                let state = &mut this.tasks.project_tabs;
                state.busy = false;
                match result {
                    Ok(()) if editing => {
                        state.editor = None;
                        state.open_folder = None;
                        state.marked.clear();
                    }
                    Ok(()) => {}
                    Err(error) => state.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn dismiss_project_tab_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        let state = &mut self.tasks.project_tabs;
        if state.busy && state.editor.is_some() {
            return true;
        }
        if state.editor.take().is_some() || state.open_folder.take().is_some() {
            cx.notify();
            return true;
        }
        false
    }

    fn reorder_project_tab(
        &self,
        element: Stateful<Div>,
        tab: TaskProjectTab,
        title: &str,
        vertical: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Some(client) = &self.client else {
            return element;
        };
        if self.tasks.project_tabs.busy {
            return element;
        }
        let epoch = client.epoch();
        element
            .relative()
            .on_drag(
                DraggedProjectTab {
                    epoch,
                    tab: tab.clone(),
                    title: title.to_owned(),
                },
                |drag: &DraggedProjectTab, _, _, cx| {
                    cx.new(|_| ProjectDragPreview(drag.title.clone()))
                },
            )
            .children([TaskDropEdge::Before, TaskDropEdge::After].map(|edge| {
                let target = tab.clone();
                let paint_target = tab.clone();
                let before = edge == TaskDropEdge::Before;
                div()
                    .id(if before {
                        "project-drop-before"
                    } else {
                        "project-drop-after"
                    })
                    .absolute()
                    .when(vertical, |zone| {
                        zone.left_0().right_0().h(gpui::relative(0.5))
                    })
                    .when(!vertical, |zone| {
                        zone.top_0().bottom_0().w(gpui::relative(0.5))
                    })
                    .when(vertical && before, |zone| zone.top_0())
                    .when(vertical && !before, |zone| zone.bottom_0())
                    .when(!vertical && before, |zone| zone.left_0())
                    .when(!vertical && !before, |zone| zone.right_0())
                    .drag_over(move |style, drag: &DraggedProjectTab, _, _| {
                        match (&drag.tab, &paint_target) {
                            (item, target) if item == target => style,
                            (TaskProjectTab::Folder(_), TaskProjectTab::Project(_)) => style,
                            (TaskProjectTab::Project(_), TaskProjectTab::Folder(_)) => {
                                style.bg(rgb(HOVER))
                            }
                            _ if vertical && before => style.border_t_2().border_color(rgb(ACCENT)),
                            _ if vertical => style.border_b_2().border_color(rgb(ACCENT)),
                            _ if before => style.border_l_2().border_color(rgb(ACCENT)),
                            _ => style.border_r_2().border_color(rgb(ACCENT)),
                        }
                    })
                    .on_drop(cx.listener(move |this, drag: &DraggedProjectTab, _, cx| {
                        if this.library_state.active_epoch() == Some(drag.epoch)
                            && drag.tab != target
                        {
                            this.update_task_project_tabs(
                                TaskProjectChange::Move {
                                    item: drag.tab.clone(),
                                    target: target.clone(),
                                    edge,
                                },
                                cx,
                            );
                        }
                    }))
            }))
    }
}
