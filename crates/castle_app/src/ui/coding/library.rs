//! Library content enters Code only through an explicit draft. Dropping a tab
//! inserts a bounded snapshot for review, never a live library tool.
use super::view::{caption, column, row};
use super::*;
use crate::ui::{canvas::Board, controls::button, document_tabs::Document};
use gpui::{Div, PromptLevel};
use gpui_kit::component::Disableable;

impl CastleApp {
    pub(in crate::ui) fn code_from_task(
        &mut self,
        task: &castle_runtime::Task,
        cx: &mut Context<Self>,
    ) {
        let prompt = format!(
            "Implement this task.\n\n{}\n\n{}",
            task.title, task.description
        );
        if self.navigate_with_history(
            crate::ui::route_history::Navigation::push(Route::Code, None),
            cx,
        ) {
            self.coding.pending_prompt = Some(prompt);
            cx.notify();
        }
    }

    pub(super) fn drop_code_document(
        &mut self,
        doc: &Document,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let key = self.coding.current().key();
        let title = doc.label(self).1;
        let epoch = client.epoch();
        let document = doc.clone();
        let selection = self.code_canvas_selection();
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = background
                .spawn(async move {
                    match document {
                        Document::Note(id) => Ok(client.read_source(id)?.markdown),
                        Document::Canvas(board) => {
                            let mut canvas = match &board {
                                Board::Managed(path) => client.open_canvas(path.clone())?,
                                Board::Local(path) => {
                                    castle_runtime::CanvasDocument::open_local(path)?
                                }
                            }
                            .data;
                            if let Some((selected_board, ids)) = selection
                                && board == selected_board
                                && !ids.is_empty()
                            {
                                canvas.nodes.retain(|node| ids.contains(&node.id));
                                canvas.edges.retain(|edge| {
                                    ids.contains(&edge.from_node) && ids.contains(&edge.to_node)
                                });
                            }
                            canvas.serialize()
                        }
                        _ => anyhow::bail!("Drop a note or Canvas tab here."),
                    }
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                if app.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                let Some(t) = app.coding.threads.iter_mut().find(|t| t.key() == key) else {
                    return;
                };
                match result {
                    Ok(text) => {
                        let old = t.draft.read(cx).value();
                        let end = text.floor_char_boundary(32000.min(text.len()));
                        let excerpt = &text[..end];
                        let suffix = if end < text.len() {
                            "\n[Excerpt truncated]"
                        } else {
                            ""
                        };
                        t.set_draft(
                            format!("{old}\n\nAttached context from {title}\n{excerpt}{suffix}"),
                            window,
                            cx,
                        );
                        t.notice =
                            Some("Review the attached text before sending it to Codex.".into());
                    }
                    Err(error) => t.notice = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn code_memory(&self, t: &Thread, cx: &mut Context<Self>) -> Div {
        let path = t.folder.as_ref().unwrap().path();
        let help = "Drop a note or Canvas tab onto your draft. Save an excerpt locally to reuse it in this project.";
        let mut view = column().child(caption(help));
        let mut actions = row().flex_wrap().child(
            button("code-memorize", "Save draft as context")
                .disabled(t.draft.read(cx).value().trim().is_empty())
                .on_click(cx.listener(|app, _, _, cx| {
                    let t = app.coding.current();
                    let path = t.folder.as_ref().unwrap().path().to_owned();
                    let text = t.draft.read(cx).value().to_string();
                    app.coding.preferences.memory.insert(path, text);
                    app.coding.dirty = true;
                    cx.notify();
                })),
        );
        if let Some(saved) = self.coding.preferences.memory.get(path) {
            let text = saved.clone();
            view = view.child(
                caption(
                    saved
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or_default()
                        .to_owned(),
                )
                .truncate(),
            );
            actions = actions
                .child(
                    button("code-recall", "Insert context").on_click(cx.listener(
                        move |app, _, window, cx| {
                            let t = app.coding.current_mut();
                            let old = t.draft.read(cx).value();
                            t.set_draft(format!("{old}\n\n{text}"), window, cx);
                            t.panel = Panel::None;
                            window.focus(&t.draft.focus_handle(cx), cx);
                            cx.notify();
                        },
                    )),
                )
                .child(
                    button("code-forget", "Forget").on_click(cx.listener(|app, _, _, cx| {
                        let path = app
                            .coding
                            .current()
                            .folder
                            .as_ref()
                            .unwrap()
                            .path()
                            .to_owned();
                        app.coding.preferences.memory.remove(&path);
                        app.coding.dirty = true;
                        cx.notify();
                    })),
                );
        }
        view.child(actions)
    }

    pub(super) fn save_code_note(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let epoch = client.epoch();
        let project = self.project_name().unwrap_or("this library");
        let confirm = window.prompt(
            PromptLevel::Info,
            &format!("Save this answer in {project}?"),
            Some("The Markdown answer will be stored in a new note and can sync with the library."),
            &["Cancel", "Save note"],
            cx,
        );
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            if confirm.await.ok() != Some(1) {
                return;
            }
            if !this
                .update_in(cx, |app, _, _| {
                    app.library_state.active_epoch() == Some(epoch)
                })
                .unwrap_or(false)
            {
                return;
            }
            let result = background
                .spawn(async move {
                    let date = chrono::Local::now();
                    let id = format!("notes/code-{}", date.format("%Y%m%d-%H%M%S-%f"));
                    client.create_source(castle_runtime::CreateSourceInput {
                        source_file: format!("{id}.md"),
                        note_id: id,
                        markdown: format!("# Code · {}\n\n{text}\n", date.format("%Y-%m-%d %H:%M")),
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, _, cx| {
                if app.library_state.active_epoch() == Some(epoch) {
                    match result {
                        Ok(_) => app.show_context_feedback("Saved answer to Notes", cx),
                        Err(error) => {
                            app.coding.notice = Some(format!("Couldn’t save note. {error}"));
                            cx.notify();
                        }
                    }
                }
            });
        })
        .detach();
    }
}
