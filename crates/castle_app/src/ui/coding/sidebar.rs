//! The list of agents beside the page. Each project is one group, whichever
//! worktrees its agents work in.
use super::projects::{Entry, Group, name};
use super::view::{caption, column, row};
use super::*;
use crate::{
    theme::*,
    ui::{
        controls::{button, toolbar_button},
        icons::{icon, motion::disclosure},
        sidebar::sidebar_label,
    },
};
use castle_runtime::coding::git;
use gpui::{
    Anchor, AnyElement, App, Div, FontWeight, Role, SharedString, Stateful, WeakEntity, div, rgb,
};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use std::path::Path;

/// Room at the end of a row for its menu button.
const MENU_ROOM: f32 = 28.;

// A menu can outlive its row, so every action looks its target up again.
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

fn archive_item(app: &WeakEntity<CastleApp>, label: &'static str, path: &Path) -> PopupMenuItem {
    let path = path.to_owned();
    item(app, label, move |app, window, cx| {
        app.archive_checkout(&path, window, cx);
    })
}

fn remove_item(app: &WeakEntity<CastleApp>, path: &Path) -> PopupMenuItem {
    let path = path.to_owned();
    item(app, "Remove worktree…", move |app, window, cx| {
        app.remove_checkout(path.clone(), window, cx);
    })
    .danger()
}

/// Adds the same menu to a right click and to a button shown on hover. Folders
/// can share a name, so `id` has to come from something unique.
fn with_menu(
    row: Stateful<Div>,
    id: impl Into<SharedString>,
    selector: String,
    label: &str,
    build: impl Fn(PopupMenu, &App) -> PopupMenu + Clone + 'static,
) -> AnyElement {
    let id = id.into();
    let hover = id.clone();
    let context = build.clone();
    div()
        .id(SharedString::from(format!("{id}-row")))
        .group(id.clone())
        .relative()
        .child(row)
        .child(
            div().absolute().top(px(1.)).right_0().child(
                toolbar_button(id)
                    .debug_selector(move || selector.clone())
                    .size(px(MENU_ROOM))
                    .p_0()
                    .tab_stop(false)
                    .accessibility_label(format!("Actions for {label}"))
                    .child(
                        div()
                            .opacity(0.)
                            .group_hover(hover, |glyph| glyph.opacity(1.))
                            .child(icon("more", 14, MUTED)),
                    )
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                        build(menu, cx)
                    }),
            ),
        )
        .context_menu(move |menu, _, cx| context(menu, cx))
        .into_any_element()
}

