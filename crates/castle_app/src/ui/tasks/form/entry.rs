//! Capture a task where the list starts, using the same draft as the full editor.

use super::*;
use crate::ui::brick;

impl TaskForm {
    pub(in crate::ui::tasks) fn is_entry(&self) -> bool {
        self.mode == FormMode::QuickAdd
    }

    pub(super) fn expand(&mut self, cx: &mut Context<CastleApp>) {
        quick::apply_typed_details(self, cx);
        if let FieldInput::Plain(title) = &self.inputs[0] {
            title.update(cx, |input, _| {
                input.set_plain(false);
                input.set_placeholder(FIELDS[0].2);
            });
        }
        self.mode = FormMode::Full;
    }
}

impl CastleApp {
    pub(in crate::ui::tasks) fn task_entry_row(
        &self,
        form: &TaskForm,
        cx: &mut Context<Self>,
    ) -> Div {
        let today = Local::now().date_naive();
        let typed = parse::parse_quick(form.inputs[0].text(cx), today);
        let schedule = quick::suggested_schedule(form, &typed, today, cx);
        let tags = quick::tag_preview(&typed, form, cx);
        let names = self.task_group_names();
        let group = form.inputs[7].clone();

        let title = div()
            .flex_1()
            .min_w(px(185.))
            .h(self.metrics().course)
            .flex()
            .items_center()
            .gap(px(super::super::stone::GAP))
            .child(
                div()
                    .flex_none()
                    .size(px(14.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(rgb(QUIET)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(form.input(0, self, cx)),
            );

        let details = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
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
                row.child(div().w(px(123.)).child(form.input(2, self, cx)))
                    .when(!form.inputs[3].text(cx).is_empty(), |row| {
                        row.child(div().w(px(82.)).child(form.input(3, self, cx)))
                    })
            })
            .child(self.task_date_choices(form.busy, cx))
            .child(div().w(px(106.)).child(form.input(7, self, cx)))
            .when(!names.is_empty(), |row| {
                row.child(
                    Button::new("pick-task-group")
                        .small()
                        .when(self.on_tablet(), |button| button.h(self.metrics().course))
                        .ghost()
                        .disabled(form.busy)
                        .label("Choose group")
                        .dropdown_caret(true)
                        .dropdown_menu(move |menu, _, _| {
                            std::iter::once(String::new())
                                .chain(names.iter().cloned())
                                .fold(menu, |menu, name| {
                                    let group = group.clone();
                                    menu.item(
                                        PopupMenuItem::new(if name.is_empty() {
                                            "Inbox".to_owned()
                                        } else {
                                            name.clone()
                                        })
                                        .on_click(move |_, _, cx| group.set_text(&name, cx)),
                                    )
                                })
                        }),
                )
            })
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
            });

        self.brick
            .slab()
            .debug_selector(|| "task-entry-row".into())
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(5.))
            .mb(px(brick::GAP))
            .pl(px(17.))
            .pr(px(10.))
            .py(px(8.))
            .text_size(px(UI_SIZE))
            .line_height(px(UI_LINE))
            .child(
                self.course()
                    .items_center()
                    .child(title)
                    .child(self.task_form_actions(form, cx)),
            )
            .child(details)
            .when_some(form.error.as_ref(), |row, error| {
                row.child(form_error(error))
            })
    }
}
