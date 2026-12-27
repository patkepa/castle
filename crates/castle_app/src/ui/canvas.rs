mod elements;
mod frame;
mod structured;
mod structured_ink;
mod task_cards;
mod task_relations;
mod text_raster;
pub(crate) use text_raster::CanvasTextRaster;
mod text;
pub(super) use text::CanvasText;
mod arrows;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
mod browser;
mod card_scale;
mod card_view;
mod cards;
mod collaboration;
mod connections;
mod context_menu;
mod drawing;
mod edge_path;
mod edges;
mod find;
pub(super) mod geometry;
mod gestures;
mod guides;
#[cfg(test)]
mod interaction_tests;
#[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
mod magnify;
#[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
pub(super) use magnify::listen as listen_magnify;
mod map_card;
mod markdown;
mod media;
mod model;
mod motion;
mod pdf;
mod ports;
mod rename;
#[cfg(test)]
mod render_tests;
mod resize;
mod selection;
mod sidebar;
mod spatial;
mod standalone;
mod surface;
mod view;
pub(super) mod viewport;
mod web_preview;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    time::Duration,
};

use castle_runtime::{
    CanvasDocument, CanvasEdge, CanvasNode, CanvasNodeKind, JsonCanvas, ManagedCanvas,
    canvas_file_name,
};
use gpui::{
    App, Context, Div, Entity, Focusable, ScrollHandle, Stateful, Window, div, prelude::*, rgb,
};

use super::{
    CastleApp,
    note_editor::{FieldInput, NoteEditor, NoteEvent},
    route_history::Navigation,
    text_input::{TextInput, TextInputKind},
};
use crate::{route::Route, theme::*};
use gestures::Drag;
use gestures::PlacementTool;
pub(super) use view::board_title;
pub(super) use viewport::Board;
use viewport::CanvasViewport;
use web_preview::WebPreviews;

pub(super) struct CanvasState {
    files: Vec<ManagedCanvas>,
    views: HashMap<viewport::Board, viewport::SavedView>,
    catalog_started: bool,
    catalog_changed: bool,
    catalog_failed: bool,
    restore_pending: bool,
    loading: bool,
    opening: bool,
    importing: bool,
    active: Option<OpenCanvas>,
    creating: bool,
    name: Entity<TextInput>,
    error: Option<String>,
    /// Why the last edit to a task on the board failed.
    task_error: Option<String>,
    confirm_reload: bool,
}

struct OpenCanvas {
    document: CanvasDocument,
    synced: collaboration::SyncedBoard,
    local_path: Option<PathBuf>,
    change: u64,
    saved: u64,
    saving: bool,
    after_save: Option<AfterSave>,
    selected: HashSet<String>,
    selected_edge: Option<String>,
    value: Option<FieldInput>,
    viewport: CanvasViewport,
    motion: motion::CanvasMotion,
    spatial: std::cell::RefCell<spatial::SpatialIndex>,
    min_zoom: f64,
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
    browsers: HashMap<String, std::rc::Rc<browser::Browser>>,
    web_previews: WebPreviews,
    pdfs: std::cell::RefCell<HashMap<String, pdf::Reading>>,
    markdown: std::cell::RefCell<markdown::MarkdownCache>,
    scroll: ScrollHandle,
    drag: Option<Drag>,
    gesture: Option<gestures::SurfaceGesture>,
    map_zoom: map_card::ZoomState,
    tool: Option<PlacementTool>,
    drawing: drawing::Drawing,
    connection: connections::Connection,
    /// The point by a card's side that the pointer came close to.
    port: Option<connections::Source>,
    /// The task card under the pointer.
    hovered: Option<String>,
    /// The editor open on a task card.
    task_menu: Option<task_cards::menu::TaskMenu>,
    /// The task card lit by a status chosen on it, while the light fades.
    pulse: Option<task_cards::face::Pulse>,
    /// What an arrow between two tasks can mean, while it is being chosen.
    relation_menu: Option<task_relations::menu::RelationMenu>,
    /// The plain arrow that becomes the relation just asked for.
    relating: Option<String>,
    card_dialog: Option<cards::CardDialog>,
    picker: Option<elements::Picker>,
    live: Option<elements::Live>,
    form: Option<elements::Form>,
    widget_cache: std::cell::RefCell<HashMap<String, elements::Resolved<'static>>>,
    document_menu: bool,
    details_open: bool,
    /// The board's title while it is edited, and until its file follows.
    rename: Option<rename::Rename>,
    inline_text: bool,
    typing_batch: Option<usize>,
    find: Option<find::CanvasFind>,
    initial_fit: bool,
    space_pan: bool,
    /// Finger panning and its fling, on iPhone and iPad.
    touch: super::surface_touch::SurfaceTouch,
    focus: gpui::FocusHandle,
    blur: Option<gpui::Subscription>,
    activation: Option<gpui::Subscription>,
    autosave: Option<gpui::Task<()>>,
    undo: VecDeque<JsonCanvas>,
    redo: Vec<JsonCanvas>,
}

