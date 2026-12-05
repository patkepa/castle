use castle_runtime::{Task, TaskStatus};
use gpui::{ClipboardItem, Context, Div, IntoElement, Stateful, Window};
use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};

use super::{CastleApp, TASK_STATUSES, status_label};
use crate::{
    route::Route,
    ui::library_context::{castle_link, obsidian_link},
};

#[derive(Clone, Copy)]
enum TaskMenuAction {
    Open,
    CopyCastleLink,
    CopyObsidianLink,
    CopyId,
    Edit,
    SetStatus(TaskStatus),
    Delete,
}

impl CastleApp {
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
            let item = {
                let app = app.clone();
                let id = id.clone();
                move |label: &'static str, action| {
                    let app = app.clone();
                    let id = id.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = app.update(cx, |view, cx| {
                            if view.route.is_tasks() && view.library_state.active_epoch() == epoch {
                                view.run_task_menu_action(&id, action, window, cx);
                            }
                        });
                    })
                }
            };
            let can_edit = view.client.is_some()
                && !view.tasks.busy.contains(&id)
                && !view.task_form_edits(&id);
            let delete_label = if view.phone.is_some() {
                // The phone deletes at once and offers Undo.
                "Move to Trash"
            } else if view.tasks.pending_delete.as_deref() == Some(&id) {
                "Confirm move to Trash"
            } else {
                "Move to Trash…"
            };
            let menu = menu
                .item(item("Open", TaskMenuAction::Open))
                .separator()
                .item(item("Copy Castle link", TaskMenuAction::CopyCastleLink))
                .item(item("Copy Obsidian link", TaskMenuAction::CopyObsidianLink))
                .item(item("Copy record ID", TaskMenuAction::CopyId));
            if !can_edit {
                return menu;
            }
            let status_item = item.clone();
            menu.separator()
                .item(item("Edit task", TaskMenuAction::Edit))
                .submenu("Set status", window, cx, move |menu, _, _| {
                    TASK_STATUSES.into_iter().fold(menu, |menu, next| {
                        menu.item(
                            status_item(status_label(next), TaskMenuAction::SetStatus(next))
                                .disabled(next == status),
                        )
                    })
                })
                .item(item("Change due date…", TaskMenuAction::Edit))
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
        let (value, message) = match action {
            TaskMenuAction::Open => {
                self.follow_reader_route(Route::Note(task.note_id.clone()), None, window, cx);
                return;
            }
            TaskMenuAction::Edit => {
                self.open_task_form(Some(id), window, cx);
                return;
            }
            TaskMenuAction::SetStatus(status) => {
                if task.status != status {
                    self.change_task_status(id.to_owned(), status, cx);
                }
                return;
            }
            TaskMenuAction::Delete => {
                self.request_delete_task(id.to_owned(), cx);
                return;
            }
            TaskMenuAction::CopyCastleLink => (castle_link(&task.route), "Castle link copied"),
            TaskMenuAction::CopyObsidianLink => {
                let Some(note) = library.note_by_id(&task.note_id) else {
                    return;
                };
                (
                    obsidian_link(&note.source_file, &task.title),
                    "Obsidian link copied",
                )
            }
            TaskMenuAction::CopyId => (id.to_owned(), "Task ID copied"),
        };
        cx.write_to_clipboard(ClipboardItem::new_string(value));
        if self.phone.is_some() {
            self.show_task_toast(message, None, cx);
            return;
        }
        self.tasks.notice = Some(message.into());
        cx.notify();
    }
}
