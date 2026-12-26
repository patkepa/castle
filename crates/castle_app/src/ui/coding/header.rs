//! The bar above a conversation: its project, name, changes and one menu for
//! everything else.
use super::view::{caption, row, thread_item, worktree_mark};
use super::*;
use crate::{
    theme::*,
    ui::{
        controls::{icon_button, toolbar_button},
        icons::icon,
    },
};
use gpui::{Div, FontWeight, SharedString, div, rgb};
use gpui_kit::component::{
    Disableable, Selectable,
    input::{Enter, Input, InputState},
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    tooltip::Tooltip,
};

impl Thread {
    fn can_change(&self) -> bool {
        self.id.is_some() && !self.busy() && !self.repo.action
    }

    fn blocked(&self) -> bool {
        self.waiting() || matches!(self.activity, Activity::Resuming | Activity::Archiving)
    }
}

impl CastleApp {
    pub(in crate::ui) fn toggle_agent_changes(
        &mut self,
        _: &crate::ui::actions::ToggleAgentChanges,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let thread = self.coding.current();
        if self.coding.ready() && thread.folder.is_some() && !thread.blocked() {
            self.set_code_panel(Panel::Changes, window, cx);
            // Keep the next bracket out of the draft so it can toggle Changes again.
            window.focus(&self.coding.current().page_focus, cx);
        }
    }