impl CanvasState {
    pub(super) fn zoom(&self) -> f64 {
        self.active
            .as_ref()
            .map_or(1., |active| active.viewport.zoom)
    }

    pub(super) fn new(cx: &mut Context<CastleApp>) -> Self {
        let name = cx.new(|cx| {
            TextInput::new(
                cx,
                TextInputKind::FormField("create-canvas-name"),
                "Canvas name",
            )
        });
        cx.observe(&name, |_, _, cx| cx.notify()).detach();
        Self {
            files: Vec::new(),
            views: HashMap::new(),
            catalog_started: false,
            catalog_changed: false,
            catalog_failed: false,
            restore_pending: true,
            loading: false,
            opening: false,
            importing: false,
            active: None,
            creating: false,
            name,
            error: None,
            task_error: None,
            confirm_reload: false,
        }
    }

    pub(super) fn reset(&mut self, cx: &mut Context<CastleApp>) {
        self.files.clear();
        self.views.clear();
        self.catalog_started = false;
        self.catalog_changed = false;
        self.catalog_failed = false;
        self.restore_pending = true;
        self.loading = false;
        self.opening = false;
        self.importing = false;
        self.active = None;
        self.creating = false;
        self.name.update(cx, |input, cx| input.clear(cx));
        self.error = None;
        self.task_error = None;
        self.confirm_reload = false;
    }

    /// Shows why an edit to a task failed, or clears it after one succeeds.
    pub(super) fn report_task_error(&mut self, error: Option<String>) {
        if error.is_some()
            && let Some(active) = &mut self.active
        {
            active.relating = None;
        }
        self.task_error = error;
    }
}

impl OpenCanvas {
    fn new(
        document: CanvasDocument,
        local_path: Option<PathBuf>,
        focus: gpui::FocusHandle,
    ) -> Self {
        let drawing = drawing::Drawing::new(&document.data);
        let viewport = CanvasViewport::fit_to(
            document
                .data
                .nodes
                .iter()
                .map(geometry::Rect::from)
                .chain(drawing.bounds()),
            740.,
            510.,
        );
        Self {
            drawing,
            synced: collaboration::SyncedBoard::new(&document, local_path.is_none()),
            document,
            local_path,
            focus,
            blur: None,
            activation: None,
            change: 0,
            saved: 0,
            saving: false,
            after_save: None,
            selected: HashSet::new(),
            selected_edge: None,
            value: None,
            viewport,
            motion: Default::default(),
            spatial: Default::default(),
            min_zoom: viewport.zoom.min(0.25),
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
            browsers: Default::default(),
            web_previews: WebPreviews::default(),
            pdfs: Default::default(),
            markdown: Default::default(),
            scroll: ScrollHandle::new(),
            drag: None,
            gesture: None,
            map_zoom: Default::default(),
            tool: None,
            connection: Default::default(),
            port: None,
            hovered: None,
            task_menu: None,
            pulse: None,
            relation_menu: None,
            relating: None,
            card_dialog: None,
            picker: None,
            form: None,
            live: None,
            widget_cache: Default::default(),
            document_menu: false,
            details_open: false,
            rename: None,
            inline_text: false,
            typing_batch: None,
            find: None,
            initial_fit: true,
            space_pan: false,
            touch: Default::default(),
            autosave: None,
            undo: VecDeque::new(),
            redo: Vec::new(),
        }
    }

