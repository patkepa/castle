use super::view::{caption, column, row};
use super::*;
use crate::{
    theme::*,
    ui::{
        controls::{button, toolbar_button},
        icons::icon,
    },
};
use castle_runtime::coding::git;
use gpui::{Div, SharedString, div, rgb};
use gpui_kit::component::{Disableable, menu::DropdownMenu};

pub(super) struct Repository {
    pub refresh: bool,
    pub loading: bool,
    pub status: Option<git::Status>,
    pub baseline: Option<git::Status>,
    pub preview: Option<Preview>,
    pub action: bool,
    worktree_base: Option<String>,
    revision: u64,
}

pub(super) struct Preview {
    path: String,
    pub text: String,
    diff: bool,
    confirm: bool,
    line: Option<usize>,
}

impl Default for Repository {
    fn default() -> Self {
        Self {
            refresh: true,
            loading: false,
            status: None,
            baseline: None,
            preview: None,
            action: false,
            worktree_base: None,
            revision: 0,
        }
    }
}

impl Repository {
    pub(super) fn preview_path(&self) -> Option<&str> {
        self.preview.as_ref().map(|p| p.path.as_str())
    }

    pub(super) fn changed(&self, path: &str) -> bool {
        self.status
            .as_ref()
            .is_some_and(|s| s.changes.iter().any(|c| c.path == path))
    }
}

