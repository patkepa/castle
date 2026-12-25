use super::*;
use super::{
    actions::attachment_label,
    settings::section,
    view::{caption, column, row},
};
use crate::{
    theme::*,
    ui::{
        controls::{button, icon_button, primary_action, toolbar_button},
        icons::icon,
    },
};
use gpui::{Div, FontWeight, div, rgb};
use gpui_kit::component::{Disableable, input::Textarea};

impl CastleApp {
    pub(super) fn code_panel(&self, t: &Thread, cx: &mut Context<Self>) -> Div {
        let title = match t.panel {
            Panel::Manage => "Thread and projects",
            Panel::Changes => "Changes",
            Panel::Settings => "Agent settings",
            Panel::Projects => "Projects",
            Panel::Find => "Search threads and messages",
            Panel::None => return column(),
        };
        let mut view = column()
            .debug_selector(|| "code-panel".into())
            .flex_1()
            .min_h_0()
            .child(
                row()
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .flex_1()
                            .min_w_0()
                            .child(title),
                    )
                    .when(t.panel == Panel::Settings && t.busy(), |r| {
                        r.child(self.code_stop(t, cx))
                    })
                    .child(
                        icon_button("code-panel-close", "small-cross", "Close panel", false)
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.set_code_panel(Panel::None, window, cx)
                            })),
                    ),
            );
        if t.panel == Panel::Find || (t.panel == Panel::Manage && t.id.is_some()) {
            if t.panel == Panel::Manage {
                view = view.child(caption("Thread title"));
            }
            view = view.child(
                div()
                    .key_context("CastleTextInput")
                    .on_action(cx.listener(
                        |app, _: &gpui_kit::component::input::Enter, window, cx| {
                            cx.stop_propagation();
                            if app.coding.current().panel == Panel::Manage {
                                app.rename_code_thread(window, cx);
                            }
                        },
                    ))
                    .child(
                        Textarea::new(&t.field)
                            .aria_label(if t.panel == Panel::Find {
                                "Search messages and threads"
                            } else {
                                "New thread title"
                            })
                            .accessibility_id("code-field")
                            .w_full()
                            .text_sm(),
                    ),
            );
        }
        let contents = match t.panel {
            Panel::Changes => self.code_changes(t, cx),
            Panel::Settings => self.code_settings(t, cx),
            Panel::Manage => self.code_manage(t, cx),
            Panel::Projects => self.code_projects(cx),
            Panel::Find => self.code_find(t, cx),
            _ => unreachable!(),
        };
        view.child(
            div()
                .id(("code-panel", t.panel as usize))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .when(t.panel == Panel::Changes, |div| {
                    div.track_scroll(&t.review.scroll)
                })
                .child(contents),
        )
    }

    fn rename_code_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.coding.current();
        let name = t.field.read(cx).value().trim().to_owned();
        if t.id.is_some()
            && !t.busy()
            && !t.repo.action
            && !name.is_empty()
            && name != t.title()
            && self.coding.send(Action::Rename { key: t.key(), name })
        {
            self.set_code_panel(Panel::None, window, cx);
        }
    }

    fn code_manage(&self, t: &Thread, cx: &mut Context<Self>) -> Div {
        let key = t.key();
        let name = t.field.read(cx).value().trim().to_owned();
        let pin = self.coding.pinned(t);
        let allow = t.id.is_some() && !t.busy() && !t.repo.action;
        let manage = row()
            .flex_wrap()
            .child(
                button("code-rename", "Rename")
                    .disabled(!allow || name.is_empty() || name == t.title())
                    .on_click(cx.listener(|app, _, window, cx| app.rename_code_thread(window, cx))),
            )
            .child(
                button("code-pin", if pin { "Unpin" } else { "Pin" })
                    .child(icon("pin", 14, MUTED))
                    .disabled(t.id.is_none())
                    .on_click(cx.listener(|app, _, _, cx| {
                        if let Some(id) = app.coding.current().id.clone() {
                            let pins = &mut app.coding.active_mut().preferences.pins;
                            if !pins.remove(&id) {
                                pins.insert(id);
                            }
                            app.coding.dirty = true;
                            cx.notify();
                        }
                    })),
            )
            .child(
                button("code-fork", "Fork")
                    .disabled(!allow)
                    .on_click(cx.listener(|app, _, window, cx| app.fork_code(None, window, cx))),
            )
            .child(
                button("code-compact", "Compact")
                    .disabled(!allow)
                    .on_click(cx.listener(|app, _, _, cx| app.compact_code(cx))),
            )
            .child(
                button("code-archive", "Archive")
                    .disabled(!t.can_archive(cx))
                    .on_click(cx.listener(move |app, _, _, cx| app.archive_thread(key, cx))),
            );
        let mut view = column().gap_3();
        if t.id.is_some() {
            view = view.child(manage);
        } else {
            view = view.child(caption(
                "Send the first message to name, pin or fork this thread.",
            ));
        }
        let mut navigation = row().flex_wrap();
        for (id, label, glyph, panel) in [
            ("code-find", "Search threads", "search", Panel::Find),
            (
                "code-projects",
                "Recent projects",
                "folder-open",
                Panel::Projects,
            ),
            (
                "code-manage-settings",
                "Agent settings",
                "cog",
                Panel::Settings,
            ),
        ] {
            navigation =
                navigation.child(button(id, label).child(icon(glyph, 14, MUTED)).on_click(
                    cx.listener(move |app, _, window, cx| app.set_code_panel(panel, window, cx)),
                ));
        }
        view = view.child(navigation);
        let mut keys = section("Shortcuts");
        for (action, shortcut) in [
            ("New thread", "⌘⇧N"),
            ("Search threads and messages", "⌘F"),
            ("Steer a running turn", "⌘Return"),
            ("Stop a turn", "⌘."),
            ("Files and skills", "@ and $"),
            (
                "Changes, settings and compaction",
                "/diff   /model   /compact",
            ),
        ] {
            keys = keys.child(
                row()
                    .flex_wrap()
                    .justify_between()
                    .child(caption(action))
                    .child(caption(shortcut).text_color(rgb(TEXT_SECONDARY))),
            );
        }
        if self.coding.threads.len() > 1 {
            view = view.child(self.other_code_threads(cx));
        }
        view.child(keys)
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
            let (status, color) = t.status(cx);
            let folder = t.folder_name().unwrap_or_default();
            let title = format!("{folder} · {}", t.list_title(cx));
            view = view.child(
                toolbar_button(("code-active", i))
                    .debug_selector(move || format!("code-active-{i}"))
                    .accessibility_label(format!("{title} {status}"))
                    .child(div().min_w_0().flex_1().truncate().child(title))
                    .child(caption(status).text_color(rgb(color)))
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
                                app.choose_code_folder(false, window, cx);
                            })),
                    ),
                );
        }
        if self.coding.threads.len() > 1 {
            view = view.child(self.other_code_threads(cx));
        }
        if !drafts.is_empty() {
            view = view.child(caption("Unfinished drafts · review before sending"));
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
                        toolbar_button(("code-load-draft", row_index))
                            .min_w_0()
                            .flex_1()
                            .child(div().truncate().child(title))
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
            view = view.child(caption("Recent projects"));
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
                        toolbar_button(("code-load-project", i))
                            .min_w_0()
                            .flex_1()
                            .tooltip(path.display().to_string())
                            .child(div().truncate().child(name))
                            .child(
                                caption(path.display().to_string())
                                    .min_w_0()
                                    .flex_1()
                                    .truncate(),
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
        self.code_development_projects(view, cx)
    }

    /// The development folder's projects that aren't among the recent ones.
    fn code_development_projects(&self, view: Div, cx: &mut Context<Self>) -> Div {
        let projects = &self.coding.projects;
        let Some(folder) = &projects.saved.folder else {
            return view.child(
                row().child(
                    button("code-development-folder", "Set development folder…")
                        .disabled(self.chooser_open)
                        .on_click(cx.listener(|app, _, _, cx| app.choose_development_folder(cx))),
                ),
            );
        };
        let recent = self.coding.projects();
        let mut others: Vec<_> = projects
            .list
            .iter()
            .map(|project| &project.path)
            .filter(|path| !recent.contains(path))
            .collect();
        if others.is_empty() {
            return view;
        }
        others.sort_by_key(|path| super::projects::name(path).to_lowercase());
        view.child(caption(format!("In {}", super::projects::name(folder))))
            .children(others.into_iter().enumerate().map(|(i, path)| {
                let target = path.clone();
                toolbar_button(("code-development-project", i))
                    .debug_selector(move || format!("code-development-project-{i}"))
                    .tooltip(path.display().to_string())
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .child(super::projects::name(path)),
                    )
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.open_code_project(target.clone(), None, window, cx);
                    }))
            }))
    }

    fn code_find(&self, t: &Thread, cx: &mut Context<Self>) -> Div {
        let query = t.field.read(cx).value().trim().to_lowercase();
        let mut list = column().child(caption("Open threads and recent threads in this project"));
        let mut matches = 0;
        for (i, thread) in self.coding.threads.iter().enumerate() {
            let folder = thread.folder_name().unwrap_or_default();
            let title = format!("{folder} · {}", thread.list_title(cx));
            if title.to_lowercase().contains(&query) {
                matches += 1;
                list = list.child(
                    toolbar_button(("code-match", i))
                        .child(div().min_w_0().flex_1().truncate().child(title))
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
                    toolbar_button(("code-match-recent", i))
                        .child(div().min_w_0().flex_1().truncate().child(r.title.clone()))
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
                let text = std::iter::once(&turn.prompt).chain(turn.items.iter().map(|item| {
                    match &item.content {
                        Content::User(text) | Content::Progress(text) | Content::Message(text) => {
                            text
                        }
                        Content::Activity { detail, .. } | Content::Inspection { detail, .. } => {
                            detail
                        }
                    }
                }));
                if let Some(line) = text
                    .flat_map(|s| s.lines())
                    .find(|s| s.to_lowercase().contains(&query))
                {
                    matches += 1;
                    list = list.child(
                        toolbar_button(("code-hit", i))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .child(format!("{} · {line}", i + 1)),
                            )
                            .on_click(cx.listener(move |app, _, _, cx| {
                                let t = app.coding.current_mut();
                                t.panel = Panel::None;
                                t.scroll.scroll_to_item(i + usize::from(t.older.is_some()));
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

    pub(super) fn code_extras(&self, t: &Thread, cx: &mut Context<Self>) -> Div {
        let mut view = column().gap_1().max_h(px(160.));
        if !t.options.attachments.is_empty() || !t.review.comments.is_empty() {
            view = view.child(
                div()
                    .id("code-attachments")
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .min_h_0()
                    .max_h(px(96.))
                    .overflow_y_scroll()
                    .children(self.code_comment_chips(t, cx))
                    .children(t.options.attachments.iter().enumerate().map(|(i, a)| {
                        let label = attachment_label(a);
                        let (glyph, path) = match a {
                            Attachment::Skill { path, .. } => ("input", path),
                            Attachment::Path(path) => ("document", path),
                            Attachment::Image(path) => ("media", path),
                        };
                        toolbar_button(("code-remove-attachment", i))
                            .debug_selector(move || format!("code-remove-attachment-{i}"))
                            .max_w(px(210.))
                            .bg(rgb(ACTIVE))
                            .accessibility_label(format!("Remove {label}"))
                            .tooltip(format!("Remove {}", path.display()))
                            .child(icon(glyph, 14, MUTED))
                            .child(div().min_w_0().truncate().text_xs().child(label))
                            .child(icon("small-cross", 14, MUTED))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.coding.current_mut().options.attachments.remove(i);
                                app.coding.dirty = true;
                                cx.notify();
                            }))
                    })),
            );
        }
        if t.steering.is_some() {
            view = view.child(caption("Sending correction…"));
        }
        if let Some(msg) = t.queue.front() {
            if t.queue_paused && !t.busy() {
                view = view.child(
                    button("code-restart-queue", "Queue paused · Send next").on_click(cx.listener(
                        |app, _, _, cx| {
                            let t = app.coding.current_mut();
                            t.queue_paused = false;
                            t.dispatch = true;
                            cx.notify();
                        },
                    )),
                );
            }
            view = view.child(
                row()
                    .child(
                        caption(format!("Queued ({}) · {}", t.queue.len(), msg.prompt))
                            .truncate()
                            .min_w_0()
                            .flex_1(),
                    )
                    .child(
                        button("code-restore-queued", "Edit")
                            .disabled(
                                !t.draft.read(cx).value().is_empty()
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
                    .child(button("code-clear-queued", "Remove").on_click(cx.listener(
                        |app, _, _, cx| {
                            app.coding.current_mut().queue.pop_front();
                            app.coding.dirty = true;
                            cx.notify();
                        },
                    ))),
            );
        }
        view.children(self.code_suggestions(t, cx))
    }

    pub(super) fn code_questions(&self, t: &Thread, cx: &mut Context<Self>) -> Div {
        let q = &t.questions[0];
        let request = q.request;
        let key = t.key();
        let i = q.answers.len();
        let Some(question) = q.questions.get(i) else {
            return column().child(caption("Sending answers…"));
        };
        let mut answers = column()
            .id(("code-questions", request))
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .child(caption(format!(
                "Question {} of {}",
                i + 1,
                q.questions.len()
            )))
            .child(div().text_sm().child(question.text.clone()));
        for (j, (label, description)) in question.options.iter().enumerate() {
            let value = label.clone();
            answers = answers
                .child(
                    toolbar_button(("code-answer", j))
                        .debug_selector(move || format!("code-question-option-{j}"))
                        .label(label.clone())
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.answer_code((key, request, i), Some(value.clone()), window, cx)
                        })),
                )
                .child(caption(description.clone()));
        }
        column()
            .min_h_0()
            .flex_1()
            .bg(rgb(PANEL))
            .p_3()
            .rounded_lg()
            .child(answers)
            .child(Textarea::new(&t.answer).aria_label("Your answer").w_full())
            .child(
                row()
                    .child(self.code_stop(t, cx))
                    .child(div().flex_1())
                    .child(button("code-skip", "Skip").on_click(cx.listener(
                        move |app, _, _, _| {
                            app.coding.send(Action::Answer {
                                key,
                                request,
                                answers: vec![],
                            });
                        },
                    )))
                    .child(
                        primary_action("code-answer-send", "Answer", cx)
                            .disabled(t.answer.read(cx).value().trim().is_empty())
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.answer_code((key, request, i), None, window, cx)
                            })),
                    ),
            )
    }
}
