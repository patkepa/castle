//! The open note: reading it, saving it, and following its file.

use std::{path::PathBuf, time::Duration};

use castle_runtime::{
    AppSnapshot, CatalogNote, LibraryClient, NoteDocument, SaveSourceInput, SessionEpoch,
    SourceConflict, SourceDocument,
};
use gpui::{
    AnyElement, App, Context, Entity, EntityId, Subscription, Task, Window, div, prelude::*, rgb,
};

use super::{
    Host, NoteEditor, NoteEvent, PAGE_WIDTH, UnifiedNotes,
    saving::{Phase, SaveError, Saving, Seen, Ticket},
};
use crate::{
    route::Route,
    theme::*,
    ui::{CastleApp, Navigation, app_menu, markdown_help, note_placement::PlacementKind},
};

pub(in crate::ui) struct OpenNote {
    note_id: String,
    epoch: SessionEpoch,
    state: State,
}

/// What waits for the open note to be saved.
pub(in crate::ui) enum Leave {
    Navigate(Navigation),
    Library(PathBuf),
    Close { quit: bool },
    Place(PlacementKind, String),
    SubmitPlacement,
    Remove(String),
}

enum State {
    Loading,
    Unreadable(String),
    Ready(Box<Ready>),
}

struct Ready {
    editor: Entity<NoteEditor>,
    saving: Saving,
    /// Waits for the next save that is due by itself.
    timer: Option<Task<()>>,
    then: Option<Leave>,
    _events: Subscription,
}

impl OpenNote {
    fn ready(&mut self) -> Option<&mut Ready> {
        match &mut self.state {
            State::Ready(ready) => Some(ready),
            _ => None,
        }
    }

    pub(in crate::ui) fn is_unsaved(&self) -> bool {
        matches!(&self.state, State::Ready(ready) if ready.saving.is_unsaved())
    }

    #[cfg(test)]
    pub(super) fn editor(&self) -> Option<&Entity<NoteEditor>> {
        match &self.state {
            State::Ready(ready) => Some(&ready.editor),
            _ => None,
        }
    }
}

/// Whether a note opens in the new view.
pub(in crate::ui) fn opens_unified(note: &CatalogNote, cx: &App) -> bool {
    cx.has_global::<UnifiedNotes>()
        && note.content_path != markdown_help::CONTENT_PATH
        && note.source_file.ends_with(".md")
}

/// Writes a note, off the main thread. Returns the new revision.
pub(super) fn write_note(
    client: &LibraryClient,
    note_id: String,
    ticket: &Ticket,
    document: &NoteDocument,
) -> Result<String, SaveError> {
    let markdown = match document.try_write() {
        Ok(markdown) => markdown,
        Err(markdown) if ticket.is_forced => markdown,
        Err(_) => return Err(SaveError::Unfaithful),
    };
    let input = SaveSourceInput {
        note_id,
        source_file: ticket.source_file.clone(),
        markdown,
        expected_revision: ticket.revision.clone(),
    };
    match client.save_source(input) {
        Ok(saved) => Ok(saved.revision),
        Err(reason) => {
            let reason = format!("{reason:#}");
            Err(if reason.contains(&SourceConflict.to_string()) {
                SaveError::Conflict
            } else {
                SaveError::Failed(reason)
            })
        }
    }
}

impl CastleApp {
    /// The note in the new view, if it opens in that.
    pub(in crate::ui) fn render_open_note(
        &self,
        library: &AppSnapshot,
        note: &CatalogNote,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !opens_unified(note, cx) {
            return None;
        }
        let open = self.open_note.as_ref();
        let open = open.filter(|open| open.note_id == note.id && open.epoch == library.epoch());
        let page = |content: AnyElement| {
            div()
                .debug_selector(|| "note-editor-page".into())
                .size_full()
                .flex()
                .justify_center()
                .bg(rgb(CANVAS))
                .child(
                    div()
                        .w_full()
                        .max_w(PAGE_WIDTH)
                        .px(self.metrics().reader_inset_x)
                        .pt(self.metrics().reader_inset_y)
                        .child(self.note_header(note))
                        .child(content),
                )
                .into_any_element()
        };
        Some(match open.map(|open| &open.state) {
            Some(State::Ready(ready)) => {
                if let Some(snapshot) = self.library_state.snapshot() {
                    ready.editor.update(cx, |editor, cx| {
                        editor.set_snapshot(snapshot, cx);
                    });
                }
                ready.editor.clone().into_any_element()
            }
            Some(State::Unreadable(reason)) => page(
                div()
                    .mt_5()
                    .text_sm()
                    .text_color(rgb(DANGER))
                    .child(format!("This note could not be opened. {reason}"))
                    .into_any_element(),
            ),
            Some(State::Loading) => page(div().into_any_element()),
            None => {
                let app = cx.weak_entity();
                let id = note.id.clone();
                cx.defer(move |cx| {
                    let _ = app.update(cx, |app, cx| app.open_note(id, cx));
                });
                page(div().into_any_element())
            }
        })
    }

