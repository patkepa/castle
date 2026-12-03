mod structured;
mod structured_ink;
mod text_raster;
pub(crate) use text_raster::CanvasTextRaster;
mod text;
pub(super) use text::CanvasText;
mod card_scale;
mod card_view;
mod cards;
mod connections;
mod edge_path;
mod edges;
mod geometry;
mod gestures;
#[cfg(test)]
mod interaction_tests;
#[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
mod magnify;
#[cfg(all(any(target_os = "macos", target_os = "ios"), not(test)))]
pub(super) use magnify::listen as listen_magnify;
mod markdown;
mod media;
#[cfg(test)]
mod render_tests;
mod selection;
mod standalone;
mod surface;
mod view;
mod viewport;
mod web_preview;

use std::{
    collections::{HashSet, VecDeque},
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
    text_input::{TextInput, TextInputKind},
};
use crate::{route::Route, theme::*};
use gestures::Drag;
use gestures::PlacementTool;
use viewport::CanvasViewport;
use web_preview::WebPreviews;

pub(super) struct CanvasState {
    files: Vec<ManagedCanvas>,
    catalog_started: bool,
    restore_pending: bool,
    loading: bool,
    opening: bool,
    importing: bool,
    active: Option<OpenCanvas>,
    creating: bool,
    name: Entity<TextInput>,
    error: Option<String>,
    confirm_reload: bool,
}

struct OpenCanvas {
    document: CanvasDocument,
    local_path: Option<PathBuf>,
    change: u64,
    saved: u64,
    saving: bool,
    selected: HashSet<String>,
    selected_edge: Option<String>,
    value: Option<Entity<TextInput>>,
    viewport: CanvasViewport,
    min_zoom: f64,
    web_previews: WebPreviews,
    markdown: std::cell::RefCell<markdown::MarkdownCache>,
    scroll: ScrollHandle,
    drag: Option<Drag>,
    gesture: Option<gestures::SurfaceGesture>,
    tool: Option<PlacementTool>,
    connection: connections::Connection,
    card_dialog: Option<cards::CardDialog>,
    document_menu: bool,
    details_open: bool,
    inline_text: bool,
    initial_fit: bool,
    space_pan: bool,
    /// Finger panning and its fling, on iPhone and iPad.
    touch: super::surface_touch::SurfaceTouch,
    focus: gpui::FocusHandle,
    blur: Option<gpui::Subscription>,
    activation: Option<gpui::Subscription>,
    next_id: u64,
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
            catalog_started: false,
            restore_pending: true,
            loading: false,
            opening: false,
            importing: false,
            active: None,
            creating: false,
            name,
            error: None,
            confirm_reload: false,
        }
    }

    pub(super) fn reset(&mut self, cx: &mut Context<CastleApp>) {
        self.files.clear();
        self.catalog_started = false;
        self.restore_pending = true;
        self.loading = false;
        self.opening = false;
        self.importing = false;
        self.active = None;
        self.creating = false;
        self.name.update(cx, |input, cx| input.clear(cx));
        self.error = None;
        self.confirm_reload = false;
    }
}

impl OpenCanvas {
    fn new(
        document: CanvasDocument,
        local_path: Option<PathBuf>,
        focus: gpui::FocusHandle,
    ) -> Self {
        let viewport = CanvasViewport::fit(&document.data.nodes);
        Self {
            document,
            local_path,
            focus,
            blur: None,
            activation: None,
            change: 0,
            saved: 0,
            saving: false,
            selected: HashSet::new(),
            selected_edge: None,
            value: None,
            viewport,
            min_zoom: viewport.zoom.min(0.25),
            web_previews: WebPreviews::default(),
            markdown: Default::default(),
            scroll: ScrollHandle::new(),
            drag: None,
            gesture: None,
            tool: None,
            connection: Default::default(),
            card_dialog: None,
            document_menu: false,
            details_open: false,
            inline_text: false,
            initial_fit: true,
            space_pan: false,
            touch: Default::default(),
            next_id: 1,
            autosave: None,
            undo: VecDeque::new(),
            redo: Vec::new(),
        }
    }

