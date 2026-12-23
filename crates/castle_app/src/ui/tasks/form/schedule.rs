use super::*;

pub(in crate::ui::tasks) const REPEATS: [(Option<TaskRecurrence>, &str); 4] = [
    (None, "Never"),
    (Some(TaskRecurrence::Daily), "Daily"),
    (Some(TaskRecurrence::Weekly), "Weekly"),
    (Some(TaskRecurrence::Monthly), "Monthly"),
];
pub(in crate::ui::tasks) const REMINDERS: [(Option<u32>, &str); 5] = [
    (None, "Off"),
    (Some(0), "At due time"),
    (Some(15), "15 min before"),
    (Some(60), "1 hour before"),
    (Some(1440), "1 day before"),
];

pub(in crate::ui::tasks) fn repeat_label(value: Option<TaskRecurrence>) -> &'static str {
    REPEATS
        .iter()
        .find(|(r, _)| *r == value)
        .map_or("Never", |(_, label)| label)
}

pub(in crate::ui::tasks) fn reminder_label(value: Option<u32>) -> String {
    REMINDERS.iter().find(|(r, _)| *r == value).map_or_else(
        || format!("{} min before", value.unwrap_or_default()),
        |(_, label)| label.to_string(),
    )
}

impl CastleApp {
    pub(super) fn task_schedule_choices(&self, form: &TaskForm, cx: &mut Context<Self>) -> Div {
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(schedule_menu(
                "Repeat",
                repeat_label(form.recurrence).into(),
                form.recurrence,
                REPEATS,
                form.busy,
                |f, r| f.recurrence = r,
                cx,
            ))
            .child(schedule_menu(
                "Reminder",
                reminder_label(form.reminder_minutes),
                form.reminder_minutes,
                REMINDERS,
                form.busy,
                |f, m| f.reminder_minutes = m,
                cx,
            ))
            .when(
                form.reminder_minutes.is_some() && form.inputs[3].read(cx).text().trim().is_empty(),
                |row| {
                    row.child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child("Without a time, reminders use 09:00."),
                    )
                },
            )
    }
}

fn schedule_menu<T: Copy + Eq + 'static, const N: usize>(
    label: &'static str,
    value: String,
    current: Option<T>,
    options: [(Option<T>, &'static str); N],
    busy: bool,
    set: fn(&mut TaskForm, Option<T>),
    cx: &mut Context<CastleApp>,
) -> Div {
    let app = cx.weak_entity();
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(div().text_xs().text_color(rgb(TEXT_SECONDARY)).child(label))
        .child(
            Button::new(label)
                .small()
                .ghost()
                .dropdown_caret(true)
                .disabled(busy)
                .accessibility_label(format!("{label}, {value}"))
                .label(value)
                .dropdown_menu(move |menu, _, _| {
                    options.into_iter().fold(menu, |menu, (choice, title)| {
                        let app = app.clone();
                        menu.item(
                            PopupMenuItem::new(title)
                                .checked(current == choice)
                                .on_click(move |_, _, cx| {
                                    let _ = app.update(cx, |this, cx| {
                                        if let Some(form) = this.editable_task_form() {
                                            set(form, choice);
                                            cx.notify();
                                        }
                                    });
                                }),
                        )
                    })
                }),
        )
}
