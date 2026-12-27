use castle_runtime::AppSnapshot;
use chrono::Local;
use gpui::{Context, Div, SharedString, div, prelude::*, rgb};
use gpui_kit::component::{
    Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
};

use super::CastleApp;
use crate::{
    theme::*,
    ui::{library::plural, sidebar::sidebar_label},
};

impl CastleApp {
    pub(in crate::ui) fn tasks_sidebar(
        &self,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let today = Local::now().date_naive();
        div()
            .child(sidebar_label("Groups"))
            .children(self.task_groups().enumerate().map(|(index, group)| {
                let count = library
                    .tasks
                    .iter()
                    .filter(|task| group.matches(task, today))
                    .count();
                let selected = group.same_filter(&self.tasks.group);
                let label = group.label().to_owned();
                let row = self.sidebar_row(
                    SharedString::from(format!("task-group-{group:?}")),
                    None,
                    label.clone(),
                    selected,
                );
                self.first_sidebar_row(row, index == 0, selected)
                    .aria_label(format!(
                        "{label}, {count} {}",
                        plural(count, "task", "tasks")
                    ))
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
                    .map(|row| self.lift_row(row))
            }))
            .child(
                div().mt_1().flex().child(
                    Button::new("new-task-group")
                        .ghost()
                        .small()
                        .icon(Icon::default().path("16/small-plus"))
                        .label("New group")
                        .disabled(self.client.is_none())
                        .on_click(
                            cx.listener(|this, _, window, cx| this.start_task_group(window, cx)),
                        ),
                ),
            )
    }
}
