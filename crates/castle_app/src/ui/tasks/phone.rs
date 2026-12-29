//! The iPhone's Todo tab: the task list, and above it the screens a task
//! pushes, its details and then its edit form.

mod detail;
mod detail_view;
mod edits;
mod list;
mod pickers;
mod row;
mod saving;
mod toast;

pub(super) use detail::{DetailRow, TaskDetail};
pub(super) use list::PhoneList;
pub(super) use row::FreshTask;
pub(super) use saving::TaskDraft;
pub(super) use toast::{TaskToast, TaskUndo};

use super::*;
use crate::ui::phone::{TopBar, icon_action, text_action};
use castle_runtime::AppSnapshot;
use gpui::{Anchor, Focusable, Window};
use gpui_kit::component::{
    button::ButtonVariants,
    menu::{DropdownMenu, PopupMenuItem},
};

impl CastleApp {
    pub(in crate::ui) fn phone_task_id(&self) -> Option<&str> {
        self.tasks.selected.as_ref().map(|task| task.id.as_str())
    }

    /// Screens above the task list: a task's details, then its edit form.
    pub(in crate::ui) fn phone_task_depth(&self) -> usize {
        usize::from(self.tasks.selected.is_some())
            + usize::from(
                self.tasks
                    .form
                    .as_ref()
                    .is_some_and(|form| !form.is_quick()),
            )
    }

    /// The task form and the selected task that the screen at the top of
    /// the stack shows, or the one beneath it when `beneath` is set.
    fn phone_task_layers(
        &self,
        beneath: bool,
    ) -> (Option<&form::TaskForm>, Option<&form::SelectedTask>) {
        let form = self.tasks.form.as_ref().filter(|form| !form.is_quick());
        let selected = self.tasks.selected.as_ref();
        match (beneath, form) {
            (false, _) => (form, selected),
            (true, Some(_)) => (None, selected),
            (true, None) => (None, None),
        }
    }

    pub(in crate::ui) fn dismiss_phone_task_picker(&mut self, cx: &mut Context<Self>) -> bool {
        if self.tasks.form.is_none()
            && let Some(detail) = self.tasks.detail.as_mut()
            && (detail.open.is_some() || detail.status_open)
        {
            detail.open = None;
            detail.status_open = false;
            cx.notify();
            return true;
        }
        false
    }

    pub(in crate::ui) fn phone_tasks_to_top(&self) {
        self.tasks.phone_list.to_top();
    }

