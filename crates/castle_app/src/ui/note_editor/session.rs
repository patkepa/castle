//! The open note: reading it, saving it, and following its file.

use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::Duration,
};

use castle_runtime::{
    AppSnapshot, CatalogNote, DrawingChange, DrawingFile, DrawingPage, EditorState, LibraryClient,
    NoteCaret, NoteDocument, NoteForm, Position, SaveSourceInput, Selection, SessionEpoch,
    SourceConflict, SourceDocument,
};
use gpui::{
    AnyElement, App, Context, Entity, EntityId, Subscription, Task, Window, div, prelude::*, rgb,
};

use super::{
    Host, NoteEditor, NoteEvent, Opening, PAGE_WIDTH,
    bar::Choice,
    saving::{Phase, SaveError, Saving, Seen, Ticket},
};
use crate::{
    route::Route,
    theme::*,
    ui::{
        CastleApp, Navigation, app_menu, markdown_help, note_placement::PlacementKind,
        route_history::PagePosition,
    },
};

pub(in crate::ui) struct OpenNote {
    note_id: String,
    epoch: SessionEpoch,
    state: State,
}

/// Both ends of the selection use block indices because IDs belong to one editor.
#[derive(Clone)]
pub(in crate::ui) struct NotePosition {
    scroll: gpui::ListOffset,
    revision: String,
    empty_paragraphs: Vec<usize>,
    anchor: NoteCaret,
    head: NoteCaret,
}

/// What waits for the open note to be saved.
pub(in crate::ui) enum Leave {
    Navigate(Navigation),
    PhoneResults,
    EditSource(String),
    Form(NoteForm),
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
    /// Exact text at saving.revision, even if we typed during that save.
    base: Arc<String>,
    saving: Saving,
    writing: Option<Arc<Write>>,
    checking: Option<Task<()>>,
    /// Waits for the next save that is due by itself.
    timer: Option<Task<()>>,
    then: Option<Leave>,
    /// Why the last choice in the bar did not work.
    problem: Option<String>,
    /// A copy of the note is on its way.
    is_copying: bool,
    /// The note has to be saved when no ink is on its way any more, so that
    /// the ink which its text moves is not overtaken.
    saves_after_ink: bool,
    /// The ink in the file has not been looked at since it may have changed.
    ink_unseen: bool,
    _events: Subscription,
    _presence: Subscription,
}

/// Quitting can run before the background task even starts. Either caller
/// can finish the write, but the revision is only committed once.
struct Write {
    ticket: Ticket,
    document: NoteDocument,
    /// Ink that the text has moved, or that was drawn since it was saved.
    ink: DrawingChange,
    result: OnceLock<Written>,
}

impl Write {
    fn finish(&self, client: &LibraryClient, id: String) -> Written {
        self.result
            .get_or_init(|| write_note(client, id, &self.ticket, &self.document, &self.ink))
            .clone()
    }
}

#[derive(Clone)]
pub(super) struct Written {
    /// The new revision.
    pub(super) text: Result<String, SaveError>,
    markdown: Option<Arc<String>>,
    /// Why the ink could not be saved with the text.
    pub(super) ink_problem: Option<String>,
}

impl Ready {
    fn show(
        &mut self,
        version: SourceDocument,
        shared: bool,
        merged: Option<&str>,
        cx: &mut Context<CastleApp>,
    ) {
        self.base = Arc::new(version.markdown);
        self.editor.update(cx, |editor, cx| {
            editor.take_in(&self.base, shared, merged, cx);
        });
    }

    fn merge_typing(&mut self, cx: &mut Context<CastleApp>) {
        let Phase::Changed(theirs) = self.saving.phase() else {
            return;
        };
        let editor = self.editor.read(cx);
        // Avoid interrupting marked text, moving unfiled ink, or diffing
        // very large documents on the UI thread. Keep the review choices.
        const LIMIT: usize = 256 * 1024;
        if editor.composing.is_some()
            || editor.ink.on()
            || !editor.ink_change().is_empty()
            || self.base.len() > LIMIT
            || theirs.markdown.len() > LIMIT
        {
            return;
        }
        let Ok(ours) = editor.document().try_write() else {
            return;
        };
        if ours.len() > LIMIT {
            return;
        }
        let Some(merged) = castle_runtime::merge_markdown(&self.base, &ours, &theirs.markdown)
        else {
            return;
        };
        let pending = (merged != theirs.markdown).then_some(merged.as_str());
        if let Some(version) = self.saving.use_theirs() {
            self.show(version, true, pending, cx);
            if pending.is_some() {
                self.saving.edited(cx.background_executor().now());
            }
        }
    }

