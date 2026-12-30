//! The editors that open on a task card: its statuses, title, due date and
//! estimate. They keep their size at any zoom.

use castle_runtime::{CanvasNode, Task};
use chrono::{Datelike, Local, NaiveDate};
use gpui::{
    AnyElement, Context, DismissEvent, Div, Entity, Focusable, MouseButton, SharedString, Stateful,
    Subscription, Window, anchored, deferred, div, prelude::*, px, relative, rgb,
};
use gpui_kit::component::{
    calendar::{CalendarEvent, CalendarState, Date},
    input::{InputEvent, InputState},
    menu::{PopupMenu, PopupMenuItem},
};

use super::{
    super::{CastleApp, OpenCanvas},
    task_for_node,
};
use crate::{
    theme::*,
    ui::{
        actions::SaveNote,
        controls::{Picker, compact_button, form_input, month_grid},
        panel::afloat,
        rem_size::RemSize,
        tasks::{
            TASK_STATUSES, date_choices,
            fields::{
                ESTIMATES, estimate_label, read_due_time, read_estimate, set_due, set_due_time,
            },
            readable_status,
            stone::status_choice,
        },
    },
};

/// The part of a task a card edits in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui::canvas) enum TaskField {
    Status,
    Title,
    Due,
    Estimate,
}

pub(in crate::ui::canvas) struct TaskMenu {
    node: String,
    editor: Editor,
    error: Option<&'static str>,
    _events: Vec<Subscription>,
}

enum Editor {
    Status(Entity<PopupMenu>),
    Title(Entity<InputState>),
    Due {
        calendar: Entity<CalendarState>,
        time: Entity<InputState>,
    },
    Estimate(Entity<InputState>),
}

impl TaskMenu {
    fn field(&self) -> TaskField {
        match self.editor {
            Editor::Status(_) => TaskField::Status,
            Editor::Title(_) => TaskField::Title,
            Editor::Due { .. } => TaskField::Due,
            Editor::Estimate(_) => TaskField::Estimate,
        }
    }
}

impl OpenCanvas {
    pub(super) fn task_menu_on(&self, node: &str, field: TaskField) -> bool {
        self.task_menu
            .as_ref()
            .is_some_and(|menu| menu.node == node && menu.field() == field)
    }
}

fn kit_date(date: NaiveDate) -> Option<jiff::civil::Date> {
    jiff::civil::Date::new(
        date.year().try_into().ok()?,
        date.month().try_into().ok()?,
        date.day().try_into().ok()?,
    )
    .ok()
}

fn picked_date(date: Date) -> Option<NaiveDate> {
    let Date::Single(Some(date)) = date else {
        return None;
    };
    NaiveDate::from_ymd_opt(
        date.year().into(),
        date.month().try_into().ok()?,
        date.day().try_into().ok()?,
    )
}

impl CastleApp {
    /// The task on the card `node`, if it is one.
    fn canvas_task(&self, node: &str) -> Option<&Task> {
        let active = self.canvas.active.as_ref()?;
        let node = active
            .document
            .data
            .nodes
            .iter()
            .find(|other| other.id == node)?;
        task_for_node(self.library_state.snapshot()?, node)
    }

