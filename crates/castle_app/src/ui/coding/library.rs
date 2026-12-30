//! All entry points take the same snapshot. Reading a task or dropping a
//! linked card never grants the agent access to the rest of the library.
mod diagram;
mod snapshot;
pub(super) use snapshot::company;

use super::view::{caption, column, row};
use super::*;
use crate::ui::{canvas::board_title, controls::button, document_tabs::Document};
use anyhow::{Context as _, Result, ensure};
use castle_runtime::{AppSnapshot, CatalogNote, Task};
use gpui::{Div, PromptLevel};
use gpui_kit::component::Disableable;

#[derive(Clone, Debug, PartialEq)]
pub(in crate::ui) enum Source {
    Record(String),
    Board { board: String, selection: bool },
}

impl Thread {
    pub(super) fn add_context(&mut self, result: Result<CastleContext>) {
        let context = match result {
            Ok(context) if context.text.len() > snapshot::MAX_BYTES => {
                self.notice =
                    Some("This item exceeds 32 KB. Copy the relevant passage instead.".into());
                return;
            }
            Ok(context) => context,
            Err(error) => {
                self.notice = Some(format!("Couldn’t attach item. {error}"));
                return;
            }
        };
        add_item(&mut self.options.attachments, context);
        self.preview = None;
        self.notice = None;
    }
}

pub(in crate::ui) fn add_item(attachments: &mut Vec<Attachment>, context: CastleContext) {
    let existing = attachments
        .iter()
        .position(|a| matches!(a, Attachment::Castle(old) if old.id == context.id));
    let attachment = Attachment::Castle(context.into());
    if let Some(i) = existing {
        attachments[i] = attachment;
    } else {
        attachments.push(attachment);
    }
}

impl CastleApp {
    pub(in crate::ui) fn code_from_task(&mut self, task: &Task, cx: &mut Context<Self>) {
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let context = snapshot::task(library, task);
        if self.navigate_with_history(
            crate::ui::route_history::Navigation::push(Route::Code, None),
            cx,
        ) {
            self.coding.pending_task = Some(context);
            cx.notify();
        }
    }

    pub(super) fn drop_code_document(
        &mut self,
        doc: &Document,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = match doc {
            Document::Note(id) | Document::Person(id) => Source::Record(id.clone()),
            Document::Canvas(board) => Source::Board {
                selection: self
                    .code_canvas_selection()
                    .is_some_and(|(selected, _)| &selected == board),
                board: board.clone(),
            },
            _ => {
                self.coding.current_mut().notice =
                    Some("Drop a note, person or Canvas tab here.".into());
                cx.notify();
                return;
            }
        };
        self.attach_source(source, cx);
    }

    pub(in crate::ui) fn attach_source(&mut self, source: Source, cx: &mut Context<Self>) {
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let remote = self.policy().remote_agents;
        let (board, selection) = match source {
            Source::Board { board, selection } => (board, selection),
            Source::Record(id) => {
                let result = snapshot::record(library, &id);
                if remote {
                    self.remote_agents.add_item(result, cx);
                } else {
                    self.coding.current_mut().add_context(result);
                    self.coding.dirty = true;
                    cx.notify();
                }
                return;
            }
        };
        let Some(client) = self.client.clone() else {
            return;
        };
        let current = self.code_canvas_data(&board, selection);
        let epoch = library.epoch();
        let library = library.clone();
        enum Destination {
            Thread(Key),
            Picker(gpui::EntityId),
        }
        let destination = if remote {
            let Some(picker) = self.remote_agents.loading_canvas() else {
                return;
            };
            Destination::Picker(picker)
        } else {
            let thread = self.coding.current_mut();
            thread.loading_context += 1;
            Destination::Thread(thread.key())
        };
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move {
                    let data = match current {
                        Some(data) => data,
                        None if selection => anyhow::bail!("Select the cards again."),
                        None => client.open_canvas(board.clone())?.data,
                    };
                    diagram::snapshot(&library, &board, data, selection, !remote)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let active = app.library_state.active_epoch() == Some(epoch);
                match destination {
                    Destination::Picker(id) if active => {
                        app.remote_agents.finish_canvas(id, result, cx)
                    }
                    Destination::Picker(_) => {}
                    Destination::Thread(key) => {
                        let Some(t) = app.coding.threads.iter_mut().find(|t| t.key() == key) else {
                            return;
                        };
                        t.loading_context -= 1;
                        if active {
                            t.add_context(result);
                            app.coding.dirty = true;
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn insert_code_context(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.coding.current().folder.as_ref();
        let Some(text) = folder
            .and_then(|f| self.coding.project_context(f.path()))
            .cloned()
        else {
            return;
        };
        let t = self.coding.current_mut();
        let old = t.draft.read(cx).value();
        t.set_draft(
            if old.is_empty() {
                text
            } else {
                format!("{old}\n\n{text}")
            },
            window,
            cx,
        );
        window.focus(&t.draft.focus_handle(cx), cx);
        self.coding.current_mut().panel = Panel::None;
        cx.notify();
    }

    pub(super) fn code_memory(&self, t: &Thread, cx: &mut Context<Self>) -> Div {
        let Some(folder) = &t.folder else {
            return column();
        };
        let path = folder.path().to_owned();
        let saved = self.coding.project_context(&path);
        let mut view = column().child(caption(format!(
            "Save text on this device. Insert it into a message to share it with {}.",
            t.agent.name()
        )));
        let label = if saved.is_some() {
            "Replace with draft"
        } else {
            "Save draft as context"
        };
        let target = path.clone();
        let mut actions = row().flex_wrap().ml(px(-8.)).child(
            button("code-memorize", label)
                .disabled(t.draft.read(cx).value().trim().is_empty())
                .on_click(cx.listener(move |app, _, _, cx| {
                    let text = app.coding.current().draft.read(cx).value().to_string();
                    app.coding.set_project_context(&target, Some(text));
                    cx.notify();
                })),
        );
        if let Some(saved) = saved {
            view = view.child(
                gpui::div()
                    .id("code-context-preview")
                    .max_h(px(100.))
                    .overflow_y_scroll()
                    .rounded(px(5.))
                    .px(px(14.))
                    .py(px(10.))
                    .bg(gpui::rgb(crate::theme::FIELD))
                    .child(caption(saved.clone())),
            );
            actions = actions
                .child(button("code-recall", "Insert context").on_click(
                    cx.listener(|app, _, window, cx| app.insert_code_context(window, cx)),
                ))
                .child(button("code-forget", "Forget").on_click(cx.listener(
                    move |app, _, _, cx| {
                        app.coding.set_project_context(&path, None);
                        cx.notify();
                    },
                )));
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
                        markdown: format!(
                            "# Agents · {}\n\n{text}\n",
                            date.format("%Y-%m-%d %H:%M")
                        ),
                    })
                })
                .await;
            let _ = this.update_in(cx, |app, _, cx| {
                if app.library_state.active_epoch() == Some(epoch) {
                    match result {
                        Ok(_) => app.show_context_feedback("Saved answer to Notes", cx),
                        Err(error) => {
                            let message = Some(format!("Couldn’t save note. {error}"));
                            if app.policy().remote_agents {
                                app.remote_agents.notice = message;
                            } else {
                                app.coding.active_mut().notice = message;
                            }
                            cx.notify();
                        }
                    }
                }
            });
        })
        .detach();
    }
}
