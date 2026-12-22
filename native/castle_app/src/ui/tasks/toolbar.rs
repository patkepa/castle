use castle_runtime::{AppSnapshot, TaskMoveTarget, TaskStatus, TaskViewMode, UpdateViewPreference};
use chrono::Local;
use gpui::{
    App, Context, Div, Entity, Focusable, Role, SharedString, Window, div, prelude::*, px, rgb,
};
use gpui_kit::component::{
    Disableable, Icon, Selectable, Sizable,
    button::{Button, ButtonCustomVariant, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
};

use super::{CastleApp, TASK_STATUSES, TaskGroup, form::readable_status};
use crate::{
    theme::*,
    ui::{
        icons::icon,
        text_input::{TextInput, TextInputKind},
        view_settings::SIDEBAR_WIDTH,
    },
};

pub(super) fn primary_action(id: &'static str, label: &'static str, cx: &App) -> Button {
    // Kit tints a custom variant at rest. Keep the solid fill behind the dark label.
    Button::new(id)
        .small()
        .label(label)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(rgb(ACCENT).into())
                .hover(rgb(ACCENT_HOVER).into())
                .active(rgb(ACCENT).into())
                .foreground(rgb(CANVAS).into()),
        )
        .bg(rgb(ACCENT))
}

impl CastleApp {
    pub(super) fn task_content_width(&self, window: &Window) -> f32 {
        f32::from(window.viewport_size().width)
            - if self.sidebar_collapsed() {
                60.
            } else {
                SIDEBAR_WIDTH
            }
    }

    pub(in crate::ui) fn task_groups_in_sidebar(&self) -> bool {
        !self.sidebar_collapsed()
            && self.sidebar_tab_visible("tasks")
            && self.library_state.preferences().task_view_mode == TaskViewMode::List
    }

    fn task_groups(&self) -> impl Iterator<Item = TaskGroup> {
        TaskGroup::BUILT_IN
            .into_iter()
            .chain(self.task_group_names().into_iter().map(TaskGroup::Custom))
    }

