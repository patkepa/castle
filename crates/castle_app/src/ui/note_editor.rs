//! The unified note view, where reading and editing happen in one place.

use std::{collections::HashMap, ops::Range, rc::Rc, sync::Arc};

use castle_runtime::{AppSnapshot, Block, BlockId, CatalogNote, EditorState, NoteDocument};
use gpui::{
    AnyElement, App, Bounds, Context, Element, ElementId, Entity, FocusHandle, Focusable, Global,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, ListAlignment, ListState, Pixels,
    Render, Role, SharedString, Window, div, list, prelude::*, px, rgb,
};
use gpui_kit::base::text::editor_host::{
    BlockNode, LeafGeometry, RenderContext, collect_leaf_geometry,
};

use self::blocks::{Host, Neighbors, Numbering};
use super::{CastleApp, form_factor::FormFactor, markdown_help};
use crate::theme::*;

mod blocks;
#[cfg(test)]
mod tests;

/// Present when notes open in this view instead of the reader.
pub(super) struct UnifiedNotes;

impl Global for UnifiedNotes {}

pub(super) fn bind_keys(cx: &mut App) {
    if std::env::var_os("CASTLE_NOTE_EDITOR").is_some_and(|value| value == "1") {
        cx.set_global(UnifiedNotes);
    }
}

const PAGE_WIDTH: Pixels = px(780.);
/// Rows of the list above the first block.
const HEADER_ROWS: usize = 1;

pub(super) struct NoteEditor {
    focus: FocusHandle,
    state: EditorState,
    host: Host,
    numbering: Numbering,
    /// What each block's texts are drawn from, until the block changes.
    rows: Vec<Option<Rc<[BlockNode]>>>,
    context: RenderContext,
    geometry: HashMap<u64, LeafGeometry>,
    list: ListState,
}

impl NoteEditor {
    fn new(source: &str, host: Host, cx: &mut Context<Self>) -> Self {
        let state = EditorState::new(NoteDocument::read(source));
        let blocks = state.document().blocks();
        let count = blocks.len();
        Self {
            focus: cx.focus_handle().tab_stop(true),
            numbering: Numbering::of(blocks),
            rows: vec![None; count],
            context: blocks::render_context(&host, cx),
            geometry: HashMap::new(),
            // The header stands above the blocks, and room to click below.
            list: ListState::new(count + HEADER_ROWS + 1, ListAlignment::Top, px(400.)),
            state,
            host,
        }
    }

    /// Links can lead elsewhere when the library changes.
    pub(super) fn set_snapshot(&mut self, snapshot: &Arc<AppSnapshot>, cx: &mut Context<Self>) {
        let current = self.host.snapshot.as_ref();
        if current.is_some_and(|current| Arc::ptr_eq(current, snapshot)) {
            return;
        }
        self.host.snapshot = Some(snapshot.clone());
        self.rows.fill(None);
        self.list.remeasure();
        cx.notify();
    }

    /// Follows the document after an edit.
    fn edited(&mut self, cx: &mut Context<Self>) {
        let changes = self.state.take_changes();
        if changes.is_empty() {
            return;
        }
        for (range, count) in changes {
            self.replace_rows(range, count);
        }
        let numbering = Numbering::of(self.state.document().blocks());
        if !numbering.has_same_footnotes(&self.numbering) {
            self.rows.fill(None);
        }
        self.numbering = numbering;
        cx.notify();
    }

    fn replace_rows(&mut self, range: Range<usize>, count: usize) {
        self.rows
            .splice(range.clone(), std::iter::repeat_n(None, count));
        // Rows that stay keep their place on the screen.
        let kept = range.len().min(count);
        let row = range.start + HEADER_ROWS;
        if range.len() != count {
            self.list
                .splice(row + kept..range.end + HEADER_ROWS, count - kept);
        }
        // The space around a block depends on its neighbors.
        self.list
            .remeasure_items(row - 1..row + count + HEADER_ROWS);
    }

    fn toggle_checked(&mut self, block: BlockId, cx: &mut Context<Self>) {
        self.state.toggle_checked(block);
        self.edited(cx);
    }

