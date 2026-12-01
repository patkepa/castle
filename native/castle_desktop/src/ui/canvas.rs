mod view;

use std::{collections::VecDeque, time::Duration};

use castle_runtime::{
    CanvasDocument, CanvasNode, CanvasNodeKind, JsonCanvas, ManagedCanvas, canvas_file_name,
};
use gpui::{
    App, Context, Div, Entity, Focusable, ScrollHandle, SharedString, Stateful, Window, div,
    prelude::*, rgb,
};

use super::{
    CastleApp,
    text_input::{TextInput, TextInputKind},
};
use crate::{route::Route, theme::*};
use view::{CanvasViewport, Drag};

pub(super) struct CanvasState {
    files: Vec<ManagedCanvas>,
    catalog_started: bool,
    loading: bool,
    opening: bool,
    active: Option<OpenCanvas>,
    creating: bool,
    name: Entity<TextInput>,
    error: Option<String>,
    confirm_reload: bool,
}

struct OpenCanvas {
    document: CanvasDocument,
    change: u64,
    saved: u64,
    saving: bool,
    selected: Option<String>,
    value: Option<Entity<TextInput>>,
    viewport: CanvasViewport,
    scroll: ScrollHandle,
    drag: Option<Drag>,
    connecting: Option<String>,
    next_id: u64,
    autosave: Option<gpui::Task<()>>,
    undo: VecDeque<JsonCanvas>,
    redo: Vec<JsonCanvas>,
}

impl CanvasState {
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
            loading: false,
            opening: false,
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
        self.loading = false;
        self.opening = false;
        self.active = None;
        self.creating = false;
        self.name.update(cx, |input, cx| input.clear(cx));
        self.error = None;
        self.confirm_reload = false;
    }
}

impl OpenCanvas {
    fn new(document: CanvasDocument) -> Self {
        let viewport = CanvasViewport::fit(&document.data.nodes);
        Self {
            document,
            change: 0,
            saved: 0,
            saving: false,
            selected: None,
            value: None,
            viewport,
            scroll: ScrollHandle::new(),
            drag: None,
            connecting: None,
            next_id: 1,
            autosave: None,
            undo: VecDeque::new(),
            redo: Vec::new(),
        }
    }

    fn remember(&mut self) {
        let capacity = ((32 * 1024 * 1024) / self.document.file.size.max(1)).clamp(1, 24) as usize;
        while self.undo.len() >= capacity {
            self.undo.pop_front();
        }
        self.redo.clear();
        self.undo.push_back(self.document.data.clone());
    }

    fn selected_node(&self) -> Option<&CanvasNode> {
        let id = self.selected.as_deref()?;
        self.document.data.nodes.iter().find(|node| node.id == id)
    }

    fn has_draft(&self, cx: &App) -> bool {
        self.value
            .as_ref()
            .zip(self.selected_node())
            .is_some_and(|(buffer, node)| {
                buffer.read(cx).text() != node.text(field_for(node.kind).0).unwrap_or_default()
            })
    }

    fn dirty(&self, cx: &App) -> bool {
        self.change != self.saved || self.has_draft(cx)
    }
}

impl CastleApp {
    pub(super) fn ensure_canvas_catalog(&mut self, cx: &mut Context<Self>) {
        if self.route == Route::Canvas
            && !self.canvas.catalog_started
            && !self.library_chooser_visible
            && self.library_state.snapshot().is_some()
        {
            self.refresh_canvas_catalog(cx);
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
        self.canvas
            .active
            .as_ref()
            .is_some_and(|canvas| canvas.dirty(cx) || canvas.saving)
    }

    pub(super) fn can_leave_canvas(&mut self, cx: &mut Context<Self>) -> bool {
        if self.route == Route::Canvas && self.canvas_has_unsaved(cx) {
            self.canvas.error = Some("Save or discard this canvas before leaving.".into());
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

    fn load_canvas(&mut self, operation: CanvasLoad, cx: &mut Context<Self>) {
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
                        CanvasLoad::Open(path) => client.open_canvas(path),
                        CanvasLoad::Create(name) => client.create_canvas(name),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.canvas.opening = false;
                match result {
                    Ok(document) => {
                        this.canvas.active = Some(OpenCanvas::new(document));
                        this.canvas.creating = false;
                        this.canvas.name.update(cx, |input, cx| input.clear(cx));
                        this.refresh_canvas_catalog(cx);
                    }
                    Err(error) => this.canvas.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn cancel_canvas_action(&mut self, cx: &mut Context<Self>) -> bool {
        if self.route != Route::Canvas || self.canvas.opening {
            return false;
        }
        if self.canvas.confirm_reload {
            self.canvas.confirm_reload = false;
        } else if self.canvas.creating {
            self.canvas.creating = false;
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
        } else if !self.canvas.creating && self.apply_canvas_value(cx) {
            self.save_canvas(cx);
        }
    }

    fn change_canvas(&mut self, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        active.change = active.change.wrapping_add(1);
        self.schedule_canvas_save(cx);
        cx.notify();
    }

    fn schedule_canvas_save(&mut self, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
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
        let Some(active) = self
            .canvas
            .active
            .as_mut()
            .filter(|canvas| !canvas.saving && canvas.change != canvas.saved)
        else {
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
        if active.selected.as_deref() == Some(id) {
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
        cx.observe(&input, |_, _, cx| cx.notify()).detach();
        active.selected = Some(id.to_owned());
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
        let Some(id) = active.selected.as_deref() else {
            return false;
        };
        let Some(index) = active
            .document
            .data
            .nodes
            .iter()
            .position(|node| node.id == id)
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
        active.selected = None;
        active.value = None;
        active.connecting = None;
        active.drag = None;
        self.change_canvas(cx);
    }

    fn begin_new_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.canvas.opening || !self.can_leave_canvas(cx) {
            return;
        }
        self.canvas.creating = true;
        self.canvas.name.focus_handle(cx).focus(window);
        cx.notify();
    }
}

enum CanvasLoad {
    Open(String),
    Create(String),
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
    label: impl Into<SharedString>,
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
        .child(label.into())
}
