//! The list of agents beside the page. Each project is one group, whichever
//! worktrees its agents work in.
use super::projects::{Saved, name};
use super::view::{row, worktree_mark};
use super::*;
use crate::{
    theme::*,
    ui::{
        actions::CycleAgentThread,
        brick::{FADED_INK, INK, Place, SOFT_INK, mark},
        controls::{button, toolbar_button, words},
        icons::{glyph, icon, motion::disclosure},
    },
};
use gpui::{
    Anchor, AnyElement, Div, FontWeight, HighlightStyle, Role, SharedString, Stateful, StyledText,
    div, rgb,
};
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu};
use std::path::Path;

/// Width of each hover action at the end of a row.
const MENU_ROOM: f32 = 26.;

/// Adds the same menu to a right click and to a button shown on hover. Folders
/// can share a name, so `id` has to come from something unique.
fn with_menu(
    row: Stateful<Div>,
    reveal: Option<ScrollHandle>,
    id: impl Into<SharedString>,
    selector: String,
    (label, color): (&str, u32),
    archive: Option<AnyElement>,
    build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + Clone + 'static,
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
                    .top(px(5.))
                    .right(px(MENU_ROOM + 5.))
                    .opacity(0.)
                    .group_hover(hover.clone(), |action| action.opacity(1.))
                    .child(button),
            )
        })
        .child(
            div().absolute().top(px(5.)).right(px(5.)).child(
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
                            .child(icon("more", 14, color)),
                    )
                    .dropdown_menu_with_anchor(Anchor::TopRight, build),
            ),
        )
        .context_menu(context)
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

    pub(in crate::ui) fn code_sidebar_actions(&self, cx: &Context<Self>) -> Div {
        let coding = &self.coding;
        let thread = coding.current();
        let searching = thread.panel == Panel::Find;
        let searches = coding.ready() && thread.folder.is_some() && !thread.blocked();
        let line = |id: &'static str, shape, label: &'static str, selected, enabled: bool| {
            let mark = glyph(shape, 14., MUTED).into_any_element();
            self.sidebar_row(id, Some(mark), label, selected)
                .debug_selector(move || id.into())
                .when(!enabled, |row| row.opacity(0.4).cursor_default())
        };
        let new = line("code-new", "plus", "New thread", false, coding.open());
        let new = self.first_sidebar_row(new, true, false);
        div()
            .px_2()
            .pt_2()
            .pb_1()
            .child(new.when(coding.open(), |row| {
                row.on_click(cx.listener(|app, _, window, cx| app.new_thread(window, cx)))
            }))
            .child(
                line("code-search", "search", "Search", searching, searches)
                    .aria_label("Search threads and messages")
                    .when(searches, |row| {
                        row.on_click(cx.listener(|app, _, window, cx| {
                            app.close_sidebar_overlay(cx);
                            app.search_code(window, cx);
                        }))
                    }),
            )
    }

    pub(in crate::ui) fn code_sidebar(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div().flex().flex_col();
        for (category, threads) in self.coding.sidebar_groups() {
            let collapsed = category.collapsed(&self.coding.projects.saved);
            let files = match &category {
                Category::Project(path) => self.project_files(path, cx),
                _ => None,
            };
            list = list
                .child(self.category_header(category, threads.len(), &threads, cx))
                .children(files);
            if !collapsed {
                let branches: HashSet<_> = threads
                    .iter()
                    .map(|&index| self.coding.branch(&self.coding.threads[index]))
                    .collect();
                for index in threads {
                    list = list.child(self.code_thread_row(index, branches.len() > 1, cx));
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
        let (status, tone) = indices
            .iter()
            .map(|&index| &coding.threads[index])
            .filter(|t| collapsed && (t.waiting() || t.busy() || t.unread))
            .min_by_key(|t| (!t.waiting(), !t.busy()))
            .map_or(("", StatusTone::Neutral), |t| t.status(cx));
        let contains_selected = indices.contains(&coding.selected);
        let group = SharedString::from(format!("{id}-group"));
        let end = if status.is_empty() {
            // How many there are only matters while they are out of sight.
            div().children(collapsed.then(|| count.to_string()))
        } else {
            div()
                .debug_selector(|| "code-project-status".into())
                .text_color(rgb(tone.ink(false)))
                .child(status)
        };
        div()
            .id(SharedString::from(id))
            .group(group.clone())
            .debug_selector(move || selector.clone())
            .role(Role::Button)
            .aria_label(format!("{title} {count} {status}"))
            .aria_expanded(!collapsed)
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(6.))
            .min_h(px(28.))
            .mt_3()
            .px(px(10.))
            .rounded(px(7.))
            .cursor_pointer()
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(MUTED))
            .hover(|header| header.text_color(rgb(QUIET)))
            .focus_visible(|header| header.bg(rgb(LINE)).text_color(rgb(TEXT)))
            .when(collapsed && contains_selected, |header| {
                header
                    .text_color(rgb(TEXT))
                    .track_focus(&self.focus_regions.sidebar_selected)
                    .anchor_scroll(Some(self.focus_regions.sidebar_selected_anchor.clone()))
            })
            .map(|header| {
                let Category::Project(_) = &category else {
                    return header.child(div().min_w_0().truncate().child(title));
                };
                let index = if contains_selected {
                    coding.selected
                } else {
                    indices[0]
                };
                let thread = &coding.threads[index];
                let key = thread.key();
                let open = coding
                    .projects
                    .files
                    .as_ref()
                    .is_some_and(|b| b.matches(thread));
                header.child(
                    toolbar_button(("browse-project", key))
                        .debug_selector({
                            let title = title.clone();
                            move || format!("browse-project-{title}")
                        })
                        .accessibility_label(format!("Browse files in {title}"))
                        .aria_expanded(open)
                        .min_w_0()
                        .px_0()
                        .h(self.metrics().sidebar_row)
                        .child(icon("folder", 13, if open { TEXT } else { MUTED }))
                        .child(div().min_w_0().truncate().child(title))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            cx.stop_propagation();
                            app.toggle_project_files(key, window, cx);
                        })),
                )
            })
            .child(
                div()
                    .flex_none()
                    .when(!collapsed, |arrow| {
                        arrow
                            .opacity(0.)
                            .group_hover(group, |arrow| arrow.opacity(1.))
                    })
                    .child(disclosure(!collapsed, 12, MUTED)),
            )
            .child(div().flex_1())
            .child(end.flex_none().figures().font_weight(FontWeight::NORMAL))
            .on_click(cx.listener(move |app, _, window, cx| {
                category.toggle(&mut app.coding.projects.saved);
                app.save_code_projects();
                cx.notify();
                if contains_selected {
                    app.focus_regions.sidebar_selected.focus(window, cx);
                }
            }))
    }

    /// `branches` says whether the threads around this one are on different ones.
    fn code_thread_row(&self, index: usize, branches: bool, cx: &mut Context<Self>) -> AnyElement {
        let coding = &self.coding;
        let thread = &coding.threads[index];
        let checkout = thread.checkout().map(Path::to_owned);
        let removing = checkout
            .as_ref()
            .is_some_and(|path| coding.projects.removing.contains(path));
        let (status, tone) = if removing {
            ("Removing…", StatusTone::Progress)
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
        let going = if removing {
            Some("Removing the worktree".to_owned())
        } else {
            thread.going_on(cx)
        };
        let status_len = going.as_ref().map_or(0, String::len);
        let detail = [
            going,
            mixed.then(|| thread.agent.name().to_owned()),
            (branches && !branch.is_empty()).then(|| branch.clone()),
        ];
        let detail = detail.into_iter().flatten().collect::<Vec<_>>().join(", ");
        let selected = index == coding.selected;
        let place = Place::Row(("code-thread", index).into());
        let on_white = selected && self.brick.is_on(&place);
        let (title, faint) = match (on_white, selected) {
            (true, _) => (INK, FADED_INK),
            (_, true) => (TEXT, MUTED),
            _ => (QUIET, MUTED),
        };
        let key = thread.key();
        let archive = (status == "Done" && thread.can_archive(cx)).then(|| {
            self.code_archive_button(
                SharedString::from(format!("code-thread-archive-{key}")),
                key,
                if on_white { SOFT_INK } else { MUTED },
                cx,
            )
            .size(px(MENU_ROOM))
            .rounded(px(5.))
            .debug_selector(move || format!("code-thread-archive-{index}"))
            .tab_stop(false)
            .accessibility_label(format!("Archive thread {label}"))
            .into_any_element()
        });
        let action_width = if archive.is_some() {
            2. * MENU_ROOM
        } else {
            MENU_ROOM
        } - 8.;
        let running = thread.busy() && !thread.waiting();
        let attention = running || thread.waiting() || thread.unread;
        let color = tone.ink(on_white);
        let row = div()
            .id(("code-thread", index))
            .debug_selector(move || format!("code-thread-{index}"))
            .role(Role::Button)
            .aria_label(format!(
                "{label} {detail} {}{status}",
                if worktree { "worktree " } else { "" }
            ))
            .relative()
            .tab_index(0)
            .cursor_pointer()
            .rounded(px(7.))
            .px(px(10.))
            .pt(px(8.))
            .pb(px(9.))
            .when(!selected, |row| row.hover(|row| row.bg(rgb(ROW_POINTED))))
            .when(!on_white, |row| row.focus_visible(|row| row.bg(rgb(LINE))))
            .when(selected, |row| {
                row.child(self.brick.row(place))
                    .track_focus(&self.focus_regions.sidebar_selected)
                    .anchor_scroll(Some(self.focus_regions.sidebar_selected_anchor.clone()))
            })
            .child(
                words(label.clone())
                    .pr(px(action_width))
                    .line_clamp(2)
                    .text_ellipsis()
                    .text_color(rgb(title)),
            )
            .when(!detail.is_empty() || worktree || attention, |thread| {
                // Only the status is colored. Agent and branch stay quiet, even
                // when the entire line has to truncate together.
                let highlight = (status_len > 0)
                    .then(|| (0..status_len, HighlightStyle::color(rgb(color).into())));
                let words = div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .figures()
                    .child(StyledText::new(detail).with_highlights(highlight));
                let worktree = worktree.then(|| {
                    worktree_mark(format!("code-thread-worktree-{index}"))
                        .text_size(px(12.5))
                        .text_color(rgb(faint))
                });
                thread.child(
                    row()
                        .min_h(px(18.))
                        .text_size(px(12.5))
                        .line_height(px(18.))
                        .text_color(rgb(faint))
                        .child(words)
                        .children(worktree)
                        .children(attention.then(|| mark(running, color))),
                )
            })
            .on_click(cx.listener(move |app, _, window, cx| {
                if index < app.coding.threads.len() {
                    app.select_thread(index, window, cx);
                }
            }));
        let reveal = index == coding.selected && coding.projects.reveal_selected.take();
        with_menu(
            Self::tab_drag_source(row, Document::AgentChat(key), label.clone(), cx),
            reveal.then(|| self.focus_regions.sidebar_scroll.clone()),
            format!("code-thread-menu-{key}"),
            format!("code-thread-menu-{index}"),
            (&label, if on_white { SOFT_INK } else { MUTED }),
            archive,
            thread_menu::build(cx.weak_entity(), key),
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
        let mut view = div().flex().flex_col().child(header);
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
        let mut list = div().flex().flex_col();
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
            list = list.child(
                button("code-recent-more", "Load older threads")
                    .text_color(rgb(MUTED))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.coding.backend_mut(agent).cursors.remove(folder.path());
                        let action = Action::More {
                            folder: folder.clone(),
                            cursor: cursor.clone(),
                        };
                        app.coding.send_to(agent, action);
                        cx.notify();
                    })),
            );
        }
        list
    }
}