    fn row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let blocks = self.state.document().blocks();
        let block = &blocks[index];
        let leaves = self.rows[index]
            .get_or_insert_with(|| blocks::leaves(block, &self.host, &self.numbering, None).into())
            .clone();
        let is_shown = |block: &&Block| !blocks::is_hidden(block);
        let neighbors = Neighbors {
            previous: blocks[..index].iter().rfind(is_shown),
            next: blocks[index + 1..].iter().find(is_shown),
        };
        blocks::row(
            block,
            &leaves,
            neighbors,
            &self.numbering,
            &self.context,
            window,
            cx,
        )
    }

    fn header(&self, cx: &mut Context<Self>) -> AnyElement {
        let library = self.host.snapshot.as_ref();
        let note = library.and_then(|library| library.note_by_id(&self.host.note_id));
        let header = note.and_then(|note| {
            let app = self.host.app.upgrade()?;
            Some(app.read(cx).note_header(note).into_any_element())
        });
        div()
            .pt(FormFactor::current().metrics().reader_inset_y)
            .child(
                div()
                    .id("note-editor-unsaved")
                    .mb_5()
                    .text_sm()
                    .text_color(rgb(WAITING))
                    .child("New editor preview: changes here are not saved yet."),
            )
            .children(header)
            .into_any_element()
    }
}

impl CastleApp {
    /// The note in this view, if notes open in it.
    pub(super) fn render_note_editor(
        &self,
        library: &AppSnapshot,
        note: &CatalogNote,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let is_editable =
            note.content_path != markdown_help::CONTENT_PATH && note.source_file.ends_with(".md");
        if !cx.has_global::<UnifiedNotes>() || !is_editable {
            return None;
        }
        let snapshot = self.library_state.snapshot()?.clone();
        let path = library.library_root().join(&note.source_file);
        let app = cx.weak_entity();
        let editor = window.use_keyed_state(
            SharedString::from(format!("note-editor-{}", note.id)),
            cx,
            |_, cx| {
                let source = std::fs::read_to_string(&path).unwrap_or_default();
                let host = Host::new(app, note.id.clone(), note.source_file.clone(), None);
                NoteEditor::new(&source, host, cx)
            },
        );
        editor.update(cx, |editor, cx| editor.set_snapshot(&snapshot, cx));
        Some(editor.into_any_element())
    }
}

impl Focusable for NoteEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for NoteEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let inset = FormFactor::current().metrics().reader_inset_x;
        let rows = list(self.list.clone(), {
            let view = view.clone();
            move |index, window, cx| {
                let content = view.update(cx, |editor, cx| {
                    let blocks = editor.rows.len();
                    match index.checked_sub(HEADER_ROWS) {
                        None => editor.header(cx),
                        Some(block) if block < blocks => editor.row(block, window, cx),
                        Some(_) => div().h(px(160.)).into_any_element(),
                    }
                });
                let page = div().w_full().max_w(PAGE_WIDTH).px(inset).child(content);
                let row = div().w_full().flex().justify_center().child(page);
                row.into_any_element()
            }
        })
        .size_full();
        div()
            .id("note-editor")
            .debug_selector(|| "note-editor".into())
            .role(Role::Document)
            .track_focus(&self.focus)
            .size_full()
            .min_h_0()
            .flex_1()
            .bg(rgb(CANVAS))
            .child(Surface {
                view,
                child: rows.into_any_element(),
            })
    }
}

/// Finds out where the visible texts were laid out.
struct Surface {
    view: Entity<NoteEditor>,
    child: AnyElement,
}

impl Element for Surface {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let (_, geometry) =
            collect_leaf_geometry(HashMap::new(), || self.child.prepaint(window, cx));
        self.view.update(cx, |view, cx| {
            view.geometry = geometry;
            let inset = FormFactor::current().metrics().reader_inset_x;
            let inset = inset.to_pixels(window.rem_size());
            if view
                .host
                .set_page_width(bounds.size.width.min(PAGE_WIDTH) - inset * 2.)
            {
                cx.notify();
            }
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}
