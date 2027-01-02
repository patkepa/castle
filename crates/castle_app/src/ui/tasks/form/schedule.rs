use super::super::fields::{ESTIMATES, estimate_label};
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
    /// Keep a typed value available for a new group, tag or exact duration.
    pub(super) fn task_choice_input(
        &self,
        index: usize,
        input: &FieldInput,
        cx: &Context<Self>,
    ) -> Div {
        let (id, label, glyph) = match index {
            5 => ("pick-task-estimate", "Choose estimate", "stopwatch"),
            6 => ("pick-task-tags", "Choose tags", "tag"),
            _ => ("pick-task-group", "Choose group", "folder-close"),
        };
        let app = cx.weak_entity();
        let dropdown = self.dropdown();
        let field = input.clone();
        let button = Button::new(id)
            .ghost()
            .small()
            .h(self.metrics().task_relation_row)
            .accessibility_label(label)
            .tooltip(label)
            .child(icon(glyph, 16, QUIET))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, window, cx| {
                let menu = dropdown.menu(menu, window);
                // A library may have thousands of tasks. Collect choices only on open.
                let Some(app) = app.upgrade() else {
                    return menu;
                };
                let current = field.text(cx).trim();
                let options = app.read(cx).task_choices(index, current);
                if options.is_empty() {
                    return menu.label("No saved tags");
                }
                options
                    .into_iter()
                    .fold(menu, |menu, (label, selected, value)| {
                        let field = field.clone();
                        menu.item(
                            dropdown
                                .item(label)
                                .checked(selected)
                                .on_click(move |_, _, cx| field.set_text(&value, cx)),
                        )
                    })
            });
        div()
            .flex()
            .gap_1()
            .items_center()
            .child(div().min_w_0().flex_1().child(input.clone()))
            .child(button)
    }

    fn task_choices(&self, index: usize, current: &str) -> Vec<(String, bool, String)> {
        match index {
            5 => [0]
                .into_iter()
                .chain(ESTIMATES)
                .map(|minutes| {
                    let value = if minutes == 0 {
                        String::new()
                    } else {
                        minutes.to_string()
                    };
                    (
                        estimate_label(minutes),
                        parse_estimate(current).ok() == Some(minutes),
                        value,
                    )
                })
                .collect(),
            6 => self
                .library_state
                .snapshot()
                .into_iter()
                .flat_map(|library| quick::known_tags(library).into_values())
                .map(|tag| {
                    let chosen = quick::split_tags(current).any(|t| t.eq_ignore_ascii_case(&tag));
                    (format!("#{tag}"), chosen, quick::toggle_tag(current, &tag))
                })
                .collect(),
            _ => std::iter::once(String::new())
                .chain(self.task_group_names())
                .map(|group| {
                    let title = if group.is_empty() {
                        "Inbox".to_owned()
                    } else {
                        group.clone()
                    };
                    (title, group.eq_ignore_ascii_case(current), group)
                })
                .collect(),
        }
    }

    pub(super) fn task_schedule_choices(&self, form: &TaskForm, cx: &mut Context<Self>) -> Div {
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .child(schedule_menu(
                self.dropdown(),
                ("Repeat", repeat_label(form.recurrence).into()),
                form.recurrence,
                REPEATS,
                form.busy,
                |f, r| f.recurrence = r,
                cx,
            ))
            .child(schedule_menu(
                self.dropdown(),
                ("Reminder", reminder_label(form.reminder_minutes)),
                form.reminder_minutes,
                REMINDERS,
                form.busy,
                |f, m| f.reminder_minutes = m,
                cx,
            ))
            .when(
                form.reminder_minutes.is_some() && form.inputs[3].text(cx).trim().is_empty(),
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
    dropdown: crate::ui::controls::Dropdown,
    (label, value): (&'static str, String),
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
                .dropdown_menu(move |menu, window, _| {
                    let menu = dropdown.menu(menu, window);
                    options.into_iter().fold(menu, |menu, (choice, title)| {
                        let app = app.clone();
                        menu.item(dropdown.item(title).checked(current == choice).on_click(
                            move |_, _, cx| {
                                let _ = app.update(cx, |this, cx| {
                                    if let Some(form) = this.editable_task_form() {
                                        set(form, choice);
                                        cx.notify();
                                    }
                                });
                            },
                        ))
                    })
                }),
        )
}