    /// Opens the editor of one field on the task card `node`.
    pub(in crate::ui::canvas) fn open_task_menu(
        &mut self,
        node: &str,
        field: TaskField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.apply_canvas_value(cx) {
            return;
        }
        let Some(task) = self
            .canvas_task(node)
            .filter(|task| self.task_editable(&task.id))
            .cloned()
        else {
            return;
        };
        let mut events = Vec::new();
        let editor = match field {
            TaskField::Status => {
                let popup = self.status_menu(&task, window, cx);
                events.push(cx.subscribe_in(
                    &popup,
                    window,
                    |this, _, _: &DismissEvent, window, cx| this.close_task_menu(window, cx),
                ));
                popup.focus_handle(cx).focus(window, cx);
                Editor::Status(popup)
            }
            TaskField::Title => {
                let title = field_input("Task title", task.title.clone(), window, cx);
                title.focus_handle(cx).focus(window, cx);
                Editor::Title(title)
            }
            TaskField::Due => {
                let calendar = cx.new(|cx| {
                    let mut calendar = CalendarState::new(window, cx);
                    if let Some(date) = task
                        .target_date
                        .parse::<NaiveDate>()
                        .ok()
                        .and_then(kit_date)
                    {
                        calendar.apply_date(Date::Single(Some(date)));
                    }
                    calendar
                });
                events.push(cx.subscribe_in(
                    &calendar,
                    window,
                    |this, _, event: &CalendarEvent, window, cx| {
                        let CalendarEvent::Selected(date) = event;
                        if let Some(date) = picked_date(*date) {
                            this.choose_due(Some(date), window, cx);
                        }
                    },
                ));
                let time = field_input("Time, such as 14:30", task.target_time.clone(), window, cx);
                calendar.read(cx).focus_handle.clone().focus(window, cx);
                Editor::Due { calendar, time }
            }
            TaskField::Estimate => {
                let estimate =
                    field_input("Other, such as 3h or 1h 30m", String::new(), window, cx);
                estimate.focus_handle(cx).focus(window, cx);
                Editor::Estimate(estimate)
            }
        };
        if let Editor::Title(input) | Editor::Estimate(input) | Editor::Due { time: input, .. } =
            &editor
        {
            events.push(
                cx.subscribe_in(input, window, |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Some(active) = &mut this.canvas.active
                        && let Some(menu) = &mut active.task_menu
                        && (menu.error.take().is_some()
                            || matches!(menu.editor, Editor::Due { .. }))
                    {
                        cx.notify();
                    }
                }),
            );
        }
        if let Some(active) = &mut self.canvas.active {
            active.relation_menu = None;
            active.task_menu = Some(TaskMenu {
                node: node.to_owned(),
                editor,
                error: None,
                _events: events,
            });
        }
        cx.notify();
    }

    fn close_task_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(active) = &mut self.canvas.active
            && active.task_menu.take().is_some()
        {
            active.focus.focus(window, cx);
            cx.notify();
        }
    }

    fn reject_task_field(&mut self, reason: &'static str, cx: &mut Context<Self>) {
        if let Some(active) = &mut self.canvas.active
            && let Some(menu) = &mut active.task_menu
        {
            menu.error = Some(reason);
            cx.notify();
        }
    }

    fn status_menu(
        &self,
        task: &Task,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let app = cx.weak_entity();
        let current = task.status;
        let repeats = task.recurrence.is_some();
        let task_id = task.id.clone();
        PopupMenu::build(window, cx, move |menu, _, _| {
            let menu = TASK_STATUSES.into_iter().fold(
                menu.accessibility_label("Status").min_w(px(180.)),
                |menu, status| {
                    let (app, task_id) = (app.clone(), task_id.clone());
                    menu.item(
                        PopupMenuItem::element(move |_, _| {
                            let selector = format!("canvas-task-set-{}", status.as_str());
                            status_choice(status).debug_selector(move || selector)
                        })
                        .accessibility_label(readable_status(status))
                        .checked(status == current)
                        .on_click(move |_, _, cx| {
                            if status != current {
                                let _ = app.update(cx, |this, cx| {
                                    this.set_canvas_task_status(&task_id, status, cx)
                                });
                            }
                        }),
                    )
                },
            );
            if repeats {
                menu.separator().label("Done moves it to its next date")
            } else {
                menu
            }
        })
    }

    /// Sets the due date chosen, with the time typed beside it.
    fn choose_due(&mut self, date: Option<NaiveDate>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((task_id, time)) = self.open_editor(|editor| match editor {
            Editor::Due { time, .. } => Some(time.clone()),
            _ => None,
        }) else {
            return;
        };
        let Some(time) = read_due_time(&time.read(cx).value()) else {
            return self.reject_task_field("Enter a time such as 14:30 or 2pm.", cx);
        };
        self.edit_task_fields(
            &task_id,
            |fields| {
                set_due(fields, date);
                if date.is_some() {
                    set_due_time(fields, time);
                }
            },
            cx,
        );
        self.close_task_menu(window, cx);
    }

    fn choose_estimate(&mut self, minutes: i64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((task_id, ())) =
            self.open_editor(|editor| matches!(editor, Editor::Estimate(_)).then_some(()))
        {
            self.edit_task_fields(&task_id, |fields| fields.estimate_minutes = minutes, cx);
            self.close_task_menu(window, cx);
        }
    }

    /// Saves what was typed in the open editor.
    fn submit_task_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((task_id, input)) = self.open_editor(|editor| match editor {
            Editor::Status(_) => None,
            Editor::Title(input) | Editor::Estimate(input) | Editor::Due { time: input, .. } => {
                Some(input.clone())
            }
        }) else {
            return;
        };
        let typed = input.read(cx).value().trim().to_owned();
        let field = self
            .canvas
            .active
            .as_ref()
            .and_then(|active| active.task_menu.as_ref())
            .map(TaskMenu::field);
        match field {
            Some(TaskField::Title) => {
                if typed.is_empty() {
                    return self.reject_task_field("Enter a task title.", cx);
                }
                self.edit_task_fields(&task_id, |fields| fields.title = typed, cx);
            }
            Some(TaskField::Due) => {
                let Some(time) = read_due_time(&typed) else {
                    return self.reject_task_field("Enter a time such as 14:30 or 2pm.", cx);
                };
                self.edit_task_fields(&task_id, |fields| set_due_time(fields, time), cx);
            }
            Some(TaskField::Estimate) if !typed.is_empty() => {
                let Some(minutes) = read_estimate(&typed) else {
                    return self.reject_task_field("Enter a time such as 45m or 1h 30m.", cx);
                };
                self.edit_task_fields(&task_id, |fields| fields.estimate_minutes = minutes, cx);
            }
            _ => {}
        }
        self.close_task_menu(window, cx);
    }

    /// The task whose editor is open, with what `pick` takes from the editor.
    fn open_editor<T>(&self, pick: impl FnOnce(&Editor) -> Option<T>) -> Option<(String, T)> {
        let menu = self.canvas.active.as_ref()?.task_menu.as_ref()?;
        Some((
            self.canvas_task(&menu.node)?.id.clone(),
            pick(&menu.editor)?,
        ))
    }

    /// The editor of `field` if it is open on this card, beneath its control.
    pub(super) fn render_task_menu(
        &self,
        active: &OpenCanvas,
        node: &CanvasNode,
        task: &Task,
        field: TaskField,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = active
            .task_menu
            .as_ref()
            .filter(|menu| menu.node == node.id && menu.field() == field)?;
        let editor = match &menu.editor {
            Editor::Status(popup) => popup.clone().into_any_element(),
            Editor::Title(input) => editor_panel("canvas-task-title-editor", cx)
                .w(px(300.))
                .child(form_input(
                    input,
                    "canvas-task-title-input",
                    "Task title",
                    SaveNote,
                ))
                .children(menu.error.map(editor_error))
                .into_any_element(),
            Editor::Due { calendar, time } => {
                let today = Local::now().date_naive();
                let due = task.target_date.parse::<NaiveDate>().ok();
                let start = read_due_time(&time.read(cx).value())
                    .unwrap_or_else(|| task.target_time.clone());
                let clock = Picker::time("canvas-task-clock", "Due time", &start)
                    .icon_only()
                    .on_pick(
                        self.metrics(),
                        cx.listener(|this, choice: &str, window, cx| {
                            if let Some((_, time)) = this.open_editor(|editor| {
                                if let Editor::Due { time, .. } = editor {
                                    Some(time.clone())
                                } else {
                                    None
                                }
                            }) {
                                time.update(cx, |input, cx| {
                                    input.set_value(choice.to_owned(), window, cx)
                                });
                                this.submit_task_menu(window, cx);
                            }
                        }),
                    );
                editor_panel("canvas-task-due-editor", cx)
                    .child(choices(date_choices(today).map(|(label, date)| {
                        compact_button(
                            SharedString::from(format!("canvas-due-{label}")),
                            label,
                            date == due,
                        )
                        .debug_selector(move || format!("canvas-due-{label}"))
                        .h(px(26.))
                        .px_2()
                        .on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.choose_due(date, window, cx)
                            }),
                        )
                    })))
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .child(month_grid(calendar, self.metrics().menu_row)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().w(self.metrics().task_relation_row).child(clock))
                            .child(
                                form_input(time, "canvas-task-time-input", "Due time", SaveNote)
                                    .flex_1(),
                            ),
                    )
                    .children(menu.error.map(editor_error))
                    .into_any_element()
            }
            Editor::Estimate(input) => editor_panel("canvas-task-estimate-editor", cx)
                .w(px(264.))
                .child(choices([0].into_iter().chain(ESTIMATES).map(|minutes| {
                    compact_button(
                        ("canvas-estimate", minutes as usize),
                        estimate_label(minutes),
                        task.estimate_minutes == minutes,
                    )
                    .debug_selector(move || format!("canvas-estimate-{minutes}"))
                    .h(px(26.))
                    .px_2()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose_estimate(minutes, window, cx)
                    }))
                })))
                .child(form_input(
                    input,
                    "canvas-task-estimate-input",
                    "Estimate",
                    SaveNote,
                ))
                .children(menu.error.map(editor_error))
                .into_any_element(),
        };
        // The card scales its contents with the board. An editor is a
        // control, so it returns to the window's own size.
        let editor = RemSize {
            rem_size: window.rem_size(),
            child: editor,
        };
        Some(
            div()
                .absolute()
                .left_0()
                .map(|anchor| match field {
                    // The title is edited where it stands.
                    TaskField::Title => anchor.top_0().mt(px(-12.)).ml(px(-18.)),
                    _ => anchor.top(relative(1.)).mt(px(6.)),
                })
                .child(deferred(
                    anchored().snap_to_window_with_margin(px(8.)).child(
                        crate::ui::motion::popover("task-menu-in", div().occlude().child(editor)),
                    ),
                ))
                .into_any_element(),
        )
    }
}

