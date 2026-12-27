//! The list of agents beside the page. Each project is one group, whichever
//! worktrees its agents work in.
use super::projects::{Saved, name};
use super::view::{caption, column, row, worktree_mark};
use super::*;
use crate::{
    theme::*,
    ui::{
        actions::CycleAgentThread,
        controls::{button, toolbar_button},
        icons::{icon, motion::disclosure},
    },
};
use gpui::{
    Anchor, AnyElement, App, Div, FontWeight, Role, SharedString, Stateful, WeakEntity, div, rgb,
};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use std::path::Path;

/// Width of each hover action at the end of a row.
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
    reveal: Option<ScrollHandle>,
    id: impl Into<SharedString>,
    selector: String,
    label: &str,
    archive: Option<AnyElement>,
    build: impl Fn(PopupMenu, &App) -> PopupMenu + Clone + 'static,
) -> AnyElement {
    let id = id.into();
    let hover = id.clone();
    let context = build.clone();
    div()
        .when_some(reveal, |wrapper, scroll| {
            // Measure the newly selected row, keeping the list still if it fits.
            wrapper.on_children_prepainted(move |children, window, cx| {
                let row = children[0];
                let view = scroll.bounds();
                let mut offset = scroll.offset();
                if row.top() < view.top() {
                    offset.y += view.top() - row.top();
                } else if row.bottom() > view.bottom() {
                    offset.y += view.bottom() - row.bottom();
                } else {
                    return;
                }
                scroll.set_offset(offset);
                window.defer(cx, |window, _| window.refresh());
            })
        })
        .id(SharedString::from(format!("{id}-row")))
        .group(id.clone())
        .relative()
        .child(row)
        .when_some(archive, |wrapper, button| {
            wrapper.child(
                div()
                    .absolute()
                    .top(px(1.))
                    .right(px(MENU_ROOM))
                    .opacity(0.)
                    .group_hover(hover.clone(), |action| action.opacity(1.))
                    .child(button),
            )
        })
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

enum Category {
    Pinned,
    Threads,
    Recent,
    Project(PathBuf),
}

impl Category {
    fn collapsed(&self, saved: &Saved) -> bool {
        match self {
            Self::Pinned => saved.pinned_collapsed,
            Self::Threads => saved.threads_collapsed,
            Self::Recent => saved.recent_collapsed,
            Self::Project(path) => saved.collapsed.contains(path),
        }
    }

    fn toggle(&self, saved: &mut Saved) {
        let collapsed = !self.collapsed(saved);
        match self {
            Self::Pinned => saved.pinned_collapsed = collapsed,
            Self::Threads => saved.threads_collapsed = collapsed,
            Self::Recent => saved.recent_collapsed = collapsed,
            Self::Project(path) => {
                if collapsed {
                    saved.collapsed.insert(path.clone());
                } else {
                    saved.collapsed.remove(path);
                }
            }
        }
    }
}

impl Coding {
    fn sidebar_groups(&self) -> impl Iterator<Item = (Category, Vec<usize>)> + '_ {
        let groups = self.groups();
        [
            (Category::Pinned, groups.pinned),
            (Category::Threads, groups.loose),
        ]
        .into_iter()
        .filter(|(_, threads)| !threads.is_empty())
        .chain(
            groups
                .projects
                .into_iter()
                .map(|group| (Category::Project(group.path.to_owned()), group.threads)),
        )
    }

    fn adjacent_sidebar_thread(&self, forward: bool) -> Option<usize> {
        let mut order = Vec::new();
        for (category, threads) in self.sidebar_groups() {
            if !category.collapsed(&self.projects.saved) {
                order.extend(threads);
            } else if threads.contains(&self.selected) {
                // The selected chat is represented by its collapsed header.
                order.push(self.selected);
            }
        }
        let current = order.iter().position(|&i| i == self.selected)?;
        let next = if forward {
            order[(current + 1) % order.len()]
        } else {
            order[current.checked_sub(1).unwrap_or(order.len() - 1)]
        };
        (next != self.selected).then_some(next)
    }
}

impl CastleApp {
    pub(in crate::ui) fn cycle_agent_thread(
        &mut self,
        action: &CycleAgentThread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Reserve chat shortcuts for a caret at the end of the draft.
        if let Some(thread) = self.coding.threads.get(self.coding.selected)
            && thread.draft.focus_handle(cx).is_focused(window)
        {
            let draft = thread.draft.read(cx);
            let end = draft.text().len();
            if draft.selected_range() != (end..end) {
                cx.propagate();
                return;
            }
        }
        let Some(next) = self.coding.adjacent_sidebar_thread(action.forward) else {
            cx.propagate();
            return;
        };
        self.select_thread(next, window, cx);
        self.coding
            .projects
            .reveal_selected
            .set(self.sidebar_visible());
    }