    pub(in crate::ui) fn render_phone_todo(
        &self,
        library: &AppSnapshot,
        beneath: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let (form, selected) = self.phone_task_layers(beneath);
        let selected =
            selected.filter(|selection| library.tasks.iter().any(|task| task.id == selection.id));
        let listing = form.is_none() && selected.is_none();
        let bar = self.phone_task_top_bar(form, selected, cx);
        let failed = self
            .tasks
            .drafts
            .iter()
            .find_map(|(id, d)| d.error.as_ref().map(|error| (id, error)));
        div()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(bar)
            .when(listing && self.tasks.phone_search_open, |page| {
                page.child(self.phone_task_search(cx))
            })
            .children(self.task_form_recovery(cx))
            .children(self.task_reminder_notice(cx))
            .when_some(self.tasks.notice.clone(), |page, notice| {
                page.child(self.phone_task_notice(notice, cx))
            })
            .when_some(failed, |page, (id, error)| {
                let retry = id.clone();
                let discard = id.clone();
                let conflicts = self.draft_conflicts(id);
                let name = &self.tasks.drafts[id].fields.title;
                page.child(
                    div()
                        .px_4()
                        .py_2()
                        .bg(rgb(0x2a1517))
                        .text_sm()
                        .text_color(rgb(TEXT))
                        .child(format!("Couldn’t save ‘{name}’. {error}"))
                        .child(
                            div()
                                .flex()
                                .gap_3()
                                .child(
                                    text_action(
                                        "task-draft-retry",
                                        if conflicts { "Use my edits" } else { "Retry" },
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.retry_task_draft(&retry, conflicts, cx)
                                        },
                                    )),
                                )
                                .child(
                                    text_action("task-draft-discard", "Discard edits").on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            this.discard_task_draft(&discard, cx)
                                        }),
                                    ),
                                ),
                        ),
                )
            })
            .when(failed.is_none() && !self.tasks.drafts.is_empty(), |page| {
                page.child(
                    div()
                        .px_4()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child("Saving…"),
                )
            })
            .child(self.phone_task_body(library, form, selected, window, cx))
    }

    fn phone_task_body(
        &self,
        library: &AppSnapshot,
        form: Option<&form::TaskForm>,
        selected: Option<&form::SelectedTask>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(form) = form {
            return self
                .render_task_form(form, library, PanelLayout::FullScreen, cx)
                .into_any_element();
        }
        if let Some(selection) = selected
            && let Some(task) = library.tasks.iter().find(|t| t.id == selection.id)
        {
            if let Some(detail) = self
                .tasks
                .detail
                .as_ref()
                .filter(|detail| detail.id == task.id)
            {
                return self
                    .render_phone_task_detail(task, detail, selection, library, window, cx)
                    .into_any_element();
            }
            return self
                .render_task_inspector(task, selection, PanelLayout::FullScreen, cx)
                .into_any_element();
        }
        self.render_phone_task_list(library, cx).into_any_element()
    }

    fn phone_task_top_bar(
        &self,
        form: Option<&form::TaskForm>,
        selected: Option<&form::SelectedTask>,
        cx: &mut Context<Self>,
    ) -> TopBar {
        let tab = crate::ui::phone::PhoneTab::Todo.label();
        let close = cx.listener(|this, _, window, cx| {
            this.focus_shell(window, cx);
            this.phone_pop(window, cx);
        });
        if let Some(form) = form {
            return self.phone_bar("Edit task", cx).back(tab, close).action(
                text_action("phone-save-task", "Save")
                    .primary()
                    .loading(form.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.submit_task_form(window, cx))),
            );
        }
        if selected.is_some() {
            return self.phone_bar("Task", cx).back(tab, close);
        }
        self.phone_bar("Todo", cx)
            .action(
                text_action("phone-task-search", "Filter")
                    .accessibility_label("Filter tasks")
                    .toggled(self.tasks.phone_search_open)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_phone_task_search(window, cx);
                    })),
            )
            .action(self.phone_task_options(cx))
    }

    /// The "⋯" menu: whether completed tasks show, and which status the
    /// list is narrowed to.
    fn phone_task_options(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let app = cx.weak_entity();
        icon_action("phone-task-options", "more", "List options")
            .toggled(self.tasks.filter.is_some())
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                let Some(view) = app.upgrade() else {
                    return menu;
                };
                let tasks = &view.read(cx).tasks;
                let (hidden, filter) = (tasks.hide_completed, tasks.filter);
                let toggle = app.clone();
                let menu = menu
                    .accessibility_label("List options")
                    .min_w(px(220.))
                    .item(
                        PopupMenuItem::new("Show completed")
                            .checked(!hidden)
                            .on_click(move |_, _, cx| {
                                let _ = toggle.update(cx, |view, cx| {
                                    view.tasks.hide_completed = !view.tasks.hide_completed;
                                    cx.notify();
                                });
                            }),
                    )
                    .separator()
                    .label("Status");
                [None]
                    .into_iter()
                    .chain(TASK_STATUSES.map(Some))
                    .fold(menu, |menu, status| {
                        let app = app.clone();
                        menu.item(
                            status
                                .map_or_else(
                                    || PopupMenuItem::new("Any status"),
                                    stone::status_item,
                                )
                                .checked(filter == status)
                                .on_click(move |_, _, cx| {
                                    let _ = app.update(cx, |view, cx| {
                                        view.tasks.filter = status;
                                        cx.notify();
                                    });
                                }),
                        )
                    })
            })
    }

    fn toggle_phone_task_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tasks.phone_search_open = !self.tasks.phone_search_open;
        if self.tasks.phone_search_open {
            window.focus(&self.task_search_input.focus_handle(cx), cx);
        } else {
            self.task_search_input
                .update(cx, |input, cx| input.clear(cx));
            self.focus_shell(window, cx);
        }
        cx.notify();
    }

    fn phone_task_search(&self, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex_none()
            .px_4()
            .pb_2()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .h(px(40.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(12.))
                    .bg(rgb(0x1c1c1e))
                    .child(icon("search", 16, MUTED))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(self.task_search_input.clone()),
                    ),
            )
            .child(text_action("phone-task-search-cancel", "Cancel").on_click(
                cx.listener(|this, _, window, cx| this.toggle_phone_task_search(window, cx)),
            ))
    }

    /// A failure that stays until dismissed, unlike a toast.
    fn phone_task_notice(&self, notice: String, cx: &mut Context<Self>) -> gpui::Div {
        div().flex_none().px_4().pb_2().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .pl_3()
                .rounded(px(12.))
                .bg(rgb(0x2a1517))
                .child(icon("warning-sign", 16, DANGER))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .py_2()
                        .text_sm()
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(notice),
                )
                .child(
                    icon_action("phone-task-notice-close", "cross", "Dismiss").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.tasks.notice = None;
                            this.tasks.pending_delete = None;
                            cx.notify();
                        }),
                    ),
                ),
        )
    }
}