    fn open_note(&mut self, note_id: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let epoch = client.epoch();
        if self.route != Route::Note(note_id.clone())
            || self
                .open_note
                .as_ref()
                .is_some_and(|open| open.note_id == note_id && open.epoch == epoch)
        {
            return;
        }
        if let Some(open) = &self.open_note
            && open.is_unsaved()
            && open.epoch == epoch
        {
            // Leaving saves first, so this should not happen. If it does, the
            // text is worth more than the page that was asked for.
            self.route = Route::Note(open.note_id.clone());
            self.save_open_note(cx);
            cx.notify();
            return;
        }
        self.open_note = Some(OpenNote {
            note_id: note_id.clone(),
            epoch,
            state: State::Loading,
        });
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let id = note_id.clone();
            let source = background
                .spawn(async move { client.read_source(id) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let is_waiting = this.open_note.as_ref().is_some_and(|open| {
                    open.note_id == note_id
                        && open.epoch == epoch
                        && matches!(open.state, State::Loading)
                });
                if is_waiting {
                    let state = match source {
                        Ok(source) => this.show_note(&source, cx),
                        Err(reason) => State::Unreadable(format!("{reason:#}")),
                    };
                    this.open_note = Some(OpenNote {
                        note_id,
                        epoch,
                        state,
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn show_note(&mut self, source: &SourceDocument, cx: &mut Context<Self>) -> State {
        let host = Host::new(
            cx.weak_entity(),
            source.note_id.clone(),
            source.source_file.clone(),
            self.library_state.snapshot().cloned(),
        );
        let editor = cx.new(|cx| NoteEditor::new(&source.markdown, host, cx));
        let events = cx.subscribe(&editor, |this, _, event, cx| match event {
            NoteEvent::Edited => {
                let now = cx.background_executor().now();
                if let Some(ready) = this.open_note.as_mut().and_then(OpenNote::ready) {
                    ready.saving.edited(now);
                    this.schedule_save(cx);
                }
            }
            NoteEvent::Left => this.save_open_note(cx),
        });
        State::Ready(Box::new(Ready {
            editor,
            saving: Saving::new(source),
            timer: None,
            then: None,
            _events: events,
        }))
    }

    /// Waits until the next save is due.
    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(ready) = self.open_note.as_mut().and_then(OpenNote::ready) else {
            return;
        };
        if ready.timer.is_some() {
            return;
        }
        let Some(due) = ready.saving.due() else {
            return;
        };
        let wait = cx
            .background_executor()
            .timer(due.saturating_duration_since(now));
        ready.timer = Some(cx.spawn(async move |this, cx| {
            wait.await;
            let _ = this.update(cx, |this, cx| {
                let now = cx.background_executor().now();
                let Some(ready) = this.open_note.as_mut().and_then(OpenNote::ready) else {
                    return;
                };
                ready.timer = None;
                // Typing has moved it since.
                if ready.saving.due().is_some_and(|due| due <= now) {
                    this.save_open_note(cx);
                } else {
                    this.schedule_save(cx);
                }
            });
        }));
    }

    /// Saves the open note now, if it has to be saved.
    pub(in crate::ui) fn save_open_note(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(open) = self.open_note.as_mut() else {
            return;
        };
        let (note_id, epoch) = (open.note_id.clone(), open.epoch);
        let Some(ready) = open.ready().filter(|_| client.epoch() == epoch) else {
            return;
        };
        let Some(ticket) = ready.saving.begin(now) else {
            return;
        };
        ready.timer = None;
        let editor = ready.editor.entity_id();
        let document = ready.editor.read(cx).document().clone();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let (ticket, result) = background
                .spawn(async move {
                    let result = write_note(&client, note_id, &ticket, &document);
                    (ticket, result)
                })
                .await;
            let _ = this.update(cx, |this, cx| this.note_saved(editor, ticket, result, cx));
        })
        .detach();
        // Shows that it is slow, if it is.
        let wait = cx.background_executor().timer(Duration::from_secs(1));
        cx.spawn(async move |this, cx| {
            wait.await;
            let _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    fn note_saved(
        &mut self,
        editor: EntityId,
        ticket: Ticket,
        result: Result<String, SaveError>,
        cx: &mut Context<Self>,
    ) {
        let ready = self.open_note.as_mut().and_then(OpenNote::ready);
        let Some(ready) = ready.filter(|ready| ready.editor.entity_id() == editor) else {
            return;
        };
        let revision = result.as_ref().ok().cloned();
        let seen = ready.saving.finish(ticket, result);
        if let (Some(revision), Some(open)) = (revision, &self.open_note) {
            let note_id = open.note_id.clone();
            self.update_note_placement(&note_id, &revision);
        }
        if seen == Seen::Look {
            self.check_open_note(cx);
        }
        self.go_on(cx);
        self.schedule_save(cx);
        cx.notify();
    }

    /// Returns whether nothing has to be saved before `then`. Otherwise it is
    /// saved, and `then` follows by itself. It does not if the save fails.
    pub(in crate::ui) fn save_then(&mut self, then: Leave, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.open_note.as_mut().filter(|open| open.is_unsaved()) else {
            return true;
        };
        if let Some(ready) = open.ready() {
            ready.then = Some(then);
        }
        self.save_open_note(cx);
        self.go_on(cx);
        cx.notify();
        false
    }

    /// Does what waited for the open note, or gives it up.
    fn go_on(&mut self, cx: &mut Context<Self>) {
        let Some(ready) = self.open_note.as_mut().and_then(OpenNote::ready) else {
            return;
        };
        if ready.then.is_none() || ready.saving.is_busy() {
            return;
        }
        let is_saved = !ready.saving.is_unsaved();
        if !is_saved && matches!(ready.saving.phase(), Phase::Quiet) {
            // Something was typed during the save.
            return self.save_open_note(cx);
        }
        let Some(then) = ready.then.take() else {
            return;
        };
        let window = ready.editor.read(cx).window;
        let app = cx.weak_entity();
        cx.defer(move |cx| {
            let act = |window: Option<&mut Window>, cx: &mut App| {
                let _ = app.update(cx, |app, cx| app.leave(then, is_saved, window, cx));
            };
            match window {
                Some(handle) => {
                    let _ = handle.update(cx, |_, window, cx| act(Some(window), cx));
                }
                None => act(None, cx),
            }
        });
    }

    fn leave(
        &mut self,
        then: Leave,
        is_saved: bool,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        match (then, window) {
            (Leave::Close { quit }, Some(window)) => {
                if !is_saved {
                    self.ask_to_discard(quit, window, cx);
                } else if self.prepare_window_close(quit, window, cx) {
                    app_menu::close_window(window, cx, quit);
                }
            }
            _ if !is_saved => {}
            (Leave::Navigate(navigation), window) => {
                if self.navigate_with_history(navigation, cx)
                    && let Some(window) = window
                {
                    self.focus_shell(window, cx);
                }
            }
            (Leave::Library(path), _) => self.begin_library_switch(path, cx),
            (Leave::Place(kind, note_id), Some(window)) => {
                self.begin_note_placement(kind, note_id, window, cx);
            }
            (Leave::SubmitPlacement, Some(window)) => self.submit_note_placement(window, cx),
            (Leave::Remove(note_id), Some(window)) => {
                self.confirm_note_removal(note_id, window, cx);
            }
            (_, None) => {}
        }
    }

    /// The last chance. Quitting does not wait for other threads.
    pub(in crate::ui) fn save_before_quitting(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let (Some(client), Some(open)) = (self.client.clone(), self.open_note.as_mut()) else {
            return;
        };
        let note_id = open.note_id.clone();
        let Some(ready) = open.ready() else {
            return;
        };
        if let Some(ticket) = ready.saving.begin(now) {
            let document = ready.editor.read(cx).document().clone();
            let result = write_note(&client, note_id, &ticket, &document);
            ready.saving.finish(ticket, result);
        }
    }

    /// Reads the open note's file again, as something may have changed it.
    pub(in crate::ui) fn check_open_note(&mut self, cx: &mut Context<Self>) {
        let (Some(client), Some(open)) = (self.client.clone(), self.open_note.as_mut()) else {
            return;
        };
        let (note_id, epoch) = (open.note_id.clone(), open.epoch);
        let Some(ready) = open.ready().filter(|_| client.epoch() == epoch) else {
            return;
        };
        let editor = ready.editor.entity_id();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let found = background
                .spawn(async move { client.read_source(note_id).ok() })
                .await;
            let _ = this.update(cx, |this, cx| {
                let ready = this.open_note.as_mut().and_then(OpenNote::ready);
                let Some(ready) = ready.filter(|ready| ready.editor.entity_id() == editor) else {
                    return;
                };
                match ready.saving.seen(found) {
                    Seen::TakeIn(theirs) => {
                        ready.editor.update(cx, |editor, cx| {
                            editor.take_in(&theirs.markdown, cx);
                        });
                    }
                    Seen::Look => this.check_open_note(cx),
                    Seen::Nothing | Seen::Asks => {}
                }
                this.go_on(cx);
                this.schedule_save(cx);
                cx.notify();
            });
        })
        .detach();
    }
}