    pub(in crate::ui) fn render_task_groups(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let today = Local::now().date_naive();
        div()
            .ml(px(28.))
            .mr_2()
            .mb_2()
            .pl_2()
            .border_l_1()
            .border_color(rgb(LINE))
            .children(self.task_groups().map(|group| {
                let count = library
                    .tasks
                    .iter()
                    .filter(|task| group.matches(task, today))
                    .count();
                let active = group.same_filter(&self.tasks.group);
                let label = group.label().to_owned();
                div()
                    .id(SharedString::from(format!("task-group-{group:?}")))
                    .role(Role::Button)
                    .aria_label(format!("{label}, {count} tasks"))
                    .tab_index(0)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .h(px(30.))
                    .gap_2()
                    .px_2()
                    .rounded_sm()
                    .text_size(px(13.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .when(active, |row| {
                        row.bg(rgb(ACTIVE)).text_color(rgb(ACCENT_HOVER))
                    })
                    .when(!active, |row| row.hover(|s| s.bg(rgb(HOVER))))
                    .focus(|s| s.bg(rgb(LINE)))
                    .child(div().min_w_0().flex_1().truncate().child(label))
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(count.to_string()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_task_group(group.clone(), cx);
                        this.focus_shell(window, cx);
                    }))
            }))
            .child(
                div()
                    .mt_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        Button::new("new-task-group")
                            .ghost()
                            .small()
                            .icon(Icon::default().path("16/small-plus"))
                            .label("New group")
                            .disabled(self.client.is_none())
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.start_task_group(window, cx)
                                }),
                            ),
                    )
                    .child(self.task_options(false, cx)),
            )
    }

    // On the board and with a collapsed sidebar the same groups live in the toolbar.
    fn task_options(&self, groups: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let app = cx.weak_entity();
        let current = self.tasks.group.clone();
        let hidden = self.tasks.hide_completed;
        let editable = self.client.is_some();
        let choices = if groups {
            self.task_groups().collect::<Vec<_>>()
        } else {
            vec![]
        };
        Button::new("task-list-options")
            .ghost()
            .small()
            .when(groups, |b| {
                b.dropdown_caret(true)
                    .max_w(px(155.))
                    .label(current.label().to_owned())
            })
            .when(!groups, |b| b.child(icon("more", 15, MUTED)))
            .accessibility_label(if groups {
                "Task groups"
            } else {
                "Task list options"
            })
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.min_w(px(185.));
                for group in &choices {
                    let app = app.clone();
                    let group = group.clone();
                    menu = menu.item(
                        PopupMenuItem::new(group.label().to_owned())
                            .checked(group.same_filter(&current))
                            .on_click(move |_, _, cx| {
                                let _ = app.update(cx, |view, cx| {
                                    view.select_task_group(group.clone(), cx)
                                });
                            }),
                    );
                }
                if groups && editable {
                    let app = app.clone();
                    menu = menu
                        .separator()
                        .item(
                            PopupMenuItem::new("New group…").on_click(move |_, window, cx| {
                                let _ =
                                    app.update(cx, |view, cx| view.start_task_group(window, cx));
                            }),
                        );
                }
                if groups {
                    menu = menu.separator();
                }
                let app = app.clone();
                menu.item(
                    PopupMenuItem::new("Show completed")
                        .checked(!hidden)
                        .on_click(move |_, _, cx| {
                            let _ = app.update(cx, |view, cx| {
                                view.tasks.hide_completed = !view.tasks.hide_completed;
                                view.reconcile_task_selection(cx);
                                cx.notify();
                            });
                        }),
                )
            })
    }

    fn start_task_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_leave_task_form(cx) {
            return;
        }
        self.tasks.form = None;
        self.tasks.relation_picker = None;
        let input = self.tasks.group_draft.get_or_insert_with(|| {
            cx.new(|cx| {
                TextInput::new(
                    cx,
                    TextInputKind::FormField("task-group-name"),
                    "Group name",
                )
            })
        });
        input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn task_group_entry(
        &self,
        input: &Entity<TextInput>,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .p_3()
            .bg(rgb(NAV))
            .child(
                div()
                    .flex_1()
                    .max_w(px(280.))
                    .min_w_0()
                    .child(input.clone()),
            )
            .child(
                primary_action("save-task-group", "Add group", cx)
                    .on_click(cx.listener(|this, _, _, cx| this.submit_task_group(cx))),
            )
            .child(
                Button::new("cancel-task-group")
                    .ghost()
                    .small()
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.tasks.group_draft = None;
                        this.focus_shell(window, cx);
                        cx.notify();
                    })),
            )
    }

    fn filter_tasks(&mut self, status: Option<TaskStatus>, cx: &mut Context<Self>) {
        self.tasks.filter = status;
        self.tasks.list_scroll = gpui::ScrollHandle::new();
        self.reconcile_task_selection(cx);
        cx.notify();
    }

    fn task_filters(&self, compact: bool, cx: &mut Context<Self>) -> gpui::AnyElement {
        let active = self.tasks.filter;
        let choices = || std::iter::once(None).chain(TASK_STATUSES.map(Some));
        if compact {
            let app = cx.weak_entity();
            return Button::new("task-filters")
                .ghost()
                .small()
                .dropdown_caret(true)
                .label(active.map_or("All statuses", readable_status))
                .accessibility_label("Filter by status")
                .dropdown_menu(move |menu, _, _| {
                    choices().fold(menu, |menu, status| {
                        let app = app.clone();
                        menu.item(
                            PopupMenuItem::new(status.map_or("All statuses", readable_status))
                                .checked(active == status)
                                .on_click(move |_, _, cx| {
                                    let _ =
                                        app.update(cx, |view, cx| view.filter_tasks(status, cx));
                                }),
                        )
                    })
                })
                .into_any_element();
        }
        div()
            .flex()
            .items_center()
            .children(choices().map(|status| {
                let label = status.map_or("All", readable_status);
                let filter = div()
                    .id(SharedString::from(format!("task-filter-{label}")))
                    .child(
                        Button::new(SharedString::from(format!("filter-{label}")))
                            .ghost()
                            .small()
                            .label(label)
                            .toggled(active == status)
                            .selected(active == status)
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.filter_tasks(status, cx)),
                            ),
                    );
                match status {
                    Some(status) => self.task_drop_target(filter, TaskMoveTarget::End(status), cx),
                    None => filter,
                }
            }))
            .into_any_element()
    }

    fn switch_task_view(&mut self, mode: TaskViewMode, cx: &mut Context<Self>) {
        if mode == self.library_state.preferences().task_view_mode || !self.can_leave_task_form(cx)
        {
            return;
        }
        self.tasks.form = None;
        self.tasks.relation_picker = None;
        if mode == TaskViewMode::Kanban {
            self.tasks.selected = None;
        }
        self.update_preference(UpdateViewPreference::TaskMode(mode), cx);
        cx.notify();
    }

    pub(in crate::ui) fn render_tasks_toolbar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mode = self.library_state.preferences().task_view_mode;
        let groups = !self.task_groups_in_sidebar();
        let width = self.task_content_width(window);
        let compact = groups || width < 880.;
        let tools = div()
            .flex()
            .items_center()
            .gap_1()
            .flex_none()
            .children(
                [
                    (TaskViewMode::List, "List"),
                    (TaskViewMode::Kanban, "Board"),
                ]
                .map(|(value, label)| {
                    Button::new(label)
                        .ghost()
                        .small()
                        .label(label)
                        .toggled(mode == value)
                        .selected(mode == value)
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.switch_task_view(value, cx)),
                        )
                }),
            )
            .child(
                primary_action("new-task", "New task", cx)
                    .icon(Icon::default().path("16/small-plus"))
                    .disabled(self.client.is_none())
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_task_form(None, window, cx)),
                    ),
            );
        div()
            .w_full()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(LINE))
            .bg(rgb(NAV))
            .when(groups, |bar| bar.child(self.task_options(true, cx)))
            .child(self.task_filters(compact, cx))
            .child(div().flex_1())
            .child(self.task_search_input.clone())
            .child(tools)
    }
}
