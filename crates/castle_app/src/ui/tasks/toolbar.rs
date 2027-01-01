use castle_runtime::{TaskStatus, TaskViewMode, UpdateViewPreference};
use gpui::{Context, Div, Entity, Focusable, SharedString, Window, div, prelude::*, px, rgb};
use gpui_kit::component::{
    Disableable, Selectable, Sizable,
    button::{Button, ButtonVariants},
    input::InputState,
    menu::DropdownMenu,
};

use super::{CastleApp, TASK_STATUSES, TaskGroup, readable_status, stone};
use crate::{
    theme::*,
    ui::{
        actions::SaveNote,
        brick::{GAP, aside},
        controls::{
            choice_button, form_input, glyph_button, primary_action, stone_button, view_switcher,
            words,
        },
        library_context::popup_item,
    },
};

impl CastleApp {
    pub(super) fn task_content_width(&self, window: &Window) -> f32 {
        self.page_width(window)
    }

    pub(super) fn task_groups(&self) -> impl Iterator<Item = TaskGroup> {
        TaskGroup::BUILT_IN
            .into_iter()
            .chain(self.task_group_names().into_iter().map(TaskGroup::Custom))
    }

    // With the sidebar hidden, the same groups live in the toolbar.
    fn task_group_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let app = cx.weak_entity();
        let dropdown = self.dropdown();
        let current = self.tasks.group.clone();
        let editable = self.client.is_some();
        let choices = self.task_groups().collect::<Vec<_>>();
        choice_button("task-groups", current.label().to_owned(), true, cx)
            .dropdown_caret(true)
            .max_w(px(180.))
            .accessibility_label("Task groups")
            .dropdown_menu(move |menu, window, _| {
                let mut menu = dropdown.menu(menu, window);
                for group in &choices {
                    let app = app.clone();
                    let group = group.clone();
                    menu = menu.item(
                        dropdown
                            .item(group.label().to_owned())
                            .checked(group.same_filter(&current))
                            .on_click(move |_, _, cx| {
                                let _ = app.update(cx, |view, cx| {
                                    view.select_task_group(group.clone(), cx)
                                });
                            }),
                    );
                }
                if editable {
                    let app = app.clone();
                    menu = menu.separator().item(dropdown.item("New group…").on_click(
                        move |_, window, cx| {
                            let _ = app.update(cx, |view, cx| view.start_task_group(window, cx));
                        },
                    ));
                }
                menu
            })
    }

    fn task_view_options(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let app = cx.weak_entity();
        glyph_button("task-view-options", "more", "Task view options", false, cx).dropdown_menu(
            move |menu, _, cx| {
                let Some(app) = app.upgrade() else {
                    return menu;
                };
                let view = app.read(cx);
                let preferences = view.library_state.preferences();
                let menu = menu.min_w(px(206.)).label("View").item(
                    popup_item(&app, cx, "Show completed", |view, _, cx| {
                        view.tasks.completing.clear();
                        view.tasks.hide_completed = !view.tasks.hide_completed;
                        view.reconcile_task_selection(cx);
                        cx.notify();
                    })
                    .checked(!view.tasks.hide_completed),
                );
                if preferences.task_view_mode == TaskViewMode::Kanban {
                    menu.item(
                        popup_item(&app, cx, "Show empty categories", |view, _, cx| {
                            view.update_preference(
                                UpdateViewPreference::ToggleEmptyTaskColumns,
                                cx,
                            );
                        })
                        .checked(preferences.show_empty_task_columns),
                    )
                } else {
                    menu
                }
            },
        )
    }

    pub(super) fn start_task_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_leave_task_form(cx) {
            return;
        }
        self.tasks.form = None;
        self.tasks.relation_picker = None;
        let input = self.tasks.group_draft.get_or_insert_with(|| {
            cx.new(|cx| InputState::new(window, cx).placeholder("Group name"))
        });
        input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn task_group_entry(
        &self,
        input: &Entity<InputState>,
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
                form_input(input, "task-group-name", "Group name", SaveNote)
                    .flex_1()
                    .max_w(px(280.)),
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
        self.tasks.completing.clear();
        self.tasks.filter = status;
        self.tasks.list_scroll = Default::default();
        self.reconcile_task_selection(cx);
        cx.notify();
    }

    fn task_filters(&self, compact: bool, cx: &mut Context<Self>) -> gpui::AnyElement {
        let active = self.tasks.filter;
        let choices = || std::iter::once(None).chain(TASK_STATUSES.map(Some));
        if compact {
            let app = cx.weak_entity();
            let dropdown = self.dropdown();
            let menu = stone_button("task-filters", cx)
                .child(match active {
                    Some(status) => words(readable_status(status))
                        .text_color(rgb(stone::status_tone(status).ink(false))),
                    None => words("All statuses"),
                })
                .dropdown_caret(true)
                .accessibility_label("Filter by status")
                .dropdown_menu(move |menu, window, _| {
                    choices().fold(dropdown.menu(menu, window), |menu, status| {
                        let app = app.clone();
                        menu.item(
                            status
                                .map_or_else(
                                    || dropdown.item("All statuses"),
                                    |status| stone::status_item(status, dropdown),
                                )
                                .checked(active == status)
                                .on_click(move |_, _, cx| {
                                    let _ =
                                        app.update(cx, |view, cx| view.filter_tasks(status, cx));
                                }),
                        )
                    })
                });
            return self.on_stone(menu).into_any_element();
        }
        div()
            .flex()
            .gap(px(GAP))
            .children(choices().map(|status| {
                let label = status.map_or("All", readable_status);
                let selected = active == status;
                let count = status.map_or(0, |status| self.tasks_with_status(status));
                let button = choice_button(
                    SharedString::from(format!("filter-{label}")),
                    label,
                    selected,
                    cx,
                )
                .toggled(selected)
                .selected(selected)
                .when(selected, |button| button.bg(gpui::transparent_black()))
                .when_some(status.filter(|_| count > 0), |button, status| {
                    button.child(
                        aside(count.to_string())
                            .text_color(rgb(stone::status_tone(status).ink(false))),
                    )
                })
                .on_click(cx.listener(move |this, _, _, cx| this.filter_tasks(status, cx)));
                let filter = self
                    .on_choice(button, selected)
                    .id(SharedString::from(format!("task-filter-{label}")));
                match status {
                    Some(status) => self.task_filter_drop_target(filter, status, cx),
                    None => filter,
                }
            }))
            .into_any_element()
    }

    /// How many tasks of the open group have this status.
    fn tasks_with_status(&self, status: TaskStatus) -> usize {
        let Some(library) = self.library_state.snapshot() else {
            return 0;
        };
        let today = chrono::Local::now().date_naive();
        let group = &self.tasks.group;
        library
            .tasks
            .iter()
            .filter(|task| task.status == status && group.matches(task, today))
            .count()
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
        let groups = !self.sidebar_visible();
        let width = self.task_content_width(window);
        let compact = groups || width < 1152.;
        let tools =
            div()
                .flex()
                .gap(px(GAP))
                .flex_none()
                .child(view_switcher(
                    self,
                    "tasks-view-selection",
                    usize::from(mode == TaskViewMode::Kanban),
                    [
                        (TaskViewMode::List, "List"),
                        (TaskViewMode::Kanban, "Board"),
                    ]
                    .map(|(value, label)| {
                        choice_button(label, label, value == mode, cx).on_click(
                            cx.listener(move |this, _, _, cx| this.switch_task_view(value, cx)),
                        )
                    }),
                ))
                .child(
                    self.on_stone(
                        choice_button("new-task", "New task", true, cx)
                            .debug_selector(|| "new-task".into())
                            .tooltip("New task (C)")
                            .disabled(self.client.is_none() || self.tasks.form.is_some())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_task_form(None, window, cx)
                            })),
                    ),
                )
                .child(self.on_stone(self.task_view_options(cx)));
        self.course()
            .when(groups, |bar| {
                bar.child(self.on_stone(self.task_group_menu(cx)))
            })
            .child(self.task_filters(compact, cx))
            .child(
                self.filter_stone(&self.task_search_input, window, cx)
                    .flex_1()
                    .min_w(px(150.)),
            )
            .child(tools)
    }
}