    fn remember(&mut self) {
        let capacity = ((32 * 1024 * 1024) / self.document.file.size.max(1)).clamp(1, 50) as usize;
        while self.undo.len() >= capacity {
            self.undo.pop_front();
        }
        self.redo.clear();
        self.undo.push_back(self.document.data.clone());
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
        self.value
            .as_ref()
            .zip(self.selected_text())
            .is_some_and(|(buffer, original)| buffer.read(cx).text() != original)
    }

    fn dirty(&self, cx: &App) -> bool {
        self.change != self.saved || self.has_draft(cx)
    }
}

impl CastleApp {
    pub(super) fn ensure_canvas_catalog(&mut self, cx: &mut Context<Self>) {
        if self.route != Route::Canvas
            || self.library_chooser_visible
            || self.library_state.snapshot().is_none()
        {
            return;
        }
        if !self.canvas.catalog_started {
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
                self.open_managed_canvas(path.clone(), false, cx);
            }
        }
    }

    fn refresh_canvas_catalog(&mut self, cx: &mut Context<Self>) {
        if self.canvas.loading {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.canvas.loading = true;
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
        if self.route == Route::Canvas && self.canvas_has_unsaved(cx) {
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

    fn open_managed_canvas(&mut self, path: String, force_reload: bool, cx: &mut Context<Self>) {
        if self.canvas.opening
            || self
                .canvas
                .active
                .as_ref()
                .is_some_and(|canvas| canvas.saving)
            || (!force_reload && !self.can_leave_canvas(cx))
        {
            return;
        }
        self.load_canvas(CanvasLoad::Open(path), cx);
    }

    pub(super) fn open_canvas_file(
        &mut self,
        path: PathBuf,
        managed: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.canvas.opening || !self.can_leave_canvas(cx) {
            return;
        }
        let source = managed.map_or(CanvasLoad::Local(path), CanvasLoad::Open);
        self.load_canvas(source, cx);
    }

    fn load_canvas(&mut self, operation: CanvasLoad, cx: &mut Context<Self>) {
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
                        this.canvas.active =
                            Some(OpenCanvas::new(document, local_path, cx.focus_handle()));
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

    pub(super) fn cancel_canvas_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.route != Route::Canvas || self.canvas.opening {
            return false;
        }
        if self.canvas.confirm_reload {
            self.canvas.confirm_reload = false;
        } else if self.canvas.creating {
            self.canvas.creating = false;
        } else if let Some(active) = &mut self.canvas.active {
            active.cancel_gesture();
            active.focus.focus(window, cx);
        } else {
            return false;
        }
        cx.notify();
        true
    }

    pub(super) fn save_canvas_action(&mut self, cx: &mut Context<Self>) {
        if self.canvas.opening || self.canvas.confirm_reload {
            return;
        }
        if self.canvas.creating && self.can_leave_canvas(cx) {
            let name = self.canvas.name.read(cx).text().to_owned();
            self.load_canvas(CanvasLoad::Create(name), cx);
        } else if !self.canvas.creating {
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
        active.change = active.change.wrapping_add(1);
        self.schedule_canvas_save(cx);
        self.refresh_canvas_web_previews(cx);
        cx.notify();
    }

    fn schedule_canvas_save(&mut self, cx: &mut Context<Self>) {
        let Some(active) = self
            .canvas
            .active
            .as_mut()
            .filter(|active| active.local_path.is_none())
        else {
            return;
        };
        let background = cx.background_executor().clone();
        active.autosave = Some(cx.spawn(async move |this, cx| {
            background.timer(Duration::from_millis(450)).await;
            let _ = this.update(cx, |this, cx| this.save_canvas(cx));
        }));
    }

    fn save_canvas(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(active) = self.canvas.active.as_mut().filter(|canvas| {
            canvas.local_path.is_none() && !canvas.saving && canvas.change != canvas.saved
        }) else {
            return;
        };
        active.autosave = None;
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
                        active.saved = saved;
                        if active.change != active.saved {
                            this.schedule_canvas_save(cx);
                        }
                    }
                    Err(error) => this.canvas.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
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
        let (key, label) = field_for(node.kind);
        let value = node.text(key).unwrap_or_default().to_owned();
        let kind = if node.kind == CanvasNodeKind::Text {
            TextInputKind::Editor
        } else {
            TextInputKind::FormField("canvas-card-value")
        };
        let input = cx.new(|cx| {
            let mut input = TextInput::new(cx, kind, label);
            input.set_text(value, cx);
            input
        });
        cx.observe(&input, |this, input, cx| {
            if this.canvas.active.as_ref().is_some_and(|active| {
                active.inline_text && active.value.as_ref() == Some(&input) && active.has_draft(cx)
            }) {
                this.apply_canvas_value(cx);
            }
            cx.notify();
        })
        .detach();
        active.details_open = false;
        active.inline_text = false;
        active.selected = HashSet::from([id.to_owned()]);
        active.selected_edge = None;
        active.value = Some(input);
        cx.notify();
    }

    fn apply_canvas_value(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(active) = self.canvas.active.as_mut() else {
            return false;
        };
        if !active.has_draft(cx) {
            return true;
        }
        if active.selected_edge.is_some() {
            let text = active
                .value
                .as_ref()
                .map(|input| input.read(cx).text().to_owned());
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
        let text = value.read(cx).text().to_owned();
        let kind = active.document.data.nodes[index].kind;
        let (key, _) = field_for(kind);
        if matches!(kind, CanvasNodeKind::File | CanvasNodeKind::Link) && text.trim().is_empty() {
            self.canvas.error = Some("Enter a file path or link before saving the card.".into());
            cx.notify();
            return false;
        }
        active.remember();
        active.document.data.nodes[index].set_text(key, text);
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
        let current = if redo {
            active.redo.pop()
        } else {
            active.undo.pop_back()
        };
        let Some(version) = current else { return };
        let previous = std::mem::replace(&mut active.document.data, version);
        if redo {
            active.undo.push_back(previous);
        } else {
            active.redo.push(previous);
        }
        active.cancel_gesture();
        active.selected.clear();
        active.selected_edge = None;
        active.value = None;
        self.change_canvas(cx);
    }

    fn begin_new_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.canvas.opening || !self.can_leave_canvas(cx) {
            return;
        }
        self.canvas.creating = true;
        self.canvas.name.focus_handle(cx).focus(window, cx);
        cx.notify();
    }
}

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
            let id = format!("{prefix}-{}", self.next_id);
            self.next_id = self.next_id.wrapping_add(1);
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
            input.update(cx, |input, cx| input.set_text(value, cx));
            self.canvas.error = None;
            cx.notify();
        }
    }
}

impl OpenCanvas {
    fn cancel_gesture(&mut self) {
        self.drag = None;
        self.gesture = None;
        self.connection = Default::default();
        self.tool = None;
        self.card_dialog = None;
        self.document_menu = false;
        self.details_open = false;
        self.inline_text = false;
        self.space_pan = false;
    }
}
impl CastleApp {
    /// The open canvas's name, without its folder or extension.
    pub(in crate::ui) fn open_canvas_title(&self) -> Option<String> {
        let active = self
            .canvas
            .active
            .as_ref()
            .filter(|_| !self.canvas.opening)?;
        let path = active
            .local_path
            .as_deref()
            .unwrap_or_else(|| std::path::Path::new(&active.document.file.relative_path));
        path.file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|stem| !stem.is_empty())
            .map(str::to_owned)
    }

    pub(in crate::ui) fn leave_canvas_surface(&mut self) {
        if let Some(active) = &mut self.canvas.active {
            active.cancel_gesture();
        }
    }
}