fn field_input(
    placeholder: &'static str,
    value: String,
    window: &mut Window,
    cx: &mut Context<CastleApp>,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    })
}

fn editor_panel(id: &'static str, cx: &mut Context<CastleApp>) -> Stateful<Div> {
    afloat(div())
        .id(id)
        .debug_selector(move || id.to_owned())
        .p_2()
        .flex()
        .flex_col()
        .gap_2()
        .text_color(rgb(TEXT))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down_out(cx.listener(|this, _, window, cx| {
            // The time picker can extend beyond the card's date panel.
            if !gpui_kit::base::GlobalState::is_in_deferred_context(cx) {
                this.close_task_menu(window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &SaveNote, window, cx| this.submit_task_menu(window, cx)))
}

fn choices(items: impl IntoIterator<Item = impl IntoElement>) -> Div {
    div().flex().flex_wrap().gap_1().children(items)
}

fn editor_error(reason: &'static str) -> Div {
    div()
        .text_size(px(12.5))
        .text_color(rgb(DANGER))
        .child(reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_dates_keep_their_day() {
        let date = NaiveDate::from_ymd_opt(2027, 2, 28).unwrap();
        assert_eq!(picked_date(Date::Single(kit_date(date))), Some(date));
        assert_eq!(picked_date(Date::Single(None)), None);
    }
}