    fn ink_written(&self, ink: &DrawingChange, written: &Written, cx: &mut Context<CastleApp>) {
        if written.text.is_ok() && written.ink_problem.is_none() {
            self.editor.update(cx, |editor, _| editor.ink_filed(ink));
        }
    }

    fn use_theirs(&mut self, shared: bool, cx: &mut Context<CastleApp>) {
        if let Some(theirs) = self.saving.use_theirs() {
            self.show(theirs, shared, None, cx);
        }
    }
}

impl NoteEditor {
    fn note_caret(&self, at: Position, upstream: bool) -> Option<NoteCaret> {
        Some(NoteCaret {
            block: self.document().index_of(at.block)?,
            cell: at.cell,
            offset: at.offset,
            upstream,
        })
    }

    fn restore_position(&mut self, position: &NotePosition, revision: &str) {
        if position.scroll.item_ix < self.list.item_count() {
            self.list.scroll_to(position.scroll);
        }
        if position.revision == revision
            && let Some(head) = self.resolve_caret(position.head)
        {
            let anchor = self.resolve_caret(position.anchor).unwrap_or(head);
            self.state.select(Selection {
                anchor: anchor.position,
                head: head.position,
            });
            self.upstream = head.upstream;
        }
    }
}

impl OpenNote {
    pub(in crate::ui) fn live_caret(&self, id: &str, cx: &App) -> Option<NoteCaret> {
        let editor = self.editor()?.read(cx);
        if self.note_id != id || !editor.sharing_caret || editor.composing.is_some() {
            return None;
        }
        editor.note_caret(editor.state.selection().head, editor.upstream)
    }

    pub(in crate::ui) fn refresh_connections(&self, cx: &mut App) {
        if let Some(editor) = self.editor() {
            editor.update(cx, |editor, cx| {
                if editor.connections_below {
                    let end = editor.list.item_count();
                    editor
                        .list
                        .remeasure_items(super::HEADER_ROWS + editor.rows.len()..end);
                    cx.notify();
                }
            });
        }
    }

    pub(in crate::ui) fn position(&self, cx: &App) -> Option<NotePosition> {
        let State::Ready(ready) = &self.state else {
            return None;
        };
        let editor = ready.editor.read(cx);
        let selection = editor.state.selection();
        Some(NotePosition {
            scroll: editor.list.logical_scroll_top(),
            revision: ready.saving.revision().to_owned(),
            empty_paragraphs: editor.state.empty_paragraphs(),
            anchor: editor.note_caret(selection.anchor, false)?,
            head: editor.note_caret(selection.head, editor.upstream)?,
        })
    }

    #[cfg(target_os = "macos")]
    pub(in crate::ui) fn scroll_by(&self, distance: gpui::Pixels, cx: &mut App) {
        if let Some(editor) = self.editor() {
            editor.update(cx, |editor, cx| {
                editor.list.scroll_by(distance);
                cx.notify();
            });
        }
    }

    pub(super) fn is_note(&self, note_id: &str) -> bool {
        self.note_id == note_id
    }

    fn ready(&mut self) -> Option<&mut Ready> {
        match &mut self.state {
            State::Ready(ready) => Some(ready),
            _ => None,
        }
    }

    pub(in crate::ui) fn is_unsaved(&self) -> bool {
        matches!(&self.state, State::Ready(ready) if ready.saving.is_unsaved())
    }

    pub(super) fn editor(&self) -> Option<&Entity<NoteEditor>> {
        match &self.state {
            State::Ready(ready) => Some(&ready.editor),
            _ => None,
        }
    }
}

/// Only Markdown files in the project can be edited in place.
pub(in crate::ui) fn editable_in_place(note: &CatalogNote) -> bool {
    note.content_path != markdown_help::CONTENT_PATH && note.source_file.ends_with(".md")
}