impl CastleApp {
    pub(in crate::ui) fn code_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let coding = &self.coding;
        let mut list = column().gap_0();
        let threads = || coding.threads.iter().enumerate().rev();
        let mut pinned = threads().filter(|(_, t)| coding.pinned(t)).peekable();
        if pinned.peek().is_some() {
            list = list.child(sidebar_label("Pinned"));
        }
        for (index, _) in pinned {
            list = list.child(self.code_thread_row(index, cx));
        }
        let mut loose = threads()
            .filter(|(_, t)| t.folder.is_none() && !coding.pinned(t))
            .peekable();
        if loose.peek().is_some() {
            list = list.child(sidebar_label("Threads"));
        }
        for (index, _) in loose {
            list = list.child(self.code_thread_row(index, cx));
        }
        for group in coding.groups() {
            list = list.child(self.code_project_group(group, cx));
        }
        list.child(self.code_recent(cx))
            .children(self.code_archived(cx))
    }

    fn code_project_group(&self, group: Group<'_>, cx: &mut Context<Self>) -> Div {
        let coding = &self.coding;
        let collapsed = coding.projects.saved.collapsed.contains(group.path);
        let title = name(group.path);
        let count = group.entries.len();
        let threads = || {
            group.entries.iter().filter_map(|entry| match entry {
                Entry::Thread(index) => Some((*index, &coding.threads[*index])),
                Entry::Checkout(_) => None,
            })
        };
        // A hidden thread still has to be able to ask for attention.
        let (status, color) = threads()
            .filter(|(_, t)| collapsed && (t.waiting() || t.busy() || t.unread))
            .min_by_key(|(_, t)| (!t.waiting(), !t.busy()))
            .map_or(("", MUTED), |(_, t)| t.status(cx));
        let selected = collapsed && threads().any(|(index, _)| index == coding.selected);
        let path = group.path.to_owned();
        let selector = format!("code-project-{title}");
        let header = div()
            .id(SharedString::from(format!(
                "code-project-{}",
                group.path.display()
            )))
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(format!("{title} {count} {status}"))
            .aria_expanded(!collapsed)
            .tab_index(0)
            .flex()
            .items_center()
            .gap_1()
            .min_h(px(28.))
            .mt_3()
            .px_1()
            .rounded_md()
            .cursor_pointer()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(TEXT_SECONDARY))
            .hover(|header| header.bg(rgb(HOVER)))
            .focus(|header| header.bg(rgb(LINE)))
            .when(selected, |header| {
                header
                    .bg(rgb(ACTIVE))
                    .track_focus(&self.focus_regions.sidebar_selected)
                    .anchor_scroll(Some(self.focus_regions.sidebar_selected_anchor.clone()))
            })
            .child(disclosure(!collapsed, 12, MUTED))
            .child(div().min_w_0().flex_1().truncate().child(title))
            .child(if status.is_empty() {
                caption(count.to_string())
            } else {
                caption(status)
                    .debug_selector(|| "code-project-status".into())
                    .text_color(rgb(color))
            })
            .on_click(cx.listener(move |app, _, _, cx| app.toggle_code_project(&path, cx)));
        let mut view = column().gap_0().child(header);
        if !collapsed {
            for entry in group.entries {
                view = view.child(match entry {
                    Entry::Thread(index) => self.code_thread_row(index, cx),
                    Entry::Checkout(checkout) => self.code_checkout_row(checkout, cx),
                });
            }
        }
        view
    }

    fn code_thread_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let coding = &self.coding;
        let thread = &coding.threads[index];
        let checkout = thread.checkout().map(Path::to_owned);
        let removing = checkout
            .as_ref()
            .is_some_and(|path| coding.projects.removing.contains(path));
        let (status, color) = if removing {
            ("Removing…", WAITING)
        } else {
            thread.status(cx)
        };
        let label = thread.list_title(cx);
        let branch = thread
            .repo
            .status
            .as_ref()
            .map(|status| status.branch.clone())
            .or_else(|| {
                let checkout = coding.projects.checkout(checkout.as_deref()?)?;
                checkout.branch.clone()
            })
            .or_else(|| coding.pinned(thread).then(|| thread.folder_name())?)
            .unwrap_or_default();
        // Name the agent only when there is something to tell apart.
        let mixed = Agent::ALL.map(|a| coding.threads.iter().any(|t| t.agent == a)) == [true; 2];
        let detail = match (mixed, branch.is_empty()) {
            (false, _) => branch,
            (true, true) => thread.agent.name().into(),
            (true, false) => format!("{} · {branch}", thread.agent.name()),
        };
        let row = div()
            .id(("code-thread", index))
            .debug_selector(move || format!("code-thread-{index}"))
            .role(Role::Button)
            .aria_label(format!("{label} {detail} {status}"))
            .tab_index(0)
            .cursor_pointer()
            .rounded_md()
            .p_2()
            .hover(|r| r.bg(rgb(HOVER)))
            .focus(|r| r.bg(rgb(LINE)))
            .when(index == coding.selected, |r| {
                r.bg(rgb(ACTIVE))
                    .track_focus(&self.focus_regions.sidebar_selected)
                    .anchor_scroll(Some(self.focus_regions.sidebar_selected_anchor.clone()))
            })
            .child(
                div()
                    .pr(px(MENU_ROOM - 8.))
                    .truncate()
                    .text_size(px(13.))
                    .child(label.clone()),
            )
            .when(!detail.is_empty() || !status.is_empty(), |r| {
                r.child(
                    row()
                        .mt_1()
                        .child(caption(detail).truncate().flex_1().min_w_0())
                        .child(caption(status).text_color(rgb(color))),
                )
            })
            .on_click(cx.listener(move |app, _, window, cx| {
                if index < app.coding.threads.len() {
                    app.select_thread(index, window, cx);
                }
            }));
        let app = cx.weak_entity();
        let key = thread.key();
        with_menu(
            row,
            format!("code-thread-menu-{key}"),
            format!("code-thread-menu-{index}"),
            &label,
            move |menu, cx| {
                let Some(view) = app.upgrade() else {
                    return menu;
                };
                let coding = &view.read(cx).coding;
                let Some(thread) = coding.threads.iter().find(|t| t.key() == key) else {
                    return menu;
                };
                let archive = item(&app, "Archive thread", move |app, _, cx| {
                    app.archive_thread(key, cx);
                });
                let menu = menu.item(archive.disabled(!thread.can_archive(cx)));
                match thread.checkout() {
                    Some(path) if coding.projects.linked(path) => menu
                        .item(archive_item(&app, "Archive worktree", path))
                        .separator()
                        .item(remove_item(&app, path)),
                    _ => menu,
                }
            },
        )
    }

    fn code_checkout_row(&self, checkout: &git::Checkout, cx: &mut Context<Self>) -> AnyElement {
        let folder = name(&checkout.path);
        let label = checkout.branch.clone().unwrap_or_else(|| folder.clone());
        let removing = self.coding.projects.removing.contains(&checkout.path);
        let path = checkout.path.clone();
        let selector = format!("code-checkout-{folder}");
        let row = self
            .sidebar_row(
                SharedString::from(format!("code-checkout-{}", path.display())),
                Some(icon("folder-close", 14, MUTED).into_any_element()),
                label.clone(),
                false,
            )
            .debug_selector(move || selector.clone())
            .aria_label(format!("Start an agent in {folder} on {label}"))
            .pr(px(MENU_ROOM))
            .when(removing, |row| {
                row.child(caption("Removing…").text_color(rgb(WAITING)))
            })
            .on_click(cx.listener(move |app, _, window, cx| {
                app.open_code_project(path.clone(), None, window, cx);
                app.close_sidebar_overlay(cx);
            }));
        let app = cx.weak_entity();
        let (path, linked) = (checkout.path.clone(), checkout.linked);
        with_menu(
            row,
            format!("code-checkout-menu-{}", checkout.path.display()),
            format!("code-checkout-menu-{folder}"),
            &label,
            move |menu, _| {
                let open = path.clone();
                let menu = menu
                    .item(item(&app, "New thread", move |app, window, cx| {
                        app.open_code_project(open.clone(), None, window, cx);
                    }))
                    .item(archive_item(&app, "Archive", &path));
                if linked {
                    menu.separator().item(remove_item(&app, &path))
                } else {
                    menu
                }
            },
        )
    }

    /// Everything hidden from the groups above. A click brings it back.
    fn code_archived(&self, cx: &mut Context<Self>) -> Option<Div> {
        let coding = &self.coding;
        let checkouts = &coding.projects.saved.archived;
        let threads: Vec<_> = Agent::ALL
            .into_iter()
            .flat_map(|agent| {
                let archived = &coding.backend(agent).preferences.archived;
                archived.iter().map(move |saved| (agent, saved))
            })
            .collect();
        let count = checkouts.len() + threads.len();
        if count == 0 {
            return None;
        }
        let open = coding.projects.show_archived;
        let title = format!("Archived ({count})");
        let header = self
            .sidebar_row(
                "code-archived",
                Some(disclosure(open, 12, MUTED).into_any_element()),
                title,
                false,
            )
            .debug_selector(|| "code-archived".into())
            .aria_expanded(open)
            .mt_3()
            .on_click(cx.listener(|app, _, _, cx| {
                let projects = &mut app.coding.projects;
                projects.show_archived = !projects.show_archived;
                cx.notify();
            }));
        let mut view = column().gap_0().child(header);
        if !open {
            return Some(view);
        }
        let restore = |id: String, label: String| {
            self.sidebar_row(
                SharedString::from(id),
                Some(icon("undo", 14, MUTED).into_any_element()),
                label.clone(),
                false,
            )
            .aria_label(format!("Restore {label}"))
            .pr(px(MENU_ROOM))
        };
        for path in checkouts {
            let folder = name(path);
            let selector = format!("code-archived-{folder}");
            let target = path.clone();
            let row = restore(format!("code-archived-{}", path.display()), folder.clone())
                .debug_selector(move || selector.clone())
                .on_click(cx.listener(move |app, _, _, cx| app.restore_checkout(&target, cx)));
            let app = cx.weak_entity();
            let path = path.clone();
            view = view.child(with_menu(
                row,
                format!("code-archived-menu-{}", path.display()),
                format!("code-archived-menu-{folder}"),
                &folder,
                move |menu, cx| {
                    let target = path.clone();
                    let menu = menu.item(item(&app, "Restore", move |app, _, cx| {
                        app.restore_checkout(&target, cx);
                    }));
                    let linked =
                        |app: Entity<CastleApp>| app.read(cx).coding.projects.linked(&path);
                    if app.upgrade().is_some_and(linked) {
                        menu.separator().item(remove_item(&app, &path))
                    } else {
                        menu
                    }
                },
            ));
        }
        for (index, (agent, saved)) in threads.into_iter().enumerate() {
            let id = saved.id.clone();
            view = view.child(
                restore(format!("code-archived-{id}"), saved.title.clone())
                    .debug_selector(move || format!("code-archived-thread-{index}"))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.restore_thread(agent, id.clone(), window, cx);
                    })),
            );
        }
        Some(view)
    }

    /// Stored threads from the selected thread's folder.
    fn code_recent(&self, cx: &mut Context<Self>) -> Div {
        let coding = &self.coding;
        let mut list = column().gap_0();
        if let Some(folder) = &coding.current().folder {
            let mut rows = coding.recent_threads(folder);
            if !rows.is_empty() {
                list = list.child(
                    sidebar_label(format!(
                        "Recent in {}",
                        coding.current().folder_name().unwrap_or_default()
                    ))
                    .truncate(),
                );
            }
            let pins = |agent| &coding.backend(agent).preferences.pins;
            rows.sort_by_key(|(agent, r)| !pins(*agent).contains(&r.id));
            let mixed = Agent::ALL.map(|a| rows.iter().any(|(agent, _)| *agent == a)) == [true; 2];
            for (index, (agent, thread)) in rows.into_iter().enumerate() {
                let id = thread.id.clone();
                let title = if mixed {
                    format!("{} · {}", agent.name(), thread.title)
                } else {
                    thread.title.clone()
                };
                list = list.child(
                    self.sidebar_row(("code-recent", index), None, title, false)
                        .debug_selector(move || format!("code-recent-{index}"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.resume_thread(agent, &id, window, cx)
                        })),
                );
            }
        }
        if let Some(folder) = coding.current().folder.clone()
            && let Some((agent, cursor)) = Agent::ALL.into_iter().find_map(|agent| {
                let cursor = coding.backend(agent).cursors.get(folder.path())?;
                Some((agent, cursor.clone()))
            })
        {
            list = list.child(button("code-recent-more", "Load older threads").on_click(
                cx.listener(move |app, _, _, cx| {
                    app.coding.backend_mut(agent).cursors.remove(folder.path());
                    let action = Action::More {
                        folder: folder.clone(),
                        cursor: cursor.clone(),
                    };
                    app.coding.send_to(agent, action);
                    cx.notify();
                }),
            ));
        }
        list
    }
}