    fn remember(&mut self) {
        self.remember_version(self.document.data.clone());
    }

    /// Validate the complete candidate, including size and references, before
    /// publishing one history step. Rejection keeps both history stacks intact.
    fn validate_edit(&mut self, previous: JsonCanvas) -> anyhow::Result<()> {
        if let Err(error) = self.document.data.serialize() {
            self.document.data = previous;
            return Err(error);
        }
        self.remember_version(previous);
        Ok(())
    }

    fn remember_version(&mut self, version: JsonCanvas) {
        self.typing_batch = None;
        let capacity = ((32 * 1024 * 1024) / self.document.file.size.max(1)).clamp(1, 50) as usize;
        while self.undo.len() >= capacity {
            self.undo.pop_front();
        }
        self.redo.clear();
        self.undo.push_back(version);
    }

    fn step_history(&mut self, redo: bool) -> bool {
        let version = if redo {
            self.redo.pop()
        } else {
            self.undo.pop_back()
        };
        let Some(version) = version else { return false };
        let previous = std::mem::replace(&mut self.document.data, version);
        self.drawing.restore(&self.document.data);
        if redo {
            self.undo.push_back(previous);
        } else {
            self.redo.push(previous);
        }
        self.typing_batch = None;
        true
    }

    // The inline editor handles Cmd-Z to restore the caret. If that undo
    // matches the board's last edit, advance both histories together.
    fn sync_typing_history(&mut self, index: usize, text: &str, redo: bool) -> bool {
        let version = if redo {
            self.redo.last()
        } else {
            self.undo.back()
        };
        let Some(version) = version else { return false };
        let original = self.document.data.nodes[index].clone();
        self.document.data.nodes[index].set_text("text", text);
        let matches = self.document.data == *version;
        self.document.data.nodes[index] = original;
        matches && self.step_history(redo)
    }

    fn remember_card_edit(&mut self, index: usize, cx: &App) {
        let Some(FieldInput::Markdown(editor)) = self.value.as_ref().filter(|_| self.inline_text)
        else {
            self.remember();
            return;
        };
        let (depth, literal) = editor.read(cx).field_history();
        if self.typing_batch == Some(depth) {
            return;
        }
        // Finish the typing run with the last delimiter before remembering
        // the separate auto-formatting step.
        if let Some(literal) = literal
            && self.document.data.nodes[index].text("text") != Some(&literal)
        {
            if self.typing_batch != depth.checked_sub(1) {
                self.remember();
            }
            self.document.data.nodes[index].set_text("text", literal);
        }
        self.remember();
        self.typing_batch = Some(depth);
    }

    fn selected_node(&self) -> Option<&CanvasNode> {
        if self.selected.len() != 1 {
            return None;
        }
        let id = self.selected.iter().next()?;
        self.document.data.nodes.iter().find(|node| &node.id == id)
    }

    fn selected_edge(&self) -> Option<&CanvasEdge> {
        let id = self.selected_edge.as_deref()?;
        self.document.data.edges.iter().find(|edge| edge.id == id)
    }

    fn selected_text(&self) -> Option<&str> {
        if let Some(node) = self.selected_node() {
            return Some(node.text(field_for(node.kind).0).unwrap_or_default());
        }
        self.selected_edge().map(|edge| {
            edge.properties
                .get("label")
                .and_then(|value| value.as_str())
                .unwrap_or_default()
        })
    }

    fn has_draft(&self, cx: &App) -> bool {
        self.form.is_some()
            || self
                .value
                .as_ref()
                .zip(self.selected_text())
                .is_some_and(|(buffer, original)| buffer.text(cx) != original)
    }

    fn dirty(&self, cx: &App) -> bool {
        self.change != self.saved || self.has_draft(cx)
    }
}

impl CastleApp {
    pub(super) fn ensure_canvas_catalog(&mut self, cx: &mut Context<Self>) {
        self.refresh_synced_board(cx);
        if self.route != Route::Canvas
            || self.library_chooser_visible
            || self.canvas.opening
            || self.library_state.snapshot().is_none()
        {
            return;
        }
        if !self.canvas.catalog_started || self.canvas.catalog_changed {
            self.refresh_canvas_catalog(cx);
        } else if self.canvas.restore_pending
            && !self.canvas.loading
            && !self.canvas.opening
            && !self.canvas.creating
        {
            self.canvas.restore_pending = false;
            let path = &self.library_state.preferences().last_opened_canvas;
            if self.canvas.active.is_none()
                && self
                    .canvas
                    .files
                    .iter()
                    .any(|file| file.relative_path == *path)
            {
                self.open_managed_canvas(path.clone(), cx);
            }
        }
    }

