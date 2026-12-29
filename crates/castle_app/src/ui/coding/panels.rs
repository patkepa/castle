use super::*;
use super::{
    composer::{FIELD_INSET, tool},
    settings::section,
    view::{caption, column, row},
};
use crate::{
    theme::*,
    ui::{
        brick,
        controls::{button, panel_button, primary_action, toolbar_button},
        panel::PANEL_INSET,
    },
};
use gpui::{Div, ElementId, SharedString, div, relative, rgb};
use gpui_kit::component::{Disableable, button::Button, input::Textarea};

/// A row of a panel that opens something. Its words line up with the others.
fn line(id: impl Into<ElementId>) -> Button {
    toolbar_button(id)
        .h(px(32.))
        .px(px(8.))
        .mx(px(-8.))
        .rounded(px(7.))
}

/// Words that fill a row and end where it does.
fn filling(text: impl Into<SharedString>) -> Div {
    div()
        .w_full()
        .min_w_0()
        .truncate()
        .text_size(px(UI_SIZE))
        .text_color(rgb(QUIET))
        .child(text.into())
}

/// A thread and, at the end of its row, something about it.
fn thread_line(title: impl Into<SharedString>, about: impl Into<SharedString>) -> Div {
    row().w_full().child(filling(title).flex_1()).child(
        caption(about.into())
            .flex_none()
            .max_w(relative(0.4))
            .truncate(),
    )
}

