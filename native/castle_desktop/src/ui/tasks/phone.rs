use super::*;
use crate::ui::phone::{PhoneTab, TopBar, icon_action, scroll_clearance, text_action};
use castle_runtime::AppSnapshot;
use gpui_kit::component::button::ButtonVariants;

impl CastleApp {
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

    pub(in crate::ui) fn phone_tasks_to_top(&self) {
        self.tasks.list_scroll.set_offset(gpui::Point::default());
    }

    pub(in crate::ui) fn render_phone_todo(
        &self,
        library: &AppSnapshot,
        beneath: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let (form, selected) = self.phone_task_layers(beneath);
        div()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(self.phone_task_top_bar(library, form, selected, cx))
            .when(self.tasks.phone_filters_open, |page| {
                page.child(self.phone_task_filters(cx))
            })
            .child(self.phone_task_body(library, form, selected, cx))
    }

    fn phone_task_body(
        &self,
        library: &AppSnapshot,
        form: Option<&form::TaskForm>,
        selected: Option<&form::SelectedTask>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let today = Local::now().date_naive();
        if let Some(form) = form {
            return self
                .render_task_form(form, library, PanelLayout::FullScreen, cx)
                .into_any_element();
        }
        if let Some(selection) = selected
            && let Some(task) = library.tasks.iter().find(|t| t.id == selection.id)
        {
            return self
                .render_task_inspector(task, selection, PanelLayout::FullScreen, cx)
                .into_any_element();
        }
        let visible = self.visible_tasks(library, today, cx);
        div()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .when_some(self.tasks.notice.clone(), |page, text| {
                page.child(div().p_2().child(text))
            })
            .child(
                self.render_task_list(visible, today, Self::phone_task_completion, cx)
                    .pb(scroll_clearance(true)),
            )
            .into_any_element()
    }

    fn phone_task_completion(&self, task: &Task, cx: &mut Context<Self>) -> AnyElement {
        use gpui_kit::component::button::{Button, ButtonVariants};
        let done = task.status == castle_runtime::TaskStatus::Done;
        let id = task.id.clone();
        Button::new(SharedString::from(format!("complete-{id}")))
            .ghost()
            .label(if done { "☑" } else { "☐" })
            .toggled(done)
            .accessibility_label(format!("Complete {}", task.title))
            .w(px(44.))
            .h(px(44.))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.change_task_status(
                    id.clone(),
                    if done {
                        castle_runtime::TaskStatus::Todo
                    } else {
                        castle_runtime::TaskStatus::Done
                    },
                    cx,
                );
            }))
            .into_any_element()
    }
    fn phone_task_top_bar(
        &self,
        library: &AppSnapshot,
        form: Option<&form::TaskForm>,
        selected: Option<&form::SelectedTask>,
        cx: &mut Context<Self>,
    ) -> TopBar {
        let tab = PhoneTab::Todo.label();
        let close = cx.listener(|this, _, window, cx| {
            this.focus_shell(window, cx);
            this.phone_pop(window, cx);
        });
        if let Some(form) = form {
            let title = if form.is_editing() {
                "Edit task"
            } else {
                "New task"
            };
            return TopBar::new(title).back(tab, close).action(
                text_action("phone-save-task", "Save")
                    .primary()
                    .loading(form.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.submit_task_form(window, cx))),
            );
        }
        if selected.is_some_and(|selection| library.tasks.iter().any(|t| t.id == selection.id)) {
            return TopBar::new("Task").back(tab, close);
        }
        TopBar::new(tab).action(
            icon_action("phone-task-filter", "filter", "Filters")
                .toggled(self.tasks.phone_filters_open)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.tasks.phone_filters_open = !this.tasks.phone_filters_open;
                    cx.notify();
                })),
        )
    }

    fn phone_task_filters(&self, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .flex_wrap()
            .px_3()
            .py_2()
            .child(self.task_filter_button("All", None, cx))
            .children(TASK_STATUSES.map(|status| {
                self.task_filter_button(status_label(status), Some(status), cx)
                    .into_any_element()
            }))
    }
}
