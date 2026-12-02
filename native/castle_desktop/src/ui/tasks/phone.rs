use super::*;
use crate::ui::phone::{PhoneTab, header};
use castle_runtime::AppSnapshot;

impl CastleApp {
    pub(in crate::ui) fn render_phone_todo(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div()
            .min_h_0()
            .flex_1()
            .flex()
            .flex_col()
            .child(header(PhoneTab::Todo).child(self.phone_task_actions(cx)))
            .when(self.tasks.phone_filters_open, |page| {
                page.child(self.phone_task_filters(cx))
            })
            .child(self.phone_task_body(library, cx))
    }

    fn phone_task_body(&self, library: &AppSnapshot, cx: &mut Context<Self>) -> AnyElement {
        let today = Local::now().date_naive();
        if let Some(form) = &self.tasks.form {
            return self
                .render_task_form(form, library, PanelLayout::FullScreen, cx)
                .into_any_element();
        }
        if let Some(selection) = &self.tasks.selected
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
            .child(self.render_task_list(visible, today, Self::phone_task_completion, cx))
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
    fn phone_task_actions(&self, cx: &mut Context<Self>) -> gpui::Div {
        use gpui_kit::component::button::{Button, ButtonVariants};
        if self.tasks.form.is_some() {
            return div()
                .flex()
                .gap_1()
                .child(
                    Button::new("phone-cancel-task")
                        .ghost()
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_task_overlays(cx);
                            this.focus_shell(window, cx);
                        })),
                )
                .child(
                    Button::new("phone-save-task")
                        .primary()
                        .label("Save task")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.submit_task_form(window, cx)),
                        ),
                );
        }
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(
                Button::new("phone-task-filter")
                    .ghost()
                    .label("Filters")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tasks.phone_filters_open = !this.tasks.phone_filters_open;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("phone-new-task")
                    .primary()
                    .label("+ Task")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_task_form(None, window, cx)),
                    ),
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