    pub(super) fn code_header(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let coding = &self.coding;
        let thread = coding.current();
        let width = self.page_width(window);
        let compact = width < 580.;
        let open = coding.open();
        let usable = coding.ready() && !thread.blocked();
        let mut header = row()
            .w_full()
            .h(px(46.))
            .px_3()
            .flex_none()
            .border_b_1()
            .border_color(rgb(LINE_SOFT))
            .when(!compact, |bar| {
                bar.child(self.render_route_history_buttons(cx))
            });
        // The composer has its own menu until the project is settled.
        if let Some(folder) = thread.folder.as_ref().filter(|_| !thread.unsent()) {
            header = header.child(
                toolbar_button("code-project")
                    .debug_selector(|| "code-project".into())
                    .accessibility_label("Switch project")
                    .tooltip(folder.path().display().to_string())
                    .selected(thread.panel == Panel::Projects)
                    .disabled(!usable || self.chooser_open)
                    .child(icon("folder-open", 15, MUTED))
                    .child(
                        div()
                            .max_w(px(if compact { 72. } else { 180. }))
                            .truncate()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .child(thread.folder_name().unwrap_or_default()),
                    )
                    .child(icon("chevron-down", 12, MUTED))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_code_panel(Panel::Projects, window, cx)
                    })),
            );
        }
        header = header.child(self.code_thread_name(thread, cx));
        if open && thread.folder.is_some() {
            if width >= 760.
                && let Some(branch) = coding.branch(thread)
                && let Some(place) = thread.place()
            {
                let path = SharedString::from(place.checkout().display().to_string());
                header = header.child(
                    row()
                        .id("code-branch")
                        .gap_1()
                        .flex_none()
                        .tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
                        .child(caption(branch).truncate().max_w(px(130.)))
                        .when(place.in_worktree(), |row| {
                            let mark = worktree_mark("code-worktree".into());
                            row.child(caption("·")).child(mark)
                        }),
                );
            }
            let count = thread.repo.status.as_ref().map_or(0, |s| s.changes.len());
            header = header.child(
                toolbar_button("code-changes")
                    .debug_selector(|| "code-changes".into())
                    .disabled(!usable)
                    .selected(thread.panel == Panel::Changes)
                    .when(thread.panel == Panel::Changes, |b| b.bg(rgb(ACTIVE)))
                    .accessibility_label(match count {
                        0 => "Changes".to_owned(),
                        1 => "Changes, 1 file".to_owned(),
                        _ => format!("Changes, {count} files"),
                    })
                    .child("Changes")
                    .when(count > 0, |button| {
                        button.child(caption(count.to_string()).text_color(rgb(ACCENT_HOVER)))
                    })
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.set_code_panel(Panel::Changes, window, cx)
                    })),
            );
        }
        let closable = !thread.turns.is_empty() || coding.threads.len() > 1;
        let header = header
            .id("code-header")
            .debug_selector(|| "code-header".into());
        header
            .when(thread.renaming.is_none(), |bar| {
                self.document_drag_source(bar, cx)
            })
            .when(open || closable, |bar| {
                bar.child(self.code_menu(thread, closable, cx))
            })
            .when(open, |bar| {
                bar.child(
                    icon_button("code-new", "plus", "New thread", false)
                        .on_click(cx.listener(|this, _, window, cx| this.new_thread(window, cx))),
                )
            })
    }

    /// The thread's title. Clicking it is the way to change it.
    fn code_thread_name(&self, thread: &Thread, cx: &mut Context<Self>) -> Div {
        let place = div().flex_1().min_w_0().flex().items_center();
        if let Some(input) = &thread.renaming {
            return place.child(
                div()
                    .debug_selector(|| "code-title-field".into())
                    .key_context("CastleTextInput")
                    .w_full()
                    .max_w(px(420.))
                    .on_action(cx.listener(|app, _: &Enter, window, cx| {
                        cx.stop_propagation();
                        app.finish_code_rename(true, window, cx);
                    }))
                    .on_mouse_down_out(cx.listener(|app, _, window, cx| {
                        app.finish_code_rename(true, window, cx);
                    }))
                    .child(
                        Input::new(input)
                            .id("code-title-input")
                            .aria_label("Thread title")
                            .h(px(28.))
                            .text_sm(),
                    ),
            );
        }
        let title = thread.title();
        let name = div()
            .min_w_0()
            .truncate()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(TEXT))
            .child(title.clone());
        if !thread.can_change() {
            return place.child(name.px_2());
        }
        place.child(
            toolbar_button("code-title")
                .debug_selector(|| "code-title".into())
                .min_w_0()
                .accessibility_label(format!("Rename {title}"))
                .tooltip("Rename thread")
                .child(name)
                .on_click(cx.listener(|app, _, window, cx| app.begin_code_rename(window, cx))),
        )
    }

    fn begin_code_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let thread = self.coding.current_mut();
        if !thread.can_change() || thread.renaming.is_some() {
            return;
        }
        let title = thread.title();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Thread title")
                .default_value(title)
        });
        input.update(cx, |input, cx| input.select_all(window, cx));
        window.focus(&input.focus_handle(cx), cx);
        thread.renaming = Some(input);
        cx.notify();
    }

    /// Whether a title was being changed.
    pub(super) fn finish_code_rename(
        &mut self,
        save: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(thread) = self.coding.threads.get_mut(self.coding.selected) else {
            return false;
        };
        let Some(input) = thread.renaming.take() else {
            return false;
        };
        // A press elsewhere is about to move the focus itself.
        if input.focus_handle(cx).is_focused(window) {
            window.focus(&thread.draft.focus_handle(cx), cx);
        }
        let name = input.read(cx).value().trim().to_owned();
        if save && thread.can_change() && !name.is_empty() && name != thread.title() {
            let key = thread.key();
            self.coding.send(Action::Rename { key, name });
        }
        cx.notify();
        true
    }

    fn pin_code_thread(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.coding.current().id.clone() {
            let pins = &mut self.coding.active_mut().preferences.pins;
            if !pins.remove(&id) {
                pins.insert(id);
            }
            self.coding.dirty = true;
            cx.notify();
        }
    }

    fn code_menu(
        &self,
        thread: &Thread,
        closable: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        let key = thread.key();
        let shown = matches!(thread.panel, Panel::Settings | Panel::Find);
        icon_button("code-menu", "more", "Thread menu", shown).dropdown_menu_with_anchor(
            gpui::Anchor::TopRight,
            move |menu, window, cx| {
                let Some(view) = app.upgrade() else {
                    return menu;
                };
                let view = view.read(cx);
                let coding = &view.coding;
                let t = coding.current();
                let open = coding.open();
                let usable = coding.ready() && !t.blocked();
                let change = t.can_change();
                let archive = t.can_archive(cx);
                let close = closable && !t.busy() && !t.has_draft(cx) && !t.repo.action;
                let pin = if coding.pinned(t) { "Unpin" } else { "Pin" };
                let sent = t.id.is_some();
                let folder = t.folder.is_some();
                let worktree = t
                    .repo
                    .status
                    .as_ref()
                    .filter(|s| !s.head.is_empty())
                    .map(|s| (s.branches.clone(), !t.repo.action));

                let mut menu = menu.min_w(px(200.));
                if open && sent {
                    menu = menu
                        .item(
                            thread_item(&app, key, "Rename…", CastleApp::begin_code_rename)
                                .disabled(!change),
                        )
                        .item(thread_item(&app, key, pin, |app, _, cx| {
                            app.pin_code_thread(cx)
                        }))
                        .item(
                            thread_item(&app, key, "Fork", |app, window, cx| {
                                app.fork_code(None, window, cx)
                            })
                            .disabled(!change),
                        )
                        .item(
                            thread_item(&app, key, "Compact", |app, _, cx| app.compact_code(cx))
                                .disabled(!change),
                        )
                        .item(
                            thread_item(&app, key, "Archive thread", move |app, _, cx| {
                                app.archive_thread(key, cx)
                            })
                            .disabled(!archive),
                        );
                }
                if closable {
                    // A thread can close while its agent is signed out.
                    let app = app.clone();
                    menu = menu.item(
                        PopupMenuItem::new("Close thread")
                            .disabled(!close)
                            .on_click(move |_, window, cx| {
                                let _ = app.update(cx, |app, cx| {
                                    if app.coding.current().key() == key {
                                        app.close_thread(window, cx);
                                    }
                                });
                            }),
                    );
                }
                if !open {
                    return menu;
                }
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
                    ("Search threads…", Panel::Find, folder),
                    ("Projects…", Panel::Projects, folder),
                    ("Agent settings…", Panel::Settings, true),
                ] {
                    if shown {
                        menu = menu.item(
                            thread_item(&app, key, label, move |app, window, cx| {
                                // Choosing what is already open leaves it open.
                                if app.coding.current().panel != panel {
                                    app.set_code_panel(panel, window, cx);
                                }
                            })
                            .disabled(!usable),
                        );
                    }
                }
                menu
            },
        )
    }
}

/// Committed files go into the new checkout. Local edits stay in this one.
fn worktree_menu(
    menu: PopupMenu,
    app: &gpui::WeakEntity<CastleApp>,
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
