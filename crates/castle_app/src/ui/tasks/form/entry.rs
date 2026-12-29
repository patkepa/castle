//! The desktop and tablet composer keeps quick capture and advanced fields in one draft.

use super::*;
use crate::ui::{
    actions::{Cancel, SaveNote},
    brick,
    controls::panel_button,
    panel::afloat,
};
use gpui_kit::base::Dialog;

impl TaskForm {
    pub(in crate::ui::tasks) fn is_entry(&self) -> bool {
        self.mode == FormMode::QuickAdd
    }

    pub(super) fn expand(&mut self, cx: &mut Context<CastleApp>) {
        quick::apply_typed_details(self, cx);
        self.mode = FormMode::Full;
    }
}

impl CastleApp {
    pub(in crate::ui) fn new_task_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Dialog> {
        let form = self.tasks.form.as_ref()?;
        if form.is_editing()
            || self.on_phone()
            || !self.route.is_tasks()
            || !self.can_navigate_from_shell()
        {
            return None;
        }
        let library = self.library_state.snapshot()?;
        let viewport = window.viewport_size();
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .text_color(rgb(QUIET))
            .font_weight(FontWeight::MEDIUM)
            .child("New task")
            .child(
                panel_button("close-task-dialog", "cross", "Close new task", cx)
                    .size(self.metrics().task_relation_row)
                    .disabled(form.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.cancel_task_form(window, cx))),
            );
        let fields = div()
            .id("new-task-fields")
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(brick::GAP))
            .child(
                div()
                    .flex_none()
                    .font_family(HEAD_FONT)
                    .text_size(px(21.))
                    .line_height(px(28.))
                    .child(form.input(0, self, cx)),
            )
            .child(div().flex_none().child(form.input(1, self, cx)))
            .child(self.new_task_properties(form, cx))
            .when(form.is_entry(), |body| {
                body.child(self.task_date_choices(form.busy, cx).flex_none())
            })
            .when(!form.is_entry(), |body| {
                let field = |index: usize, cx: &mut Context<Self>| {
                    div()
                        .flex_1()
                        .min_w(px(155.))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(TEXT_SECONDARY))
                                .child(FIELDS[index].1),
                        )
                        .child(form.input(index, self, cx))
                };
                body.child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .child(field(6, cx))
                        .child(field(5, cx))
                        .child(field(4, cx)),
                )
                .children(self.task_people_field(form, library, cx))
                .child(self.task_schedule_choices(form, cx))
            });
        let panel = afloat(div())
            .id("new-task-dialog")
            .debug_selector(|| "new-task-dialog".into())
            .key_context("CastleTaskDialog")
            .occlude()
            .tab_group()
            .w(px(620.).min(viewport.width - px(24.)))
            .max_h(viewport.height - px(36.))
            .flex()
            .flex_col()
            .px(px(PANEL_INSET))
            .py(px(16.))
            .gap(px(12.))
            .font_family(UI_FONT)
            .text_size(px(UI_SIZE))
            .line_height(px(UI_LINE))
            .text_color(rgb(TEXT))
            .on_action(
                cx.listener(|this, _: &SaveNote, window, cx| this.submit_task_form(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &Cancel, window, cx| this.cancel_task_form(window, cx)),
            )
            .child(header)
            .child(fields)
            .when_some(form.error.as_ref(), |panel, error| {
                panel.child(form_error(error))
            })
            .child(self.task_form_actions(form, cx));
        let app = cx.weak_entity();
        Some(
            self.modal("New task", panel, cx)
                .close_on_backdrop_press(!form.busy && !form.dirty(cx))
                .on_open_change(move |open, reason, window, cx| {
                    if !open {
                        let _ = app.update(cx, |this, cx| match reason {
                            gpui_kit::base::DialogChangeReason::Confirm => {
                                this.submit_task_form(window, cx)
                            }
                            _ => this.cancel_task_form(window, cx),
                        });
                    }
                }),
        )
    }

    fn new_task_properties(&self, form: &TaskForm, cx: &mut Context<Self>) -> Div {
        let today = Local::now().date_naive();
        let typed = form
            .is_entry()
            .then(|| parse::parse_quick(form.inputs[0].text(cx), today));
        let schedule = typed
            .as_ref()
            .and_then(|typed| quick::suggested_schedule(form, typed, today, cx));
        let tags = typed
            .as_ref()
            .map(|typed| quick::tag_preview(typed, form, cx))
            .unwrap_or_default();
        div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(div().w(px(144.)).child(self.task_status_field(form)))
            .when_some(schedule.clone(), |row, label| {
                row.child(
                    Button::new("edit-parsed-date")
                        .small()
                        .when(self.on_tablet(), |button| button.h(self.metrics().course))
                        .label(label.clone())
                        .accessibility_label(format!("Edit due date, {label}"))
                        .tooltip("Edit due date")
                        .disabled(form.busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(form) = this.editable_task_form() {
                                quick::apply_typed_details(form, cx);
                                form.inputs[2].focus_handle(cx).focus(window, cx);
                            }
                        })),
                )
            })
            .when(schedule.is_none(), |row| {
                row.child(div().w(px(136.)).child(form.input(2, self, cx)))
                    .child(div().w(px(100.)).child(form.input(3, self, cx)))
            })
            .child(
                div()
                    .min_w(px(140.))
                    .flex_1()
                    .child(form.input(7, self, cx)),
            )
            .when(!tags.is_empty(), |row| {
                row.child(
                    Button::new("edit-parsed-tags")
                        .debug_selector(|| "task-tag-preview".into())
                        .small()
                        .when(self.on_tablet(), |button| button.h(self.metrics().course))
                        .ghost()
                        .accessibility_label(format!("Edit tags, {tags}"))
                        .child(
                            div()
                                .truncate()
                                .max_w(px(190.))
                                .text_color(rgb(TEXT))
                                .child(tags),
                        )
                        .disabled(form.busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(form) = this.editable_task_form() {
                                form.expand(cx);
                                form.inputs[6].focus_handle(cx).focus(window, cx);
                                cx.notify();
                            }
                        })),
                )
            })
    }
}