/// Writes a note and its ink in one step, off the main thread.
pub(super) fn write_note(
    client: &LibraryClient,
    note_id: String,
    ticket: &Ticket,
    document: &NoteDocument,
    ink: &DrawingChange,
) -> Written {
    let markdown = match document.try_write() {
        Ok(markdown) => markdown,
        Err(markdown) if ticket.is_forced => markdown,
        Err(_) => {
            return Written {
                text: Err(SaveError::Unfaithful),
                markdown: None,
                ink_problem: None,
            };
        }
    };
    let input = SaveSourceInput {
        note_id,
        source_file: ticket.source_file.clone(),
        markdown,
        expected_revision: ticket.revision.clone(),
    };
    let mut saved = client.save_note(input.clone(), ink.clone());
    let mut ink_problem = None;
    if let Err(reason) = &saved
        && !ink.is_empty()
        && !reason.is::<SourceConflict>()
    {
        // The text is not lost because of ink that cannot be saved.
        let reason = format!("{reason:#}");
        saved = client.save_source(input.clone());
        ink_problem = saved.is_ok().then_some(reason);
    }
    let text = match saved {
        Ok(saved) => Ok(saved.revision),
        Err(reason) if reason.is::<SourceConflict>() => Err(SaveError::Conflict),
        Err(reason) => Err(SaveError::Failed(format!("{reason:#}"))),
    };
    let markdown = text.is_ok().then(|| Arc::new(input.markdown));
    Written {
        text,
        markdown,
        ink_problem,
    }
}

impl CastleApp {
    pub(in crate::ui) fn reveal_search_passage(&mut self, query: String, cx: &mut Context<Self>) {
        if let Some(editor) = self.open_note.as_ref().and_then(OpenNote::editor) {
            editor.update(cx, |editor, cx| editor.jump_to_passage(&query, cx));
        } else {
            self.history_mut()
                .set_position(PagePosition::Passage(query));
        }
    }