impl CastleApp {
    pub(super) fn refresh_code_git(&mut self, key: Key, folder: Workspace, cx: &mut Context<Self>) {
        let Some(t) = self.coding.threads.iter_mut().find(|t| t.key() == key) else {
            return;
        };
        t.repo.loading = true;
        let worker = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let path = folder.path().to_owned();
            let result = worker.spawn(async move { git::status(&folder) }).await;
            let _ =
                this.update(cx, |app, cx| {
                    if let Some(t) = app.coding.threads.iter_mut().find(|t| {
                        t.key() == key && t.folder.as_ref().is_some_and(|f| f.path() == path)
                    }) {
                        t.repo.loading = false;
                        match result {
                            Ok(status) => t.repo.status = status,
                            Err(e) => t.notice = Some(format!("Git status unavailable. {e}")),
                        }
                        app.reload_code_diff(key, cx);
                        cx.notify();
                    }
                });
        })
        .detach();
    }

    pub(super) fn code_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.coding.current_mut();
        let Some(folder) = t.folder.clone() else {
            return;
        };
        if t.repo.action {
            return;
        }
        let key = t.key();
        let base = t.repo.worktree_base.clone();
        t.repo.action = true;
        let background = cx.background_executor().clone();
        const CREATED: &str = "Isolated checkout created from committed files. Local edits were left in the original folder.";
        cx.spawn_in(window, async move |this, cx| {
            let result = background
                .spawn(async move { git::worktree(&folder, base.as_deref()) })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                let Some(t) = app.coding.threads.iter_mut().find(|t| t.key() == key) else {
                    return;
                };
                t.repo.action = false;
                let agent = t.agent;
                match result {
                    Ok(folder) => {
                        let focused = app.coding.current().key() == key;
                        let mut thread =
                            app.coding
                                .new_thread_for(agent, Some(folder.clone()), window, cx);
                        thread.notice = Some(CREATED.into());
                        app.coding.remember(&folder);
                        app.coding.projects.refresh = true;
                        app.coding.threads.push(thread);
                        app.coding.send_to(agent, Action::List(folder));
                        if focused {
                            app.select_thread(app.coding.threads.len() - 1, window, cx);
                        }
                    }
                    Err(e) => t.notice = Some(format!("Couldn’t create worktree. {e}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn preview_code(
        &mut self,
        path: String,
        diff: bool,
        line: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let t = self.coding.current_mut();
        let Some(folder) = t.folder.clone() else {
            return;
        };
        let key = t.key();
        t.repo.revision += 1;
        let revision = t.repo.revision;
        t.panel = Panel::Changes;
        t.repo.preview = None;
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let (path, result) = background
                .spawn(async move {
                    let result = if diff {
                        git::diff(&folder, &path)
                    } else {
                        git::source(&folder, std::path::Path::new(&path))
                    };
                    (path, result)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(t) = app
                    .coding
                    .threads
                    .iter_mut()
                    .find(|t| t.key() == key && t.repo.revision == revision)
                {
                    match result {
                        Ok(text) => {
                            t.repo.preview = Some(Preview {
                                path,
                                text,
                                diff,
                                confirm: false,
                                line,
                            })
                        }
                        Err(e) => t.notice = Some(format!("Couldn’t load file. {e}")),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Brings an open diff up to date, or returns to the list once the file has
    /// no changes left. The old text stays up meanwhile to keep its place.
    fn reload_code_diff(&mut self, key: Key, cx: &mut Context<Self>) {
        let Some(t) = self.coding.threads.iter_mut().find(|t| t.key() == key) else {
            return;
        };
        let (Some(folder), Some(preview)) = (t.folder.clone(), &t.repo.preview) else {
            return;
        };
        if !preview.diff {
            return;
        }
        let path = preview.path.clone();
        if !t.repo.changed(&path) {
            t.repo.preview = None;
            return;
        }
        t.repo.revision += 1;
        let revision = t.repo.revision;
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move { git::diff(&folder, &path) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let threads = &mut app.coding.threads;
                if let Some(t) = threads.iter_mut().find(|t| t.key() == key)
                    && t.repo.revision == revision
                    && let Some(preview) = &mut t.repo.preview
                {
                    match result {
                        Ok(text) if text == preview.text => return,
                        Ok(text) => {
                            preview.text = text;
                            preview.confirm = false;
                        }
                        Err(e) => {
                            t.repo.preview = None;
                            t.notice = Some(format!("Couldn’t load file. {e}"));
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn undo_code(&mut self, cx: &mut Context<Self>) {
        let t = self.coding.current();
        if t.busy()
            || t.repo.action
            || self
                .coding
                .threads
                .iter()
                .any(|other| (other.writing() || other.repo.action) && other.same_checkout(t))
        {
            return;
        }
        let t = self.coding.current_mut();
        let key = t.key();
        let (Some(folder), Some(before), Some(preview), Some(turn)) = (
            t.folder.clone(),
            t.repo.baseline.clone(),
            t.repo.preview.as_mut(),
            t.turns.last(),
        ) else {
            return;
        };
        if !preview.confirm {
            preview.confirm = true;
            cx.notify();
            return;
        }
        let (path, patch, turn) = (
            preview.path.clone(),
            preview.text.clone(),
            turn.diff.clone(),
        );
        t.repo.action = true;
        let worker = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = worker
                .spawn(async move { git::undo(&folder, &before, &path, &patch, &turn) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(t) = app.coding.threads.iter_mut().find(|t| t.key() == key) {
                    t.repo.action = false;
                    t.repo.refresh = true;
                    t.repo.preview = None;
                    t.notice = Some(match result {
                        Ok(()) => {
                            "File restored. The transcript still shows the original turn.".into()
                        }
                        Err(e) => e.to_string(),
                    });
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn code_changes(&self, t: &Thread, cx: &mut Context<Self>) -> Div {
        let mut view = column().gap_2();
        if let Some(p) = &t.repo.preview {
            let path = p.path.clone();
            let source = path.clone();
            let undo = p.diff
                && !t.busy()
                && t.folder
                    .as_ref()
                    .is_some_and(|f| f.git_root.as_deref() == Some(f.path()))
                && t.repo
                    .baseline
                    .as_ref()
                    .is_some_and(|s| !s.changes.iter().any(|c| c.path == path))
                && t.repo
                    .status
                    .as_ref()
                    .is_some_and(|s| s.changes.iter().any(|c| c.path == path && c.status == " M"))
                && t.turns
                    .last()
                    .is_some_and(|turn| git::matches_turn(&path, &p.text, &turn.diff));
            let file = review::Target {
                path: path.clone(),
                hunk: None,
            };
            let mut buttons = row()
                .flex_wrap()
                .child(
                    button("code-back-files", "Files").on_click(cx.listener(|app, _, _, cx| {
                        app.coding.current_mut().repo.preview = None;
                        cx.notify();
                    })),
                )
                .child(caption(path).truncate().flex_1())
                .when(p.diff, |r| {
                    r.child(button("code-source", "Source").on_click(cx.listener(
                        move |app, _, _, cx| app.preview_code(source.clone(), false, None, cx),
                    )))
                })
                .child(button("code-comment", "Comment").on_click(cx.listener(
                    move |app, _, window, cx| {
                        app.comment_on(file.clone(), window, cx);
                    },
                )));
            if undo {
                buttons = buttons.child(
                    button(
                        "code-undo",
                        if p.confirm {
                            "Confirm undo"
                        } else {
                            "Undo file"
                        },
                    )
                    .disabled(t.repo.action)
                    .on_click(cx.listener(|app, _, _, cx| app.undo_code(cx))),
                );
            }
            view = view.child(buttons);
            if p.diff && !undo {
                let hint = "Undo requires an exact, unstaged edit to a previously clean file from the latest turn.";
                view = view.child(caption(hint));
            }
            if !p.diff {
                view = view.children(self.loose_comments(t, &[], cx));
            }
            if let Some(line) = p.line {
                let start = line.saturating_sub(15);
                let text = p
                    .text
                    .lines()
                    .enumerate()
                    .skip(start)
                    .take(42)
                    .map(|(i, text)| {
                        format!(
                            "{} {:>5}  {text}",
                            if i + 1 == line { "›" } else { " " },
                            i + 1
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                return view.child(transcript::code(&text, false));
            }
            if p.diff {
                return view.child(self.code_diff(t, &p.path, &p.text, cx));
            }
            return view.child(transcript::code(&p.text, false));
        }
        view = view.children(self.loose_comments(t, &[], cx));
        let Some(status) = &t.repo.status else {
            return view.child(caption(if t.repo.loading {
                "Reading Git status…"
            } else {
                "No Git status available. Turn patches are shown in the conversation."
            }));
        };
        let count = status.changes.len();
        let noun = if count == 1 { "change" } else { "changes" };
        let mut controls = row()
            .flex_wrap()
            .child(
                caption(format!("{} · {count} {noun}", status.branch))
                    .min_w_0()
                    .flex_1()
                    .truncate(),
            )
            .child(
                button("code-refresh", "Refresh")
                    .disabled(t.repo.loading)
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.coding.current_mut().repo.refresh = true;
                        cx.notify();
                    })),
            );
        for (id, label, text) in [
            (
                "code-commit-draft",
                "Draft commit",
                "Inspect the working tree and suggest a commit message. Do not commit.",
            ),
            (
                "code-pr-draft",
                "Draft PR",
                "Review this branch and draft a pull request title, summary and test plan. Do not publish it.",
            ),
        ] {
            controls = controls.child(
                button(id, label)
                    .disabled(t.busy() || t.has_draft(cx))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        let beside = app.code_review_width(window).is_some();
                        let t = app.coding.current_mut();
                        if !beside {
                            t.panel = Panel::None;
                        }
                        t.notice = None;
                        t.set_draft(text.into(), window, cx);
                        window.focus(&t.draft.focus_handle(cx), cx);
                        cx.notify();
                    })),
            );
        }
        view = view.child(controls);
        if status.changes.is_empty() {
            view = view.child(caption("Working tree clean"));
        }
        for (i, change) in status.changes.iter().enumerate() {
            let path = change.path.clone();
            let label = if t
                .repo
                .baseline
                .as_ref()
                .is_some_and(|s| s.changes.iter().any(|c| c.path == path))
            {
                " · pre-existing"
            } else {
                ""
            };
            view = view.child(
                row()
                    .child(caption(change.status.clone()))
                    .child(
                        toolbar_button(("code-file", i))
                            .debug_selector(move || format!("code-file-{i}"))
                            .min_w_0()
                            .flex_1()
                            .tooltip(path.clone())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(SharedString::from(format!("{path}{label}"))),
                            )
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.preview_code(path.clone(), true, None, cx)
                            })),
                    )
                    .child(caption(format!("+{}", change.added)).text_color(rgb(0x8dd4a4)))
                    .child(caption(format!("−{}", change.removed)).text_color(rgb(0xf39898))),
            );
        }
        let base = t
            .repo
            .worktree_base
            .as_deref()
            .unwrap_or("Current HEAD")
            .to_owned();
        let app = cx.weak_entity();
        let key = t.key();
        let picker = toolbar_button("code-base")
            .debug_selector(|| "code-base".into())
            .max_w(px(210.))
            .tooltip(base.clone())
            .accessibility_label(format!("Starting branch · {base}"))
            .child(div().truncate().min_w_0().child(base))
            .child(icon("chevron-down", 12, MUTED))
            .disabled(t.repo.action || status.head.is_empty())
            .dropdown_menu(move |mut menu, _, cx| {
                let Some(view) = app.upgrade() else {
                    return menu;
                };
                let thread = view.read(cx).coding.current();
                let Some(status) = &thread.repo.status else {
                    return menu;
                };
                menu = menu.min_w(px(200.)).max_h(px(280.)).scrollable(true);
                for name in std::iter::once(None).chain(status.branches.iter().cloned().map(Some)) {
                    let label = name.clone().unwrap_or_else(|| "Current HEAD".into());
                    let checked = thread.repo.worktree_base == name;
                    menu = menu.item(
                        super::view::thread_item(&app, key, label, move |app, _, cx| {
                            let t = app.coding.current_mut();
                            if !t.repo.action {
                                t.repo.worktree_base = name.clone();
                                cx.notify();
                            }
                        })
                        .checked(checked),
                    );
                }
                menu
            });
        view.child(
            super::settings::section("Worktree")
                .child(
                    row()
                        .flex_wrap()
                        .child(caption("Start from"))
                        .child(picker)
                        .child(div().flex_1())
                        .child(
                            button("code-worktree", "New worktree")
                                .disabled(t.repo.action || status.head.is_empty())
                                .on_click(
                                    cx.listener(|app, _, window, cx| app.code_worktree(window, cx)),
                                ),
                        ),
                )
                .child(caption(
                    "A new worktree includes committed files. Local edits stay in this checkout.",
                )),
        )
    }
}