    pub(super) fn refresh_canvas_catalog(&mut self, cx: &mut Context<Self>) {
        if self.canvas.loading {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.canvas.loading = true;
        self.canvas.catalog_changed = false;
        self.canvas.catalog_started = true;
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move { client.list_canvases() })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.canvas.loading = false;
                this.canvas.catalog_failed = result.is_err();
                match result {
                    Ok(mut files) => {
                        if let Some(active) = &this.canvas.active
                            && active.local_path.is_none()
                            && !files.iter().any(|file| {
                                file.relative_path == active.document.file.relative_path
                            })
                        {
                            files.push(active.document.file.clone());
                            files.sort_by(|left, right| {
                                castle_runtime::locale_compare(
                                    &left.relative_path,
                                    &right.relative_path,
                                )
                            });
                        }
                        this.canvas.files = files;
                    }
                    Err(error) => this.canvas.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn canvas_has_unsaved(&self, cx: &App) -> bool {
        self.canvas.importing
            || self
                .canvas
                .active
                .as_ref()
                .is_some_and(|canvas| canvas.dirty(cx) || canvas.saving)
    }

    pub(super) fn can_leave_canvas(&mut self, cx: &mut Context<Self>) -> bool {
        if self.canvas_has_unsaved(cx) {
            self.canvas.error = Some(if self.canvas.importing {
                "Wait for media import to finish.".into()
            } else {
                "Save or discard this canvas before leaving.".into()
            });
            cx.notify();
            return false;
        }
        true
    }

    pub(super) fn can_navigate_from_canvas(
        &mut self,
        navigation: &Navigation,
        cx: &mut Context<Self>,
    ) -> bool {
        self.route != Route::Canvas
            || self.ready_to_leave_canvas(AfterSave::Navigate(navigation.clone()), cx)
    }

    /// Keep the current board until its last revision has actually been saved.
    /// Standalone files still require an explicit export or discard.
    fn ready_to_leave_canvas(&mut self, next: AfterSave, cx: &mut Context<Self>) -> bool {
        if self.canvas.opening || self.canvas.confirm_reload {
            return false;
        }
        let Some(active) = &self.canvas.active else {
            return true;
        };
        if self.canvas.importing || active.local_path.is_some() {
            return self.can_leave_canvas(cx);
        }
        if !self.apply_canvas_value(cx) {
            return false;
        }
        let Some(active) = &mut self.canvas.active else {
            return true;
        };
        if !active.saving && active.change == active.saved {
            return true;
        }
        active.after_save = Some(next);
        self.save_canvas(cx);
        false
    }

    fn request_canvas_load(&mut self, load: CanvasLoad, cx: &mut Context<Self>) {
        if self.ready_to_leave_canvas(AfterSave::Load(load.clone()), cx) {
            self.load_canvas(load, cx);
        }
    }

    fn open_managed_canvas(&mut self, path: String, cx: &mut Context<Self>) {
        self.request_canvas_load(CanvasLoad::Open(path), cx);
    }

    pub(super) fn open_canvas_file(
        &mut self,
        path: PathBuf,
        managed: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.request_canvas_load(
            managed.map_or(CanvasLoad::Local(path), CanvasLoad::Open),
            cx,
        );
    }

    fn remember_canvas_view(&mut self) {
        if let Some((board, view)) = self.canvas.active.as_ref().and_then(OpenCanvas::saved_view) {
            self.canvas.views.insert(board, view);
        }
    }

    pub(super) fn show_canvas_home(&mut self) {
        self.leave_canvas_surface();
        self.remember_canvas_view();
        self.canvas.restore_pending = false;
        self.canvas.active = None;
        self.canvas.error = None;
        self.canvas.task_error = None;
    }

    pub(super) fn code_canvas_catalog(&self) -> Result<&[ManagedCanvas], &'static str> {
        if self.canvas.loading {
            Err("Loading canvases…")
        } else if self.canvas.catalog_failed {
            Err("Couldn’t load canvases. Reopen Canvas to retry.")
        } else {
            Ok(&self.canvas.files)
        }
    }

    pub(super) fn code_canvas_selection(&self) -> Option<(Board, usize)> {
        let active = self.canvas.active.as_ref()?;
        (!active.selected.is_empty()).then(|| (active.board(), active.movement_ids().len()))
    }

    pub(super) fn code_canvas_data(&self, board: &Board, selection: bool) -> Option<JsonCanvas> {
        let active = self
            .canvas
            .active
            .as_ref()
            .filter(|a| a.board() == *board)?;
        let mut data = active.document.data.clone();
        if selection {
            let ids = active.movement_ids();
            data.nodes.retain(|node| ids.contains(&node.id));
            data.edges
                .retain(|edge| ids.contains(&edge.from_node) && ids.contains(&edge.to_node));
            // Board-level ink can belong to unselected cards.
            data.extensions.clear();
        }
        Some(data)
    }

    pub(super) fn current_board(&self) -> Option<Board> {
        self.canvas.active.as_ref().map(OpenCanvas::board)
    }

    // Navigation has already passed ready_to_leave_canvas, including an
    // asynchronous save if necessary. Keep both tabs if loading fails.
    pub(super) fn resume_board(
        &mut self,
        board: Board,
        close: Option<super::document_tabs::Document>,
        cx: &mut Context<Self>,
    ) {
        let operation = match board {
            Board::Managed(path) => CanvasLoad::Open(path),
            Board::Local(path) => CanvasLoad::Local(path),
        };
        self.load_board(operation, close, cx);
    }

    fn load_canvas(&mut self, operation: CanvasLoad, cx: &mut Context<Self>) {
        self.load_board(operation, None, cx);
    }

    fn load_board(
        &mut self,
        operation: CanvasLoad,
        close: Option<super::document_tabs::Document>,
        cx: &mut Context<Self>,
    ) {
        if self.canvas.importing {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.canvas.opening = true;
        self.canvas.error = None;
        self.canvas.confirm_reload = false;
        let background = cx.background_executor().clone();
        let epoch = client.epoch();
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move {
                    match operation {
                        CanvasLoad::Open(path) => {
                            client.open_canvas(path).map(|document| (document, None))
                        }
                        CanvasLoad::Create(name) => {
                            client.create_canvas(name).map(|document| (document, None))
                        }
                        CanvasLoad::Local(path) => {
                            CanvasDocument::open_local(&path).map(|document| (document, Some(path)))
                        }
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.canvas.opening = false;
                match result {
                    Ok((document, local_path)) => {
                        this.remember_canvas_view();
                        if local_path.is_none()
                            && this.library_state.preferences().last_opened_canvas
                                != document.file.relative_path
                        {
                            this.update_preference(
                                castle_runtime::UpdateViewPreference::LastOpenedCanvas(
                                    document.file.relative_path.clone(),
                                ),
                                cx,
                            );
                        }
                        let mut board = OpenCanvas::new(document, local_path, cx.focus_handle());
                        // A sync event may have landed between the open
                        // request and its callback.
                        board.synced.pending =
                            this.canvas.catalog_changed && board.local_path.is_none();
                        this.canvas.active = Some(board);
                        if let Some(tab) = close {
                            this.document_tabs.remove(&tab);
                        }
                        this.track_current_document();
                        this.sync_canvas_task_relations(cx);
                        this.canvas.creating = false;
                        this.canvas.name.update(cx, |input, cx| input.clear(cx));
                        this.refresh_canvas_catalog(cx);
                        this.refresh_canvas_web_previews(cx);
                    }
                    Err(error) => this.canvas.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn escape_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.cancel_canvas(true, window, cx)
    }

    fn cancel_canvas_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_canvas(false, window, cx);
    }

    fn cancel_canvas(
        &mut self,
        deselect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.route != Route::Canvas || self.canvas.opening {
            return false;
        }
        if self.canvas.confirm_reload {
            self.canvas.confirm_reload = false;
            self.schedule_canvas_save(cx);
        } else if self.canvas.creating {
            self.canvas.creating = false;
            if let Some(active) = &mut self.canvas.active {
                active.after_save = None;
                active.focus.focus(window, cx);
            }
        } else if self.cancel_widget_action(window, cx) {
            return true;
        } else {
            if self
                .canvas
                .active
                .as_ref()
                .is_some_and(|active| active.details_open && active.has_draft(cx))
            {
                self.revert_canvas_field(cx);
            }
            let Some(active) = &mut self.canvas.active else {
                return false;
            };
            active.after_save = None;
            active.cancel_gesture();
            if deselect {
                active.clear_selection();
            }
            active.focus.focus(window, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn save_canvas_action(&mut self, cx: &mut Context<Self>) {
        if self.canvas.opening || self.canvas.confirm_reload {
            return;
        }
        if self.canvas.creating {
            let name = self.canvas.name.read(cx).text().to_owned();
            self.request_canvas_load(CanvasLoad::Create(name), cx);
        } else {
            if self
                .canvas
                .active
                .as_ref()
                .is_some_and(|active| active.local_path.is_some())
            {
                self.export_canvas(cx);
            } else if self.apply_canvas_value(cx) {
                self.save_canvas(cx);
            }
        }
    }

    fn change_canvas(&mut self, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        active.widget_cache.get_mut().clear();
        active.change = active.change.wrapping_add(1);
        self.schedule_canvas_save(cx);
        self.refresh_canvas_web_previews(cx);
        cx.notify();
    }

    fn schedule_canvas_save(&mut self, cx: &mut Context<Self>) {
        let shared = self.project_cloud.linked();
        let Some(active) = self
            .canvas
            .active
            .as_mut()
            .filter(|active| active.local_path.is_none())
        else {
            return;
        };
        // A continuous series of strokes should not postpone publication.
        if shared && active.autosave.is_some() {
            return;
        }
        let background = cx.background_executor().clone();
        active.autosave = Some(cx.spawn(async move |this, cx| {
            background
                .timer(Duration::from_millis(if shared { 90 } else { 450 }))
                .await;
            let _ = this.update(cx, |this, cx| this.save_canvas(cx));
        }));
    }

    fn save_canvas(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(active) = self
            .canvas
            .active
            .as_mut()
            .filter(|canvas| canvas.local_path.is_none())
        else {
            return;
        };
        active.autosave = None;
        if active.saving || active.change == active.saved {
            return;
        }
        if active.synced.pending || active.synced.reading.is_some() {
            self.refresh_synced_board(cx);
            return;
        }
        active.saving = true;
        let path = active.document.file.relative_path.clone();
        let revision = active.document.revision.clone();
        let data = active.document.data.clone();
        let saved = active.change;
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        self.canvas.error = None;
        cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move { client.save_canvas(path, revision, data) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                let Some(active) = &mut this.canvas.active else {
                    return;
                };
                active.saving = false;
                match result {
                    Ok(document) => {
                        active.document.revision = document.revision;
                        active.document.file = document.file;
                        active.synced.base = Some(document.data);
                        active.saved = saved;
                        this.continue_after_canvas_save(cx);
                    }
                    Err(error)
                        if error.is::<castle_runtime::SourceConflict>()
                            && this.project_cloud.linked() =>
                    {
                        active.synced.pending = true;
                        this.refresh_synced_board(cx);
                    }
                    Err(error) => {
                        active.after_save = None;
                        active.rename = None;
                        this.canvas.error = Some(format!("{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn continue_after_canvas_save(&mut self, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if active.change != active.saved {
            if active.after_save.is_some() || active.saving_title() {
                self.save_canvas(cx);
            } else {
                self.schedule_canvas_save(cx);
            }
            return;
        }
        if self.start_canvas_rename(cx) {
            return;
        }
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(next) = active.after_save.take() else {
            return;
        };
        if active.has_draft(cx) || self.canvas.importing || active.card_dialog.is_some() {
            return;
        }
        match next {
            AfterSave::Load(load) => self.load_canvas(load, cx),
            AfterSave::Pick => self.pick_local_canvas(cx),
            AfterSave::Navigate(navigation) => {
                self.navigate_workspace(navigation, cx);
            }
        }
    }

    fn select_canvas_node(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if active.selected.len() == 1 && active.selected.contains(id) {
            return;
        }
        if active.has_draft(cx) {
            self.canvas.error =
                Some("Apply or discard the card edit before selecting another card.".into());
            cx.notify();
            return;
        }
        let Some(node) = active.document.data.nodes.iter().find(|node| node.id == id) else {
            return;
        };
        let editor = if node.has_element() {
            Some(elements::resolve(node, None))
        } else {
            None
        };
        let (key, label) = if editor.is_some() {
            ("text", "Caption")
        } else {
            field_for(node.kind)
        };
        let value = node.text(key).unwrap_or_default().to_owned();
        let input = if node.kind == CanvasNodeKind::Text && !node.has_element() {
            let editor = NoteEditor::field(&value, label, "", cx);
            cx.subscribe(&editor, |this, editor, event, cx| {
                let Some(active) = &this.canvas.active else { return };
                if !matches!(&active.value, Some(FieldInput::Markdown(current)) if *current == editor) {
                    return;
                }
                if active.inline_text {
                    let history = match event {
                        NoteEvent::Undo => Some(false),
                        NoteEvent::Redo => Some(true),
                        NoteEvent::Edited => None,
                        NoteEvent::Drew | NoteEvent::Left | NoteEvent::Returned => return,
                    };
                    this.apply_canvas_edit(history, cx);
                }
                cx.notify();
            }).detach();
            FieldInput::Markdown(editor)
        } else {
            let input = cx.new(|cx| {
                let mut input =
                    TextInput::new(cx, TextInputKind::FormField("canvas-card-value"), label);
                input.set_text(value, cx);
                input
            });
            cx.observe(&input, |_, _, cx| cx.notify()).detach();
            FieldInput::Plain(input)
        };
        active.blur = None;
        active.details_open = false;
        active.inline_text = false;
        active.selected = HashSet::from([id.to_owned()]);
        active.selected_edge = None;
        active.live = None;
        active.value =
            (!matches!(editor, Some(elements::Resolved::Unavailable(_)))).then_some(input);
        cx.notify();
    }

    fn apply_canvas_value(&mut self, cx: &mut Context<Self>) -> bool {
        self.apply_canvas_edit(None, cx)
    }

    fn apply_canvas_edit(&mut self, history: Option<bool>, cx: &mut Context<Self>) -> bool {
        let Some(active) = self.canvas.active.as_mut() else {
            return false;
        };
        if active.form.is_some() {
            return self.submit_widget_form(cx);
        }
        if !active.has_draft(cx) {
            return true;
        }
        if active.selected_edge.is_some() {
            let text = active.value.as_ref().map(|input| input.text(cx).to_owned());
            return self.apply_edge_label(text, cx);
        }
        let Some(id) = active.selected.iter().next() else {
            return false;
        };
        let Some(index) = active
            .document
            .data
            .nodes
            .iter()
            .position(|node| &node.id == id)
        else {
            return false;
        };
        let Some(value) = &active.value else {
            return false;
        };
        let text = value.text(cx).to_owned();
        let kind = active.document.data.nodes[index].kind;
        let (key, _) = field_for(kind);
        if matches!(kind, CanvasNodeKind::File | CanvasNodeKind::Link) && text.trim().is_empty() {
            self.canvas.error = Some("Enter a file path or link before saving the card.".into());
            cx.notify();
            return false;
        }
        if !active.inline_text {
            let mut node = active.document.data.nodes[index].clone();
            node.set_text(key, text);
            if let Err(error) = self.commit_card(node, cx) {
                self.canvas.error = Some(error.to_string());
                cx.notify();
                return false;
            }
            return true;
        }
        if !history.is_some_and(|redo| active.sync_typing_history(index, &text, redo)) {
            if history.is_some() {
                active.remember();
            } else {
                active.remember_card_edit(index, cx);
            }
            active.document.data.nodes[index].set_text(key, text);
        }
        self.canvas.error = None;
        self.change_canvas(cx);
        true
    }

    pub(super) fn canvas_history_step(&mut self, redo: bool, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if active.has_draft(cx) {
            self.canvas.error = Some("Apply or revert the card field before using history.".into());
            cx.notify();
            return;
        }
        if matches!(active.gesture, Some(gestures::SurfaceGesture::Drawing(_))) {
            active.gesture = None;
            cx.notify();
            return;
        }
        if !active.step_history(redo) {
            return;
        }
        let drawing_tool = active.drawing.tool.take();
        active.cancel_gesture();
        active.drawing.tool = drawing_tool;
        active.clear_selection();
        self.change_canvas(cx);
        // Relations live on the tasks, so the board's history can't bring an
        // arrow back without one.
        self.sync_canvas_task_relations(cx);
    }

    fn begin_new_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.canvas.opening
            || self.canvas.confirm_reload
            || self.canvas.importing
            || (self
                .canvas
                .active
                .as_ref()
                .is_some_and(|a| a.local_path.is_some())
                && !self.can_leave_canvas(cx))
        {
            return;
        }
        if self.canvas.active.is_some() && !self.apply_canvas_value(cx) {
            return;
        }
        self.canvas.creating = true;
        self.canvas.name.focus_handle(cx).focus(window, cx);
        cx.notify();
    }
}

enum AfterSave {
    Load(CanvasLoad),
    Pick,
    Navigate(Navigation),
}

#[derive(Clone)]
enum CanvasLoad {
    Open(String),
    Create(String),
    Local(PathBuf),
}

fn field_for(kind: CanvasNodeKind) -> (&'static str, &'static str) {
    match kind {
        CanvasNodeKind::Text => ("text", "Markdown"),
        CanvasNodeKind::File => ("file", "Library file"),
        CanvasNodeKind::Link => ("url", "Link URL"),
        CanvasNodeKind::Group => ("label", "Group name"),
    }
}

fn canvas_button(
    id: impl Into<gpui::ElementId>,
    label: impl gpui::IntoElement,
    selected: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .tab_index(0)
        .cursor_pointer()
        .flex()
        .items_center()
        .px_2()
        .py_1()
        .rounded_sm()
        .text_sm()
        .text_color(rgb(if selected {
            ACCENT_HOVER
        } else {
            TEXT_SECONDARY
        }))
        .bg(rgb(if selected { ACTIVE } else { PANEL }))
        .hover(|style| style.bg(rgb(HOVER)))
        .focus(|style| style.bg(rgb(HOVER)))
        .child(label)
}

impl OpenCanvas {
    pub(super) fn unique_id(&mut self, prefix: &str) -> String {
        loop {
            let id = format!("{prefix}-{}", uuid::Uuid::new_v4().simple());
            if !self.document.data.nodes.iter().any(|node| node.id == id)
                && !self.document.data.edges.iter().any(|edge| edge.id == id)
            {
                return id;
            }
        }
    }
}
impl CastleApp {
    pub(super) fn revert_canvas_field(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = &self.canvas.active
            && let Some((value, input)) = active.selected_text().zip(active.value.as_ref())
        {
            let value = value.to_owned();
            input.set_text(value, cx);
            self.canvas.error = None;
            cx.notify();
        }
    }
}

impl OpenCanvas {
    fn cancel_gesture(&mut self) {
        self.drag = None;
        self.gesture = None;
        self.map_zoom = Default::default();
        self.connection = Default::default();
        self.port = None;
        self.hovered = None;
        self.task_menu = None;
        self.relation_menu = None;
        self.tool = None;
        self.drawing.close();
        self.card_dialog = None;
        self.picker = None;
        self.form = None;
        self.live = None;
        self.document_menu = false;
        self.details_open = false;
        // A title already submitted still renames the file.
        if self.editing_title() {
            self.rename = None;
        }
        self.inline_text = false;
        self.typing_batch = None;
        self.find = None;
        self.space_pan = false;
    }

    /// Whether a menu or editor over the board has the keyboard.
    fn menu_open(&self) -> bool {
        self.picker.is_some()
            || self.form.is_some()
            || self.task_menu.is_some()
            || self.relation_menu.is_some()
            || self.editing_title()
    }
}

impl CastleApp {
    pub(in crate::ui) fn leave_canvas_surface(&mut self) {
        if let Some(active) = &mut self.canvas.active {
            active.cancel_gesture();
        }
    }
}