impl CastleApp {
    /// What takes the place of the conversation, or lies beside it.
    pub(super) fn code_panel(
        &self,
        t: &Thread,
        beside: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let title = match t.panel {
            Panel::Changes => "Changes",
            Panel::Settings => "Agent settings",
            Panel::Projects => "Projects",
            Panel::Find => "Search threads and messages",
            Panel::None => return column(),
        };
        let view = column()
            .debug_selector(|| "code-panel".into())
            .flex_1()
            .min_h_0()
            .gap(px(14.));
        let title = row()
            .flex_none()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(HEAD_FONT)
                    .text_size(px(20.))
                    .line_height(px(29.))
                    .child(title),
            )
            .when(t.panel == Panel::Changes, |r| {
                r.children(self.code_changes_fold(t, cx))
            })
            .when(t.panel == Panel::Settings && t.busy(), |r| {
                r.child(self.code_stop(t, cx))
            })
            .child(
                panel_button("code-panel-close", "small-cross", "Close panel", cx)
                    .mr(px(-6.))
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.set_code_panel(Panel::None, window, cx)
                    })),
            );
        if t.panel == Panel::Changes {
            let about = column()
                .gap(px(10.))
                .child(title)
                .children(self.code_changes_about(t, cx));
            // A diff scrolls by itself.
            let changes = self.code_changes(t, beside, cx);
            return if beside {
                let stone = self.brick.slab_of(self.brick.stone(None).back());
                view.gap(px(brick::GAP))
                    .child(
                        stone
                            .flex_none()
                            .px(px(PANEL_INSET))
                            .pt(px(18.))
                            .pb(px(18.))
                            .child(about),
                    )
                    .child(changes)
            } else {
                view.child(about.flex_none()).child(changes)
            };
        }
        let mut view = view.child(title);
        if t.panel == Panel::Find {
            let field = Textarea::new(&t.field)
                .aria_label("Search messages and threads")
                .accessibility_id("code-field")
                .appearance(false)
                .bordered(false)
                .w_full()
                .p_0()
                .text_size(px(14.))
                .line_height(px(22.));
            let cursor = self.brick.cursor(&t.field, 19., window, cx);
            view = view.child(
                div()
                    .flex_none()
                    .px(px(14. - FIELD_INSET))
                    .py(px(4.))
                    .rounded(px(5.))
                    .bg(rgb(FIELD))
                    .child(div().relative().w_full().child(field).children(cursor)),
            );
        }
        let contents = match t.panel {
            Panel::Settings => self.code_settings(t, cx),
            Panel::Projects => self.code_projects(cx),
            Panel::Find => self.code_find(t, cx),
            Panel::Changes | Panel::None => unreachable!(),
        };
        view.child(
            div()
                .id(("code-panel", t.panel as usize))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(contents.pb(px(24.))),
        )
    }

    pub(super) fn code_shortcuts(&self) -> Div {
        let mut keys = section("Shortcuts");
        for (action, shortcut) in [
            ("New thread", "⌘⇧N"),
            ("Next thread in sidebar", "⇧↓ or ⇧→"),
            ("Search threads and messages", "⌘F"),
            ("Steer a running turn", "⌘Return"),
            ("Stop a turn", "⌘."),
            ("Attach files or Castle items", "@"),
            ("Agent skills", "$"),
            ("Complete a command or value", "Tab"),
            ("Change thread settings", "/model   /effort   /permissions"),
            ("Review a branch or commit changes", "/review   /commit"),
            (
                "Changes, settings and compaction",
                "/diff   /settings   /compact",
            ),
        ] {
            keys = keys.child(
                row()
                    .flex_wrap()
                    .justify_between()
                    .child(caption(action).text_color(rgb(QUIET)))
                    .child(caption(shortcut)),
            );
        }
        keys
    }

    fn other_code_threads(&self, cx: &Context<Self>) -> Div {
        let coding = &self.coding;
        let mut threads: Vec<_> = coding
            .threads
            .iter()
            .enumerate()
            .rev()
            .filter(|(i, _)| *i != coding.selected)
            .collect();
        threads.sort_by_key(|(_, t)| (!t.waiting(), !t.unread, !t.busy()));
        let mut view = section("Other open threads");
        for (i, t) in threads {
            let (status, tone) = t.status(cx);
            let folder = t.folder_name().unwrap_or_default();
            let title = t.list_title(cx);
            view = view.child(
                line(("code-active", i))
                    .debug_selector(move || format!("code-active-{i}"))
                    .accessibility_label(format!("{title}, {folder} {status}"))
                    .child(thread_line(title, folder).when(!status.is_empty(), |line| {
                        line.child(caption(status).flex_none().text_color(rgb(tone.ink(false))))
                    }))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.select_thread(i, window, cx);
                    })),
            );
        }
        view
    }

    pub(super) fn code_projects(&self, cx: &mut Context<Self>) -> Div {
        let drafts: Vec<_> = Agent::ALL
            .into_iter()
            .flat_map(|agent| {
                let drafts = &self.coding.backend(agent).preferences.drafts;
                drafts.iter().enumerate().map(move |(i, d)| (agent, i, d))
            })
            .collect();
        let mut view = column();
        if let Some(folder) = &self.coding.current().folder {
            view = view
                .child(caption(folder.path().display().to_string()))
                .child(
                    row().child(
                        primary_action("code-open-other", "Choose another project…", cx)
                            .disabled(self.chooser_open)
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.choose_code_folder(window, cx);
                            })),
                    ),
                );
        }
        if self.coding.threads.len() > 1 {
            view = view.child(self.other_code_threads(cx));
        }
        if !drafts.is_empty() {
            view = view.child(section("Drafts to review before sending"));
        }
        for (row_index, (agent, i, draft)) in drafts.into_iter().enumerate() {
            let path = draft.path.clone();
            let title = format!(
                "{} · {}",
                path.as_deref()
                    .and_then(|p| p.file_name())
                    .unwrap_or_default()
                    .to_string_lossy(),
                draft.message.prompt.lines().next().unwrap_or("Attachment")
            );
            view = view.child(
                row()
                    .child(
                        line(("code-load-draft", row_index))
                            .min_w_0()
                            .flex_1()
                            .child(filling(title))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                if let Some(path) = &path {
                                    let draft = Some((agent, i));
                                    app.open_code_project(path.clone(), draft, window, cx);
                                } else if let Some(draft) = app.coding.take_draft(agent, i) {
                                    app.new_thread(window, cx);
                                    app.choose_agent(agent, window, cx);
                                    app.coding.current_mut().restore_message(
                                        draft.message,
                                        window,
                                        cx,
                                    );
                                    app.coding.dirty = true;
                                }
                            })),
                    )
                    .child(
                        toolbar_button(("code-forget-draft", row_index))
                            .label("Discard")
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if app.coding.take_draft(agent, i).is_some() {
                                    app.coding.dirty = true;
                                    cx.notify();
                                }
                            })),
                    ),
            );
        }
        let projects = self.coding.projects();
        if !projects.is_empty() {
            view = view.child(section("Recent projects"));
        }
        for (i, path) in projects.into_iter().enumerate() {
            let folder = path.clone();
            let favorite = self.coding.favorite_project(&path);
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned();
            view = view.child(
                row()
                    .child(
                        line(("code-load-project", i))
                            .min_w_0()
                            .flex_1()
                            .tooltip(path.display().to_string())
                            .child(
                                row()
                                    .w_full()
                                    .child(div().flex_none().text_color(rgb(QUIET)).child(name))
                                    .child(
                                        caption(path.display().to_string())
                                            .min_w_0()
                                            .flex_1()
                                            .truncate(),
                                    ),
                            )
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.open_code_project(folder.clone(), None, window, cx)
                            })),
                    )
                    .child(
                        toolbar_button(("code-pin-project", i))
                            .label(if favorite { "Unpin" } else { "Pin" })
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.coding.toggle_favorite(&path);
                                cx.notify();
                            })),
                    ),
            );
        }
        self.code_default_folder_projects(view, cx)
    }

    /// The default folder's projects that aren't among the recent ones.
    fn code_default_folder_projects(&self, view: Div, cx: &mut Context<Self>) -> Div {
        let projects = &self.coding.projects;
        let Some(folder) = &projects.saved.folder else {
            return view.child(
                row().child(
                    button("code-set-default-folder", "Set default folder…")
                        .disabled(self.chooser_open)
                        .on_click(cx.listener(|app, _, _, cx| app.choose_default_folder(cx))),
                ),
            );
        };
        let others = self.coding.unused_projects();
        if others.is_empty() {
            return view;
        }
        view.child(section(format!("In {}", super::projects::name(folder))))
            .children(others.into_iter().enumerate().map(|(i, path)| {
                let target = path.clone();
                line(("code-default-folder-project", i))
                    .debug_selector(move || format!("code-default-folder-project-{i}"))
                    .tooltip(path.display().to_string())
                    .child(filling(super::projects::name(path)))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.open_code_project(target.clone(), None, window, cx);
                    }))
            }))
    }

    fn code_find(&self, t: &Thread, cx: &mut Context<Self>) -> Div {
        let query = t.field.read(cx).value().trim().to_lowercase();
        let mut list = column().gap(px(2.)).child(section("Threads"));
        let mut matches = 0;
        for (i, thread) in self.coding.threads.iter().enumerate() {
            let folder = thread.folder_name().unwrap_or_default();
            let title = thread.list_title(cx);
            if format!("{folder} {title}").to_lowercase().contains(&query) {
                matches += 1;
                list = list.child(
                    line(("code-match", i))
                        .child(thread_line(title, folder))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.coding.current_mut().panel = Panel::None;
                            app.select_thread(i, window, cx);
                        })),
                );
            }
        }
        if let Some(folder) = &t.folder {
            for (i, (agent, r)) in self.coding.recent_threads(folder).into_iter().enumerate() {
                if !r.title.to_lowercase().contains(&query) {
                    continue;
                }
                matches += 1;
                let id = r.id.clone();
                list = list.child(
                    line(("code-match-recent", i))
                        .child(filling(r.title.clone()))
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.resume_thread(agent, &id, window, cx)
                        })),
                );
            }
        }
        if matches == 0 {
            list = list.child(caption("No matching threads."));
        }
        if !query.is_empty() {
            matches = 0;
            list = list.child(section("In this conversation"));
            for (i, turn) in t.turns.iter().enumerate() {
                let items = turn.items.iter().enumerate().map(|(i, item)| {
                    let text = match &item.content {
                        Content::User(text) | Content::Progress(text) | Content::Message(text) => {
                            text
                        }
                        Content::Activity { detail, .. } | Content::Inspection { detail, .. } => {
                            detail
                        }
                    };
                    (Some(i), text)
                });
                if let Some((item, line)) = std::iter::once((None, &turn.prompt))
                    .chain(items)
                    .flat_map(|(item, text)| text.lines().map(move |line| (item, line)))
                    .find(|(_, line)| line.to_lowercase().contains(&query))
                {
                    matches += 1;
                    list = list.child(
                        self::line(("code-hit", i))
                            .debug_selector(move || format!("code-hit-{i}"))
                            .child(filling(line.trim().to_owned()))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                let t = app.coding.current_mut();
                                t.panel = Panel::None;
                                if let Some(item) = item {
                                    t.unfold(i, item);
                                }
                                t.transcript.reveal_turn(i);
                                cx.notify();
                            })),
                    );
                }
            }
            if matches == 0 {
                list = list.child(caption("No matches in loaded messages."));
            }
        }
        list
    }

    /// What goes with the message, above its text.
    pub(super) fn code_extras(&self, t: &Thread, cx: &mut Context<Self>) -> Vec<Div> {
        let mut views = self.code_attachments(t, cx);
        if t.steering.is_some() {
            views.push(caption("Sending correction…"));
        }
        if let Some(msg) = t.queue.front() {
            if t.queue_paused && !t.busy() {
                views.push(
                    row().child(
                        tool("code-restart-queue")
                            .debug_selector(|| "code-restart-queue".into())
                            .ml(px(-8.))
                            .label("Queue paused. Send next")
                            .on_click(cx.listener(|app, _, _, cx| {
                                let t = app.coding.current_mut();
                                t.queue_paused = false;
                                t.dispatch = true;
                                cx.notify();
                            })),
                    ),
                );
            }
            let next = match t.queue.len() {
                1 => format!("Next: {}", msg.prompt),
                more => format!("Next of {more}: {}", msg.prompt),
            };
            views.push(
                row()
                    .child(caption(next).truncate().min_w_0().flex_1())
                    .child(
                        tool("code-restore-queued")
                            .debug_selector(|| "code-restore-queued".into())
                            .label("Edit")
                            .disabled(
                                t.loading_context != 0
                                    || !t.draft.read(cx).value().is_empty()
                                    || !t.options.attachments.is_empty(),
                            )
                            .on_click(cx.listener(|app, _, window, cx| {
                                let t = app.coding.current_mut();
                                if let Some(msg) = t.queue.pop_front() {
                                    t.set_draft(msg.prompt, window, cx);
                                    if t.busy() {
                                        t.options.attachments = msg.options.attachments;
                                    } else {
                                        t.options = msg.options;
                                    }
                                    app.coding.dirty = true;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        tool("code-clear-queued")
                            .debug_selector(|| "code-clear-queued".into())
                            .mr(px(-8.))
                            .label("Remove")
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.coding.current_mut().queue.pop_front();
                                app.coding.dirty = true;
                                cx.notify();
                            })),
                    ),
            );
        }
        views.extend(self.code_suggestions(t, cx));
        views
    }
}
