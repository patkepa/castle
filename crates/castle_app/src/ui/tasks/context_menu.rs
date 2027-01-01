use castle_runtime::{Task, TaskStatus};
use chrono::{Local, NaiveDate};
use gpui::{ClipboardItem, Context, Div, IntoElement, SharedString, Stateful, Window};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenu, PopupMenuItem};

use super::{
    CastleApp, TASK_STATUSES,
    form::quick::date_choices,
    presentation::{GROUP_TAG, custom_groups, tag_value},
    readable_status, stone,
};
use crate::ui::library_context::castle_link;

#[derive(Clone)]
enum TaskMenuAction {
    Code,
    ToggleDone,
    /// Moves the task to a day, named for the toast, or leaves it undated.
    SetDate(Option<NaiveDate>, &'static str),
    /// Moves the task into a group, or into the Inbox.
    SetGroup(Option<String>),
    /// Opens the phone's task screen on its date.
    PickDate,
    CopyCastleLink,
    Edit,
    SetStatus(TaskStatus),
    Delete,
}

impl CastleApp {
    /// The custom groups: those saved, and any a task names.
    pub(super) fn task_group_names(&self) -> Vec<String> {
        let saved = self
            .library_state
            .preferences()
            .task_groups
            .values()
            .flatten()
            .cloned()
            .collect::<Vec<_>>();
        self.library_state
            .snapshot()
            .map(|library| custom_groups(&saved, &library.tasks.iter().collect::<Vec<_>>()))
            .unwrap_or_default()
    }

    pub(super) fn task_context_menu(
        &self,
        target: Stateful<Div>,
        task: &Task,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let app = cx.weak_entity();
        let id = task.id.clone();
        let epoch = self.library_state.active_epoch();
        target.context_menu(move |menu, window, cx| {
            let Some(view) = app.upgrade().filter(|view| {
                let view = view.read(cx);
                view.route.is_tasks() && view.library_state.active_epoch() == epoch
            }) else {
                return menu;
            };
            let view = view.read(cx);
            let Some(task) = view
                .library_state
                .snapshot()
                .and_then(|library| library.tasks.iter().find(|task| task.id == id))
            else {
                return menu;
            };
            let status = task.status;
            let dropdown = view.dropdown();
            let item = {
                let app = app.clone();
                let id = id.clone();
                move |label: &str, action: TaskMenuAction| {
                    let app = app.clone();
                    let id = id.clone();
                    let entry = match action {
                        TaskMenuAction::SetStatus(next) => stone::status_item(next, dropdown),
                        _ => PopupMenuItem::new(SharedString::from(label.to_owned())),
                    };
                    entry.on_click(move |_, window, cx| {
                        let _ = app.update(cx, |view, cx| {
                            if view.route.is_tasks() && view.library_state.active_epoch() == epoch {
                                view.run_task_menu_action(&id, action.clone(), window, cx);
                            }
                        });
                    })
                }
            };
            let can_edit = view.client.is_some()
                && !view.tasks.busy.contains(&id)
                && !view.task_form_edits(&id);
            if view.on_phone() {
                let groups = view.task_group_names();
                let task = task.clone();
                return phone_menu(menu, &task, groups, can_edit, item, window, cx);
            }
            let delete_label = if view.tasks.pending_delete.as_deref() == Some(&id) {
                "Confirm move to Trash"
            } else {
                "Move to Trash…"
            };
            let menu = menu.item(item("Copy Castle link", TaskMenuAction::CopyCastleLink));
            let code = |menu: PopupMenu| {
                if castle_runtime::coding::SUPPORTED {
                    menu.separator()
                        .item(item("Implement with an agent…", TaskMenuAction::Code))
                } else {
                    menu
                }
            };
            if !can_edit {
                return code(menu);
            }
            let status_item = item.clone();
            let menu = menu
                .separator()
                .item(item("Edit task", TaskMenuAction::Edit))
                .submenu("Set status", window, cx, move |menu, _, _| {
                    TASK_STATUSES.into_iter().fold(menu, |menu, next| {
                        menu.item(
                            status_item(readable_status(next), TaskMenuAction::SetStatus(next))
                                .disabled(next == status),
                        )
                    })
                })
                .item(item("Change due date…", TaskMenuAction::Edit));
            code(menu)
                .separator()
                .item(item(delete_label, TaskMenuAction::Delete).danger())
        })
    }