    pub(in crate::ui) fn code_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let mut list = column().gap_0();
        for (category, threads) in self.coding.sidebar_groups() {
            let collapsed = category.collapsed(&self.coding.projects.saved);
            list = list.child(self.category_header(category, threads.len(), &threads, cx));
            if !collapsed {
                for index in threads {
                    list = list.child(self.code_thread_row(index, cx));
                }
            }
        }
        list.child(self.code_recent(cx))
            .children(self.code_archived(cx))
    }

    fn category_header(
        &self,
        category: Category,
        count: usize,
        indices: &[usize],
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let coding = &self.coding;
        let collapsed = category.collapsed(&coding.projects.saved);
        let (title, id) = match &category {
            Category::Pinned => ("Pinned".into(), "code-pinned".to_string()),
            Category::Threads => ("Threads".into(), "code-threads".to_string()),
            Category::Recent => (
                format!(
                    "Recent in {}",
                    coding.current().folder_name().unwrap_or_default()
                ),
                "code-recent".to_string(),
            ),
            Category::Project(path) => (name(path), format!("code-project-{}", path.display())),
        };
        let selector = match &category {
            Category::Project(_) => format!("code-project-{title}"),
            _ => id.clone(),
        };
        // A hidden thread still has to be able to ask for attention.
        let (status, color) = indices
            .iter()
            .map(|&index| &coding.threads[index])
            .filter(|t| collapsed && (t.waiting() || t.busy() || t.unread))
            .min_by_key(|t| (!t.waiting(), !t.busy()))
            .map_or(("", MUTED), |t| t.status(cx));
        let contains_selected = indices.contains(&coding.selected);
        div()
            .id(SharedString::from(id))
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
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(TEXT_SECONDARY))
            .hover(|header| header.bg(rgb(HOVER)))
            .focus(|header| header.bg(rgb(LINE)))
            .when(collapsed && contains_selected, |header| {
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
            .on_click(cx.listener(move |app, _, window, cx| {
                category.toggle(&mut app.coding.projects.saved);
                app.save_code_projects();
                cx.notify();
                if contains_selected {
                    app.focus_regions.sidebar_selected.focus(window, cx);
                }
            }))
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
        let branch = coding
            .branch(thread)
            .or_else(|| coding.pinned(thread).then(|| thread.folder_name())?)
            .unwrap_or_default();
        let worktree = thread.place().is_some_and(Workspace::in_worktree);
        // Name the agent only when there is something to tell apart.
        let mixed = Agent::ALL.map(|a| coding.threads.iter().any(|t| t.agent == a)) == [true; 2];
        let detail = match (mixed, branch.is_empty()) {
            (false, _) => branch,
            (true, true) => thread.agent.name().into(),
            (true, false) => format!("{} · {branch}", thread.agent.name()),
        };
        let key = thread.key();
        let archive = (status == "Done" && thread.can_archive(cx)).then(|| {
            toolbar_button(SharedString::from(format!("code-thread-archive-{key}")))
                .debug_selector(move || format!("code-thread-archive-{index}"))
                .size(px(MENU_ROOM))
                .p_0()
                .tab_stop(false)
                .accessibility_label(format!("Archive thread {label}"))
                .tooltip("Archive thread")
                .child(
                    gpui::svg()
                        .path(gpui_kit::assets::IconName::Archive.path())
                        .size(px(14.))
                        .text_color(rgb(MUTED)),
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    app.archive_thread(key, cx);
                }))
                .into_any_element()
        });
        let action_width = if archive.is_some() {
            2. * MENU_ROOM
        } else {
            MENU_ROOM
        };
        let row = div()
            .id(("code-thread", index))
            .debug_selector(move || format!("code-thread-{index}"))
            .role(Role::Button)
            .aria_label(format!(
                "{label} {detail} {}{status}",
                if worktree { "worktree " } else { "" }
            ))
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
                    .pr(px(action_width - 8.))
                    .truncate()
                    .text_sm()
                    .child(label.clone()),
            )
            .when(!detail.is_empty() || worktree || !status.is_empty(), |r| {
                let place = row()
                    .gap_1()
                    .flex_1()
                    .child(caption(detail).truncate().min_w_0())
                    .when(worktree, |place| {
                        let selector = format!("code-thread-worktree-{index}");
                        place.child(caption("·")).child(worktree_mark(selector))
                    });
                r.child(
                    row()
                        .mt_1()
                        .child(place)
                        .child(caption(status).text_color(rgb(color))),
                )
            })
            .on_click(cx.listener(move |app, _, window, cx| {
                if index < app.coding.threads.len() {
                    app.select_thread(index, window, cx);
                }
            }));
        let app = cx.weak_entity();
        let reveal = index == coding.selected && coding.projects.reveal_selected.take();
        with_menu(
            Self::tab_drag_source(row, Document::AgentChat(key), label.clone(), cx),
            reveal.then(|| self.focus_regions.sidebar_scroll.clone()),
            format!("code-thread-menu-{key}"),
            format!("code-thread-menu-{index}"),
            &label,
            archive,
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
                match thread.place().filter(|place| place.in_worktree()) {
                    Some(place) => menu.separator().item(remove_item(&app, place.checkout())),
                    None => menu,
                }
            },
        )
    }

    /// Threads hidden from the groups above. A click brings one back.
    fn code_archived(&self, cx: &mut Context<Self>) -> Option<Div> {
        let coding = &self.coding;
        let threads: Vec<_> = Agent::ALL
            .into_iter()
            .flat_map(|agent| {
                let archived = &coding.backend(agent).preferences.archived;
                archived.iter().map(move |saved| (agent, saved))
            })
            .collect();
        if threads.is_empty() {
            return None;
        }
        let open = coding.projects.show_archived;
        let title = format!("Archived ({})", threads.len());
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
        for (index, (agent, saved)) in threads.into_iter().enumerate() {
            let id = saved.id.clone();
            view = view.child(
                self.sidebar_row(
                    SharedString::from(format!("code-archived-{id}")),
                    Some(icon("undo", 14, MUTED).into_any_element()),
                    saved.title.clone(),
                    false,
                )
                .aria_label(format!("Restore {}", saved.title))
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
                list = list.child(self.category_header(Category::Recent, rows.len(), &[], cx));
                if coding.projects.saved.recent_collapsed {
                    return list;
                }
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