    /// Leave built-in documents and unsupported formats to the reader.
    pub(in crate::ui) fn render_open_note(
        &self,
        library: &AppSnapshot,
        note: &CatalogNote,
        heading: Option<&str>,
        beside: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !editable_in_place(note) {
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
                ready.editor.update(cx, |editor, cx| {
                    let below = !beside;
                    if editor.connections_below != below {
                        editor.connections_below = below;
                        editor.sync_footer_rows();
                        cx.notify();
                    }
                    if let Some(anchor) = heading {
                        editor.jump_to(anchor, cx);
                    }
                });
                self.render_ready_note(ready, cx)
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
                    let _ = app.update(cx, |app, cx| app.open_note(id, false, cx));
                });
                page(div().into_any_element())
            }
        })
    }

    /// A note that is gone from the library, while its text is still here.
    pub(in crate::ui) fn render_deleted_note(
        &self,
        note_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.open_note.as_ref()?;
        match &open.state {
            State::Ready(ready) if open.note_id == note_id && open.is_unsaved() => {
                Some(self.render_ready_note(ready, cx))
            }
            _ => None,
        }
    }

    fn render_ready_note(&self, ready: &Ready, cx: &mut Context<Self>) -> AnyElement {
        if let Some(snapshot) = self.library_state.snapshot() {
            ready.editor.update(cx, |editor, cx| {
                let peers = self
                    .project_cloud
                    .peers
                    .iter()
                    .filter_map(|peer| {
                        if let castle_runtime::LiveView::Note {
                            id,
                            caret: Some(at),
                        } = &peer.view
                            && *id == editor.host.note_id
                        {
                            Some((*at, peer.label.clone()))
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>();
                if editor.peers != peers {
                    editor.peers = peers;
                    cx.notify();
                }
                editor.set_snapshot(snapshot, cx);
            });
        }
        let saving = &ready.saving;
        let is_slow = saving.is_slow(cx.background_executor().now());
        let bar = self.render_note_bar(
            saving.phase(),
            ready.problem.as_deref(),
            ready.is_copying,
            cx,
        );
        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .children(bar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(ready.editor.clone())
                    .when(is_slow, |page| {
                        page.child(
                            div()
                                .debug_selector(|| "note-saving".into())
                                .absolute()
                                .top_2()
                                .right_4()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child("Saving…"),
                        )
                    }),
            )
            .into_any_element()
    }

    /// Does what was chosen in the bar.
    pub(super) fn choose_for_note(&mut self, choice: Choice, cx: &mut Context<Self>) {
        let Some(ready) = self.open_note.as_mut().and_then(OpenNote::ready) else {
            return;
        };
        ready.problem = None;
        match choice {
            Choice::TryAgain => self.save_open_note(cx),
            Choice::SaveAnyway => {
                ready.saving.save_anyway();
                self.save_open_note(cx);
            }
            Choice::KeepMine => {
                if let Phase::Changed(theirs) = ready.saving.phase() {
                    ready.base = Arc::new(theirs.markdown.clone());
                }
                ready.saving.keep_mine();
                self.save_open_note(cx);
            }
            Choice::UseTheirs => {
                ready.use_theirs(self.project_cloud.linked(), cx);
                self.check_open_note(cx);
            }
            Choice::KeepBoth | Choice::SaveAsNew => self.copy_open_note(choice, cx),
            Choice::Discard => {
                self.open_note = None;
                self.navigate(Route::library_root(), cx);
            }
        }
        cx.notify();
    }

    /// Saves the open note's text as another note.
    fn copy_open_note(&mut self, choice: Choice, cx: &mut Context<Self>) {
        let (Some(client), Some(ready)) = (
            self.client.clone(),
            self.open_note.as_mut().and_then(OpenNote::ready),
        ) else {
            return;
        };
        if std::mem::replace(&mut ready.is_copying, true) {
            return;
        }
        let editor = ready.editor.entity_id();
        let edits = ready.saving.edits();
        let source_file = ready.saving.source_file().to_owned();
        let document = ready.editor.read(cx).document().clone();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let copy = background
                .spawn(async move {
                    let markdown = document.try_write().map_err(|_| anyhow::anyhow!(
                        "A copy would reopen with different formatting. Your edits are still here."
                    ))?;
                    client.save_copy(source_file, markdown)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let ready = this.open_note.as_mut().and_then(OpenNote::ready);
                let Some(ready) = ready.filter(|ready| ready.editor.entity_id() == editor) else {
                    return;
                };
                ready.is_copying = false;
                match copy {
                    Err(reason) => ready.problem = Some(format!("{reason:#}")),
                    // What was typed since is not in the copy, so the bar stays.
                    Ok(copy) if ready.saving.edits() != edits => {
                        ready.problem = Some(format!(
                            "What you had before the last edits is in {}.",
                            copy.source_file
                        ));
                    }
                    Ok(copy) if choice == Choice::KeepBoth => {
                        ready.use_theirs(this.project_cloud.linked(), cx);
                        this.check_open_note(cx);
                        let message = format!("Your version is saved as {}.", copy.source_file);
                        this.show_context_feedback(message, cx);
                    }
                    Ok(copy) => {
                        this.open_note = None;
                        this.navigate(Route::Note(copy.note_id), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui) fn open_created_note(&mut self, note_id: String, cx: &mut Context<Self>) {
        self.navigate(Route::Note(note_id.clone()), cx);
        self.open_note(note_id, true, cx);
    }

    fn open_note(&mut self, note_id: String, created: bool, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let epoch = client.epoch();
        if self.editor.is_some()
            || self.route != Route::Note(note_id.clone())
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
                .spawn(async move {
                    let source = client.read_source(id.clone())?;
                    let ink = client.drawings(DrawingPage::Note(id));
                    let state = EditorState::for_note(&source.markdown, &source.source_file);
                    anyhow::Ok((source, state, ink))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let is_waiting = this.open_note.as_ref().is_some_and(|open| {
                    open.note_id == note_id
                        && open.epoch == epoch
                        && matches!(open.state, State::Loading)
                });
                if is_waiting {
                    let state = match source {
                        Ok((source, state, ink)) => {
                            let ink = ink.unwrap_or_else(|reason| {
                                this.show_context_feedback(format!("{reason:#}"), cx);
                                DrawingFile::default()
                            });
                            this.show_note(&source, state, &ink, created, cx)
                        }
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

    fn show_note(
        &mut self,
        source: &SourceDocument,
        state: EditorState,
        ink: &DrawingFile,
        created: bool,
        cx: &mut Context<Self>,
    ) -> State {
        let host = Host::new(
            cx.weak_entity(),
            source.note_id.clone(),
            source.source_file.clone(),
            self.library_state.snapshot().cloned(),
        );
        let editor = cx.new(|cx| {
            // Rendering consumes pending_heading before the async read
            // finishes. The committed destination still has the anchor.
            let destination = self.history().current();
            let position = self.history().position().filter(|_| {
                !created
                    && destination.heading.is_none()
                    && matches!(&destination.route, Route::Note(id) if id == &source.note_id)
            });
            let state = match position {
                Some(PagePosition::Note(saved)) if saved.revision == source.revision => {
                    state.with_empty_paragraphs(&saved.empty_paragraphs)
                }
                _ => state,
            };
            let mut editor = NoteEditor::from_state(state, host, cx);
            editor.show_ink(ink, cx);
            editor.pen.borrow(self.brick.clone());
            editor.opening = if created {
                Opening::Write
            } else if self.policy().requests_virtual_keyboard {
                Opening::Read
            } else {
                Opening::Continue
            };
            if destination.route == self.route
                && let Some(anchor) = &destination.heading
            {
                editor.jump_to(anchor, cx);
            } else if let Some(PagePosition::Note(saved)) = position {
                editor.restore_position(saved, &source.revision);
            } else if let Some(PagePosition::Passage(query)) = position {
                editor.jump_to_passage(query, cx);
            }
            editor
        });
        let events = cx.subscribe(&editor, |this, _, event, cx| match event {
            NoteEvent::Edited | NoteEvent::Undo | NoteEvent::Redo => {
                let now = cx.background_executor().now();
                if let Some(ready) = this.open_note.as_mut().and_then(OpenNote::ready) {
                    ready.saving.edited(now);
                    this.schedule_save(cx);
                }
            }
            NoteEvent::Drew => this.save_note_ink(cx),
            NoteEvent::Left => this.save_open_note(cx),
            // Nothing says when another program writes the file.
            NoteEvent::Returned => this.check_open_note(cx),
        });
        let presence = cx.observe(&editor, |app, _, cx| {
            app.save_ink_styles(cx);
            app.schedule_presence(cx);
        });
        State::Ready(Box::new(Ready {
            editor,
            base: Arc::new(source.markdown.clone()),
            saving: Saving::new(source),
            writing: None,
            checking: None,
            timer: None,
            then: None,
            problem: None,
            is_copying: false,
            saves_after_ink: false,
            ink_unseen: false,
            _events: events,
            _presence: presence,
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
        let Some(due) = ready.saving.due_for(self.project_cloud.linked()) else {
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
                if ready
                    .saving
                    .due_for(this.project_cloud.linked())
                    .is_some_and(|due| due <= now)
                {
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
        if self.ink_saves.pending() {
            ready.saves_after_ink = true;
            return;
        }
        let Some(ticket) = ready.saving.begin(now) else {
            return;
        };
        ready.timer = None;
        let editor = ready.editor.entity_id();
        let write = Arc::new(Write {
            ticket,
            document: ready.editor.read(cx).document().clone(),
            ink: ready.editor.read(cx).ink_change(),
            result: OnceLock::new(),
        });
        ready.writing = Some(write.clone());
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move { write.finish(&client, note_id) })
                .await;
            let _ = this.update(cx, |this, cx| this.note_saved(editor, result, cx));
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

    fn note_saved(&mut self, editor: EntityId, written: Written, cx: &mut Context<Self>) {
        let ready = self.open_note.as_mut().and_then(OpenNote::ready);
        let Some(ready) = ready.filter(|ready| ready.editor.entity_id() == editor) else {
            return;
        };
        let Some(write) = ready.writing.take() else {
            return;
        };
        ready.ink_written(&write.ink, &written, cx);
        if let Some(markdown) = written.markdown {
            ready.base = markdown;
        }
        let result = written.text;
        // A read already in flight may have observed the previous revision.
        // Cancel its callback and ask again after the write.
        let check_again = ready.checking.take().is_some()
            || std::mem::take(&mut ready.ink_unseen)
            || matches!(result, Err(SaveError::Failed(_)));

        let revision = result.as_ref().ok().cloned();
        let seen = ready.saving.finish(write.ticket.clone(), result);
        if let (Some(revision), Some(open)) = (revision, &self.open_note) {
            let note_id = open.note_id.clone();
            self.update_note_placement(&note_id, &revision);
        }
        if let (Some(reason), Some(open)) = (written.ink_problem, &self.open_note) {
            let note_id = open.note_id.clone();
            let message = format!("Castle could not save the drawing. {reason}");
            self.reload_note_ink(&note_id, message, cx);
        }
        if check_again || seen == Seen::Look {
            self.check_open_note(cx);
        }
        // Drawn while the text was being saved.
        self.save_note_ink(cx);
        self.go_on(cx);
        self.schedule_save(cx);
        cx.notify();
    }

    /// Whether the open note has to be saved, and whether its file has to be
    /// read, now that no ink is on its way.
    pub(super) fn take_waiting_for_ink(&mut self) -> (bool, bool) {
        let ready = self.open_note.as_mut().and_then(OpenNote::ready);
        ready.map_or((false, false), |ready| {
            let check = !ready.saving.is_unsaved() && std::mem::take(&mut ready.ink_unseen);
            (std::mem::take(&mut ready.saves_after_ink), check)
        })
    }

    /// The open note, if its file has the text that is on the screen.
    pub(super) fn saved_note(&self) -> Option<(String, Entity<NoteEditor>)> {
        let open = self.open_note.as_ref()?;
        let State::Ready(ready) = &open.state else {
            return None;
        };
        let is_current = self.client.as_ref()?.epoch() == open.epoch;
        let is_saved = !ready.saving.is_unsaved() && ready.writing.is_none();
        (is_current && is_saved).then(|| (open.note_id.clone(), ready.editor.clone()))
    }

    pub(super) fn open_note_form(
        &mut self,
        form: NoteForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.save_then(Leave::Form(form), cx) {
            return;
        }
        let Route::Note(id) = self.route.clone() else {
            return;
        };
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        match form {
            NoteForm::Person => {
                let Some(note) = library.note_by_id(&id) else {
                    return;
                };
                let title = note.title.clone();
                self.navigate(Route::RelationshipGraph, cx);
                if self.route == Route::RelationshipGraph && self.open_person_profile(&id, cx) {
                    self.open_person_editor(id, title, window, cx);
                }
            }
            NoteForm::Task => {
                // The task form takes its revision from the catalog. A save
                // can finish before its ContentChanged event reaches the UI.
                // check_open_note resumes this action when that event arrives.
                if let Some(ready) = self.open_note.as_mut().and_then(OpenNote::ready)
                    && library
                        .task_source_revision(&id)
                        .is_some_and(|revision| revision != ready.saving.revision())
                {
                    ready.then = Some(Leave::Form(form));
                    return;
                }
                let Some(task) = library.tasks.iter().find(|task| task.note_id == id) else {
                    return;
                };
                let task_id = task.id.clone();
                self.show_task_in_tasks(&task_id, window, cx);
                if self.route.is_tasks() {
                    self.open_task_form(Some(&task_id), window, cx);
                }
            }
            NoteForm::Event => {
                let Some(event) = library
                    .calendar_events
                    .iter()
                    .find(|event| event.note_id == id)
                else {
                    return;
                };
                self.navigate(
                    Route::Calendar {
                        date: event.date.parse().ok(),
                        event: Some(id),
                    },
                    cx,
                );
            }
        }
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
            (Leave::PhoneResults, Some(window)) => {
                if self.returning_to_results() {
                    self.phone_back(window, cx);
                }
            }
            (Leave::Navigate(navigation), window) => {
                if self.navigate_with_history(navigation, cx)
                    && let Some(window) = window
                {
                    self.focus_shell(window, cx);
                }
            }
            (Leave::EditSource(note_id), Some(window)) => {
                if self.route == Route::Note(note_id) {
                    self.start_editing(window, cx);
                }
            }
            (Leave::Library(path), _) => self.begin_library_switch(path, cx),
            (Leave::Form(form), Some(window)) => self.open_note_form(form, window, cx),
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
        self.ink_saves.finish();
        if self.allow_close {
            return;
        }
        let now = cx.background_executor().now();
        let (Some(client), Some(open)) = (self.client.clone(), self.open_note.as_mut()) else {
            return;
        };
        if client.epoch() != open.epoch {
            return;
        }
        let note_id = open.note_id.clone();
        let Some(ready) = open.ready() else {
            return;
        };
        if let Some(write) = ready.writing.take() {
            let written = write.finish(&client, note_id.clone());
            ready.ink_written(&write.ink, &written, cx);
            ready.saving.finish(write.ticket.clone(), written.text);
        }
        if let Some(ticket) = ready.saving.begin(now) {
            let editor = ready.editor.read(cx);
            let ink = editor.ink_change();
            let written = write_note(&client, note_id.clone(), &ticket, editor.document(), &ink);
            ready.ink_written(&ink, &written, cx);
            ready.saving.finish(ticket, written.text);
        }
        // Drawn while the text was being saved.
        let ink = ready.editor.read(cx).ink_change();
        if !ready.saving.is_unsaved() && !ink.is_empty() {
            let _ = client.edit_drawings(DrawingPage::Note(note_id), ink);
        }
    }

    /// Takes in ink that was read with the text of `revision`. Its blocks can
    /// be told by their number only while that is the text on the screen.
    fn see_ink(
        &mut self,
        ink: anyhow::Result<DrawingFile>,
        revision: Option<String>,
        ink_version: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let ready = self.open_note.as_mut().and_then(OpenNote::ready);
        let (Some(ready), Ok(ink)) = (ready, ink) else {
            return;
        };
        let is_same_text = !ready.saving.is_unsaved()
            && ready.writing.is_none()
            && revision.as_deref() == Some(ready.saving.revision());
        if !is_same_text || self.ink_saves.pending() {
            ready.ink_unseen = true;
            return;
        }
        if ink_version != Some(self.ink_saves.version()) {
            // Something was drawn and saved since.
            return self.check_open_note(cx);
        }
        ready
            .editor
            .update(cx, |editor, cx| editor.merge_ink(&ink, cx));
        // An outside change of the text can have moved ink.
        self.save_note_ink(cx);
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
        let path = self
            .library_state
            .snapshot()
            .map(|library| library.library_root().join(ready.saving.source_file()));
        // What is read while ink is being saved may be older than that ink.
        let ink_version = (!self.ink_saves.pending()).then(|| self.ink_saves.version());
        ready.ink_unseen = false;
        let background = cx.background_executor().clone();
        // Replacing the task cancels the previous callback. Older reads must
        // never roll the page back, even if they complete out of order.
        ready.checking = Some(cx.spawn(async move |this, cx| {
            let id = note_id.clone();
            let (found, missing, ink) = background
                .spawn(async move {
                    let found = client.read_source(id.clone());
                    let ink = client.drawings(DrawingPage::Note(id));
                    let missing = found.is_err()
                        && path.is_some_and(|path| matches!(path.try_exists(), Ok(false)));
                    (found, missing, ink)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let library = this.library_state.snapshot();
                let is_there = library.is_some_and(|it| it.note_by_id(&note_id).is_some());
                let ready = this.open_note.as_mut().and_then(OpenNote::ready);
                let Some(ready) = ready.filter(|ready| ready.editor.entity_id() == editor) else {
                    return;
                };
                ready.checking = None;
                let revision = found.as_ref().ok().map(|found| found.revision.clone());
                let seen = match found {
                    Ok(found) => ready.saving.seen(Some(found)),
                    Err(_) if !is_there || missing => ready.saving.seen(None),
                    Err(reason) => {
                        ready.saving.unreadable(format!("{reason:#}"));
                        Seen::Nothing
                    }
                };
                let shared = this.project_cloud.linked();
                match seen {
                    Seen::TakeIn(theirs) => ready.show(theirs, shared, None, cx),
                    Seen::Asks if shared => ready.merge_typing(cx),
                    Seen::Look => this.check_open_note(cx),
                    Seen::Nothing | Seen::Asks => {}
                }
                this.see_ink(ink, revision, ink_version, cx);
                this.go_on(cx);
                this.schedule_save(cx);
                cx.notify();
            });
        }));
    }
}