    fn run_task_menu_action(
        &mut self,
        id: &str,
        action: TaskMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let Some(task) = library.tasks.iter().find(|task| task.id == id) else {
            return;
        };
        match action {
            TaskMenuAction::Code => {
                let task = task.clone();
                self.code_from_task(&task, cx);
            }
            TaskMenuAction::Edit => self.open_task_form(Some(id), window, cx),
            TaskMenuAction::ToggleDone => self.toggle_phone_task_done(id.to_owned(), cx),
            TaskMenuAction::SetDate(date, label) => self.set_phone_task_date(id, date, label, cx),
            TaskMenuAction::PickDate => {
                self.open_phone_task_detail(id, Some(super::phone::DetailRow::Due), window, cx);
            }
            TaskMenuAction::SetGroup(group) => self.set_phone_task_group(id, group, cx),
            TaskMenuAction::SetStatus(status) => {
                if task.status != status {
                    self.change_task_status(id.to_owned(), status, cx);
                }
            }
            TaskMenuAction::Delete => self.request_delete_task(id.to_owned(), cx),
            TaskMenuAction::CopyCastleLink => {
                cx.write_to_clipboard(ClipboardItem::new_string(castle_link(&task.route)));
                let message = "Castle link copied";
                if self.policy().task_toasts {
                    self.show_task_toast(message, None, cx);
                } else {
                    self.tasks.notice = Some(message.into());
                    cx.notify();
                }
            }
        }
    }
}

/// The phone's long-press menu puts the most common changes first.
fn phone_menu(
    menu: PopupMenu,
    task: &Task,
    groups: Vec<String>,
    can_edit: bool,
    item: impl Fn(&str, TaskMenuAction) -> PopupMenuItem + Clone + 'static,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let copy_link = item("Copy Castle link", TaskMenuAction::CopyCastleLink);
    if !can_edit {
        return menu.item(copy_link);
    }
    let done = task.status == TaskStatus::Done;
    let status = task.status;
    let group = tag_value(&task.tags, GROUP_TAG).to_owned();
    let (dates, places, statuses) = (item.clone(), item.clone(), item.clone());
    menu.item(item(
        if done { "Mark as not done" } else { "Complete" },
        TaskMenuAction::ToggleDone,
    ))
    .submenu("Set date", window, cx, move |menu, _, _| {
        date_choices(Local::now().date_naive())
            .into_iter()
            .fold(menu, |menu, (label, date)| {
                menu.item(dates(label, TaskMenuAction::SetDate(date, label)))
            })
            .separator()
            .item(dates("Pick a date…", TaskMenuAction::PickDate))
    })
    .submenu("Move to group", window, cx, move |menu, _, _| {
        let menu =
            menu.item(places("Inbox", TaskMenuAction::SetGroup(None)).checked(group.is_empty()));
        groups.iter().fold(menu, |menu, name| {
            menu.item(
                places(name, TaskMenuAction::SetGroup(Some(name.clone())))
                    .checked(group.eq_ignore_ascii_case(name)),
            )
        })
    })
    .submenu("Status", window, cx, move |menu, _, _| {
        TASK_STATUSES.into_iter().fold(menu, |menu, next| {
            menu.item(
                statuses(readable_status(next), TaskMenuAction::SetStatus(next))
                    .checked(next == status),
            )
        })
    })
    .separator()
    .item(copy_link)
    .separator()
    // The phone deletes at once and offers Undo.
    .item(item("Move to Trash", TaskMenuAction::Delete).danger())
}
