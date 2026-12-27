//! Actions for a sidebar row, also available on right-click in the chat header.
use super::{view::thread_item, *};
use gpui::{SharedString, WeakEntity};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};

// Archive and worktree removal can target a row without selecting its thread.
fn item(
    app: &WeakEntity<CastleApp>,
    label: &'static str,
    action: impl Fn(&mut CastleApp, &mut Window, &mut Context<CastleApp>) + 'static,
) -> PopupMenuItem {
    let app = app.clone();
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        let _ = app.update(cx, |app, cx| {
            if app.route == Route::Code {
                action(app, window, cx);
            }
        });
    })
}

pub(super) fn build(
    app: WeakEntity<CastleApp>,
    key: Key,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + Clone {
    move |menu, window, cx| {
        let Some(view) = app.upgrade() else {
            return menu;
        };
        let coding = &view.read(cx).coding;
        let Some(index) = coding.chat_index(key) else {
            return menu;
        };
        let thread = &coding.threads[index];
        let selected = coding.selected == index;
        let open = selected && coding.open();
        let mut menu = menu.min_w(px(200.));
        if open && thread.id.is_some() {
            let disabled = !thread.can_change();
            menu = menu
                .item(
                    thread_item(&app, key, "Rename…", CastleApp::begin_code_rename)
                        .disabled(disabled),
                )
                .item(
                    thread_item(&app, key, "Fork", |app, window, cx| {
                        app.fork_code(None, window, cx)
                    })
                    .disabled(disabled),
                )
                .item(
                    thread_item(&app, key, "Compact", |app, _, cx| app.compact_code(cx))
                        .disabled(disabled),
                )
                .separator();
        }
        if thread.id.is_some() || !open {
            let archive = item(&app, "Archive thread", move |app, _, cx| {
                app.archive_thread(key, cx);
            });
            menu = menu.item(archive.disabled(!thread.can_archive(cx)));
        }
        if selected && (!thread.turns.is_empty() || coding.threads.len() > 1) {
            // A thread can close while its agent is signed out.
            let close = item(&app, "Close thread", move |app, window, cx| {
                if app.coding.current().key() == key {
                    app.close_thread(window, cx);
                }
            });
            menu = menu
                .item(close.disabled(thread.busy() || thread.has_draft(cx) || thread.repo.action));
        }
        if let Some(place) = thread.place().filter(|place| place.in_worktree()) {
            let path = place.checkout().to_owned();
            let remove = item(&app, "Remove worktree…", move |app, window, cx| {
                app.remove_checkout(path.clone(), window, cx);
            });
            menu = menu.separator().item(remove.danger());
        }
        if !open {
            return menu;
        }
        let usable = coding.ready() && !thread.blocked();
        let worktree = thread
            .repo
            .status
            .as_ref()
            .filter(|s| !s.head.is_empty())
            .map(|s| (s.branches.clone(), !thread.repo.action));
        let projects = thread.unsent() && thread.folder.is_some();
        if let Some((branches, ready)) = worktree {
            menu = menu.separator();
            menu = if ready {
                let app = app.clone();
                menu.submenu("New worktree from", window, cx, move |menu, _, _| {
                    worktree_menu(menu, &app, key, &branches)
                })
            } else {
                menu.item(PopupMenuItem::new("Creating worktree…").disabled(true))
            };
        }
        menu = menu.separator();
        for (label, panel, shown) in [
            ("Projects…", Panel::Projects, projects),
            ("Agent settings…", Panel::Settings, true),
        ] {
            if shown {
                menu = menu.item(
                    thread_item(&app, key, label, move |app, window, cx| {
                        app.close_sidebar_overlay(cx);
                        if app.coding.current().panel != panel {
                            app.set_code_panel(panel, window, cx);
                        }
                    })
                    .disabled(!usable),
                );
            }
        }
        menu
    }
}

/// Committed files go into the new checkout. Local edits stay in this one.
fn worktree_menu(
    menu: PopupMenu,
    app: &WeakEntity<CastleApp>,
    key: Key,
    branches: &[String],
) -> PopupMenu {
    let mut menu = menu.min_w(px(200.)).max_h(px(320.)).scrollable(true);
    let branches = branches.iter().cloned().map(Some);
    for base in std::iter::once(None).chain(branches) {
        let label = base
            .clone()
            .map_or("Current commit".into(), SharedString::from);
        menu = menu.item(thread_item(app, key, label, move |app, window, cx| {
            app.code_worktree(base.clone(), window, cx)
        }));
    }
    menu
}
