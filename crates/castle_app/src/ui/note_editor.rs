//! The unified note view, where reading and editing happen in one place.

use std::{collections::HashMap, ops::Range, rc::Rc, sync::Arc, time::Instant};

use castle_runtime::{
    AppSnapshot, Block, BlockId, EditorState, MarkKind, NoteDocument, Selection, Unit,
};
use gpui::{
    Action, AnyElement, AnyWindowHandle, App, ClipboardItem, Context, CursorStyle, EventEmitter,
    FocusHandle, Focusable, IntoElement, KeyBinding, ListAlignment, ListOffset, ListState,
    MouseButton, Pixels, Render, Role, Subscription, Window, actions, div, list, prelude::*, px,
    rgb,
};
use gpui_kit::base::text::editor_host::{BlockNode, LeafGeometry, RenderContext};

use self::{
    blocks::{Host, Numbering, RowLayout},
    input::Composing,
    movement::{PendingLines, Step},
    pen::Pen,
    surface::{Drag, PressedLink, Surface},
};
use super::{
    actions::{Cancel, FindNext, FindPrevious, FocusSearch, ToggleSearchPalette},
    canvas::{CARD_SIDES, CARD_TOP},
    form_factor::FormFactor,
    media::clipboard,
    text_input::{Copy, Cut, Newline, Paste, Redo, SelectAll, Undo},
};
use crate::theme::*;

mod accessibility;
mod bar;
mod blocks;
mod field;
pub(super) use field::FieldInput;
mod find;
mod header;
mod images;
mod ink;
mod input;
mod links;
mod menus;
mod movement;
mod navigation;
mod pen;
use castle_app_model::saving;
pub(super) mod session;
mod surface;
#[cfg(test)]
mod tests;
mod touch;

/// Moves the caret, or with `select` that end of the selection.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = castle_note, no_json)]
struct Move {
    step: Step,
    select: bool,
}

#[derive(Clone, PartialEq, Action)]
#[action(namespace = castle_note, no_json)]
struct Erase(Step);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = castle_note, no_json)]
struct Format(MarkKind);

actions!(castle_note, [Indent, Outdent, LineBreak, PasteLiteral]);

// The header is a row of the same list. Its controls must be able to receive
// Enter and Tab without inserting a paragraph or indenting the body.
const CONTEXT: &str = "CastleNoteEditor && !CastleNoteHeader";
/// For keys that Castle uses too. In a note that has only just opened, they
/// still do what they do on any other page, such as going back. Return would
/// change the text there when it is held a little longer to open the note.
const WORKING: &str = "CastleNoteEditor && CastleTextInput && !CastleNoteHeader";
const INDENT: &str = "CastleNoteEditor && CastleTextInput && !CastleNoteHeader && !Dialog";

pub(super) fn bind_keys(cx: &mut App) {
    let steps = [
        ("left", "shift-left", Step::Character { forward: false }),
        ("right", "shift-right", Step::Character { forward: true }),
        ("alt-left", "shift-alt-left", Step::Word { forward: false }),
        ("alt-right", "shift-alt-right", Step::Word { forward: true }),
        (
            "cmd-left",
            "shift-cmd-left",
            Step::LineEdge { forward: false },
        ),
        (
            "cmd-right",
            "shift-cmd-right",
            Step::LineEdge { forward: true },
        ),
        ("home", "shift-home", Step::LineEdge { forward: false }),
        ("end", "shift-end", Step::LineEdge { forward: true }),
        ("up", "shift-up", Step::Line { forward: false }),
        ("down", "shift-down", Step::Line { forward: true }),
        ("alt-up", "shift-alt-up", Step::Block { forward: false }),
        ("alt-down", "shift-alt-down", Step::Block { forward: true }),
        ("cmd-up", "shift-cmd-up", Step::Document { forward: false }),
        (
            "cmd-down",
            "shift-cmd-down",
            Step::Document { forward: true },
        ),
        ("pageup", "shift-pageup", Step::Page { forward: false }),
        ("pagedown", "shift-pagedown", Step::Page { forward: true }),
    ];
    let shared = [
        "alt-left",
        "alt-right",
        "shift-left",
        "shift-right",
        "shift-cmd-left",
        "shift-cmd-right",
        "cmd-b",
        "cmd-e",
        "enter",
    ];
    let context = |keys| {
        Some(if shared.contains(&keys) {
            WORKING
        } else {
            CONTEXT
        })
    };
    for (keys, select_keys, step) in steps {
        cx.bind_keys(
            [(keys, false), (select_keys, true)]
                .map(|(keys, select)| KeyBinding::new(keys, Move { step, select }, context(keys))),
        );
    }
    let erases = [
        ("backspace", Step::Character { forward: false }),
        ("shift-backspace", Step::Character { forward: false }),
        ("delete", Step::Character { forward: true }),
        ("alt-backspace", Step::Word { forward: false }),
        ("alt-delete", Step::Word { forward: true }),
        ("cmd-backspace", Step::LineEdge { forward: false }),
    ];
    cx.bind_keys(erases.map(|(keys, step)| KeyBinding::new(keys, Erase(step), Some(CONTEXT))));
    let formats = [
        ("cmd-b", MarkKind::Bold),
        ("cmd-i", MarkKind::Italic),
        ("shift-cmd-x", MarkKind::Strike),
        ("cmd-e", MarkKind::Code),
    ];
    cx.bind_keys(formats.map(|(keys, kind)| KeyBinding::new(keys, Format(kind), context(keys))));
    cx.bind_keys([
        // Let Kit activate a focused button on key-up. Text inputs install
        // their own Enter binding below this context.
        KeyBinding::new("enter", gpui::NoAction {}, Some("CastleNoteHeader")),
        KeyBinding::new("enter", Newline, context("enter")),
        KeyBinding::new("shift-enter", LineBreak, Some(CONTEXT)),
        // In a dialog, Tab stays in the form's focus cycle.
        KeyBinding::new("tab", Indent, Some(INDENT)),
        KeyBinding::new("shift-tab", Outdent, Some(INDENT)),
        KeyBinding::new("cmd-a", SelectAll, Some(CONTEXT)),
        KeyBinding::new("cmd-c", Copy, Some(CONTEXT)),
        KeyBinding::new("cmd-x", Cut, Some(CONTEXT)),
        KeyBinding::new("cmd-v", Paste, Some(CONTEXT)),
        KeyBinding::new("ctrl-v", Paste, Some(CONTEXT)),
        KeyBinding::new("shift-cmd-v", PasteLiteral, Some(CONTEXT)),
        KeyBinding::new("cmd-z", Undo, Some(CONTEXT)),
        KeyBinding::new("shift-cmd-z", Redo, Some(CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
    ]);
}

/// The text is 660 px wide, with the insets of the page beside it.
pub(super) const PAGE_WIDTH: Pixels = px(748.);
/// Rows of the list above the first block.
const HEADER_ROWS: usize = 1;

/// What happens to the keyboard when a note opens.
#[derive(Clone, Copy, Default, PartialEq)]
enum Opening {
    /// It stays where it is.
    #[default]
    Read,
    /// It goes to the text, which stays where it is on the page.
    Continue,
    /// It goes to the start of the text.
    Write,
}

pub(super) enum NoteEvent {
    Edited,
    Undo,
    Redo,
    /// Ink was added or erased.
    Drew,
    /// Another window or app has the keyboard now.
    Left,
    Returned,
}

pub(super) struct NoteEditor {
    focus: FocusHandle,
    state: EditorState,
    edit_generation: u64,
    host: Host,
    field: Option<field::Field>,
    header: Option<header::Header>,
    opening: Opening,
    /// The selection and the number of edits when the keyboard came here with
    /// the note. It is gone once anything has been done in the text.
    untouched: Option<(Selection, u64)>,
    jump: Option<castle_runtime::Position>,
    destination: Option<(BlockId, Instant)>,
    connections_below: bool,
    find: find::Find,
    menu: Option<menus::Menu>,
    form: Option<links::Form>,
    hover: links::Hover,
    anchor: Option<gpui::Bounds<Pixels>>,
    dismissed: Option<castle_runtime::Selection>,
    images: images::Images,
    ink: ink::Ink,
    numbering: Numbering,
    /// What each block's texts are drawn from, until the block changes.
    rows: Vec<Option<Rc<[BlockNode]>>>,
    context: RenderContext,
    geometry: HashMap<u64, LeafGeometry>,
    sharing_caret: bool,
    peers: Vec<(castle_runtime::NoteCaret, String)>,
    tables: HashMap<BlockId, gpui::ScrollHandle>,
    list: ListState,
    pen: Pen,
    /// The caret stands at the end of a wrapped line, not at the start of the
    /// next one.
    upstream: bool,
    /// Where vertical movement started, kept while it goes on.
    goal_x: Option<Pixels>,
    pending_lines: Option<PendingLines>,
    composing: Option<Composing>,
    touch: touch::Touch,
    drag: Option<Drag>,
    pressed_link: Option<PressedLink>,
    /// How many more layouts may scroll to the caret.
    reveal: usize,
    /// Whether the keyboard was here when the pointer was pressed.
    had_focus: bool,
    activation: Option<Subscription>,
    window: Option<AnyWindowHandle>,
}

impl NoteEditor {
    #[cfg(test)]
    fn new(source: &str, host: Host, cx: &mut Context<Self>) -> Self {
        let state = EditorState::for_note(source, &host.source_file);
        Self::from_state(state, host, cx)
    }

    fn from_state(state: EditorState, host: Host, cx: &mut Context<Self>) -> Self {
        let blocks = state.document().blocks();
        let count = blocks.len();
        Self {
            focus: cx.focus_handle().tab_stop(true),
            edit_generation: 0,
            field: None,
            header: None,
            opening: Opening::default(),
            untouched: None,
            jump: None,
            destination: None,
            connections_below: false,
            find: find::Find::default(),
            menu: None,
            form: None,
            hover: links::Hover::default(),
            anchor: None,
            dismissed: None,
            images: images::Images::default(),
            ink: ink::Ink::new(blocks, cx),
            numbering: Numbering::of(blocks),
            rows: vec![None; count],
            context: blocks::render_context(&host, cx),
            geometry: HashMap::new(),
            sharing_caret: false,
            peers: Vec::new(),
            tables: HashMap::new(),
            // The header stands above the blocks, and room to click below.
            list: ListState::new(count + HEADER_ROWS + 1, ListAlignment::Top, px(400.)),
            pen: Pen::default(),
            upstream: false,
            goal_x: None,
            pending_lines: None,
            composing: None,
            touch: touch::Touch::default(),
            drag: None,
            pressed_link: None,
            reveal: 0,
            had_focus: false,
            activation: None,
            window: None,
            state,
            host,
        }
    }

    fn document(&self) -> &NoteDocument {
        self.state.document()
    }

    fn horizontal_inset(&self, window: &Window) -> Pixels {
        match &self.field {
            Some(field) => field.card_zoom.map_or(px(8.), |zoom| px(CARD_SIDES * zoom)),
            None => FormFactor::current()
                .metrics()
                .reader_inset_x
                .to_pixels(window.rem_size()),
        }
    }

    /// Shows another version of the note's file.
    fn take_in(
        &mut self,
        markdown: &str,
        shared: bool,
        merged: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.stop_composing();
        self.drag = None;
        self.touch.cancel();
        // The page holds on to the first visible block that is in both.
        let top = self.list.logical_scroll_top();
        let blocks = self.state.document().blocks();
        let first = top.item_ix.saturating_sub(HEADER_ROWS);
        let visible = blocks.iter().skip(first).take(60);
        let visible = visible.map(Block::id).collect::<Vec<_>>();
        let version = NoteDocument::read(markdown);
        if shared {
            self.state
                .take_in_shared(version, merged.map(NoteDocument::read));
        } else {
            self.state.take_in(version);
        }
        self.refresh_header();
        self.follow_document();
        let document = self.state.document();
        let mut kept = visible.iter().enumerate();
        let kept = kept.find_map(|(nth, id)| Some((nth, document.index_of(*id)?)));
        if top.item_ix >= HEADER_ROWS
            && let Some((nth, index)) = kept
        {
            self.list.scroll_to(ListOffset {
                item_ix: (index + HEADER_ROWS).saturating_sub(nth),
                offset_in_item: top.offset_in_item,
            });
        }
        cx.notify();
    }

    /// Links can lead elsewhere when the library changes.
    pub(super) fn set_snapshot(&mut self, snapshot: &Arc<AppSnapshot>, cx: &mut Context<Self>) {
        let current = self.host.snapshot.as_ref();
        if current.is_some_and(|current| Arc::ptr_eq(current, snapshot)) {
            return;
        }
        if self.field.is_some()
            && let Some(note) = snapshot.note_by_id(&self.host.note_id)
        {
            self.host.source_file.clone_from(&note.source_file);
        }
        self.host.snapshot = Some(snapshot.clone());
        self.find.refresh(&self.state, &self.host);
        self.rows.fill(None);
        self.list.remeasure();
        cx.notify();
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        if self.follow_document() {
            cx.emit(NoteEvent::Edited);
            cx.notify();
        }
    }

    /// Brings everything beside the document in line with it. Returns whether
    /// it changed.
    fn follow_document(&mut self) -> bool {
        let changes = self.state.take_changes();
        if changes.is_empty() {
            return false;
        }
        self.edit_generation += 1;
        if let Some(field) = &mut self.field {
            field.markdown.take();
        }
        self.touch.content_changed = true;
        self.touch.cancel();
        self.menu = None;
        self.form = None;
        self.hover = Default::default();
        self.dismissed = None;
        self.images.changed();
        for (range, count) in changes {
            self.replace_rows(range, count);
        }
        self.follow_ink();
        let numbering = Numbering::of(self.state.document().blocks());
        if !numbering.has_same_footnotes(&self.numbering) {
            self.rows.fill(None);
        }
        self.numbering = numbering;
        self.find.refresh(&self.state, &self.host);
        true
    }

    fn replace_rows(&mut self, range: Range<usize>, count: usize) {
        if range.len() != count && !self.tables.is_empty() {
            self.tables
                .retain(|id, _| self.state.document().index_of(*id).is_some());
        }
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
        self.list.remeasure_items(row - 1..row + count + 1);
    }

    /// The caret or the selection is somewhere else.
    fn moved(&mut self, cx: &mut Context<Self>) {
        self.destination = None;
        self.stop_composing();
        self.dismissed = None;
        self.reveal = 3;
        cx.notify();
    }

    fn accepts_inline_object(&self, selection: Selection) -> bool {
        let (a, b) = (selection.anchor, selection.head);
        if a.block != b.block || a.cell != b.cell {
            return false;
        }
        let Some(index) = self.document().index_of(a.block) else {
            return false;
        };
        let Some(text) = self.document().blocks()[index].text_at(a.cell) else {
            return false;
        };
        !text.marks.iter().any(|mark| {
            mark.kind == MarkKind::Code
                && mark.range.start < a.offset.max(b.offset)
                && mark.range.end > a.offset.min(b.offset)
        })
    }

    fn after_edit(&mut self, cx: &mut Context<Self>) {
        self.upstream = false;
        self.goal_x = None;
        self.pending_lines = None;
        self.edited(cx);
        self.moved(cx);
    }

    fn edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut EditorState)) {
        change(&mut self.state);
        self.after_edit(cx);
    }

    /// Undoes, or does again.
    fn undo(&mut self, is_undo: bool, cx: &mut Context<Self>) {
        let is_done = if is_undo {
            self.state.undo()
        } else {
            self.state.redo()
        };
        if is_done {
            // It can be the frontmatter alone that changed.
            self.refresh_header();
            if self.follow_document() {
                self.upstream = false;
                self.goal_x = None;
                self.pending_lines = None;
                self.moved(cx);
            }
            cx.emit(if is_undo {
                NoteEvent::Undo
            } else {
                NoteEvent::Redo
            });
            cx.notify();
        }
    }

    fn erase(&mut self, step: Step, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let line_start = self.line_edge(false).position;
        match step {
            Step::Word { forward: false } => self.state.backspace(Unit::Word, now),
            Step::Word { .. } => self.state.delete_forward(Unit::Word, now),
            Step::LineEdge { .. }
                if self.state.selection().is_caret()
                    && line_start != self.state.selection().head =>
            {
                self.state.delete(line_start, now);
            }
            Step::Character { forward: true } => self.state.delete_forward(Unit::Character, now),
            _ => self.state.backspace(Unit::Character, now),
        }
        self.after_typing("", cx);
    }

    fn copy(&self, cx: &mut Context<Self>) {
        if let Some(text) = self.state.copy() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn cut(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.state.cut() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.after_edit(cx);
        }
    }

    fn paste(&mut self, is_literal: bool, cx: &mut Context<Self>) {
        let selection = self.state.selection();
        let allow_images = !is_literal && self.accepts_inline_object(selection);
        let Some(paste) = clipboard::read(cx, allow_images) else {
            return;
        };
        match paste {
            clipboard::Paste::Images(sources) => self.import_images(selection, Some(sources), cx),
            clipboard::Paste::Text(text) => self.edit(cx, |state| {
                if is_literal {
                    state.paste_literal(&text);
                } else {
                    state.paste(&text);
                }
            }),
        }
    }

    /// Gives the keyboard back to the rest of the app.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = self.host.app.clone();
        if app
            .update(cx, |app, cx| app.focus_shell(window, cx))
            .is_err()
        {
            window.blur(cx);
        }
        cx.notify();
    }

    fn toggle_checked(&mut self, block: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        self.state.toggle_checked(block);
        self.edited(cx);
        if self.had_focus {
            window.focus(&self.focus, cx);
        }
    }

    /// Goes from a footnote's text to where its number stands.
    fn show_reference(&mut self, label: &str, cx: &mut Context<Self>) {
        if let Some(row) = self.footnote_row(label, false) {
            self.show_row(row, cx);
        }
    }

    fn row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let blocks = self.state.document().blocks();
        let block = &blocks[index];
        let head = self.state.selection().head;
        let composing = self.composing.as_ref().filter(|_| head.block == block.id());
        let composing = composing.map(|composing| (head.cell, &composing.range));
        let is_shown = |block: &&Block| !blocks::is_hidden(block);
        let previous = blocks[..index].iter().rfind(is_shown);
        let metrics = blocks::RowMetrics::new(block, previous, self.compact_field());
        let leaves = self.rows[index]
            .get_or_insert_with(|| {
                blocks::leaves(block, &self.host, &self.numbering, metrics, composing).into()
            })
            .clone();
        let pen = (head.block == block.id() && self.writes(window))
            .then(|| block.leaves().position(|(cell, _)| cell == head.cell))
            .flatten();
        let layout = RowLayout {
            metrics,
            gray: self.reading_gray(block),
            on_white: self.on_white(index, window),
            pen,
            accessible: self.accessible_row(block, window),
            scroll: matches!(block.content(), castle_runtime::Content::Table(_))
                .then(|| self.tables.entry(block.id()).or_default().clone()),
            previous,
            next: blocks[index + 1..].iter().find(is_shown),
        };
        let row = blocks::row(
            block,
            &leaves,
            layout,
            &self.numbering,
            &self.context,
            window,
            cx,
        );
        if let Some((id, start)) = self.destination
            && block.id() == id
            && let Some(color) = super::motion::destination_tint(start, window, cx)
        {
            return div()
                .debug_selector(|| "note-jump-highlight".into())
                .w_full()
                .rounded_sm()
                .bg(color)
                .child(row)
                .into_any_element();
        }
        row
    }
}

impl NoteEditor {
    /// The gray of a block's words. In compact fields they keep one color.
    fn reading_gray(&self, block: &Block) -> Option<u32> {
        if self.compact_field().is_some() {
            return None;
        }
        let key = |(cell, _)| self.geometry.get(&blocks::leaf_key(block.id(), cell));
        let texts = block.leaves().filter_map(key);
        let bounds = texts
            .map(LeafGeometry::bounds)
            .reduce(|all, text| all.union(&text));
        self.pen.gray(bounds)
    }

    /// The parts of a block's texts that are on white: what is selected or
    /// found, and the letter under the cursor.
    fn on_white(&self, index: usize, window: &Window) -> Vec<(blocks::Cell, Range<usize>)> {
        if self.compact_field().is_some() {
            return Vec::new();
        }
        let block = &self.document().blocks()[index];
        let mut parts = self.selected_in(index);
        parts.extend(self.find.current_in(block.id()));
        parts.extend(block.leaves().filter_map(|(cell, _)| {
            let letter = self.letter_on_white(block.id(), cell, window)?;
            Some((cell, letter))
        }));
        parts
    }
}

impl EventEmitter<NoteEvent> for NoteEditor {}

impl super::dictation::Field for NoteEditor {
    type Anchor = (u64, castle_runtime::Selection);

    fn anchor(&self) -> Option<Self::Anchor> {
        Some((self.edit_generation, self.state.selection()))
    }

    fn insert_dictation(&mut self, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.edit(cx, |state| {
            let selection = state.selection();
            if selection.is_caret() {
                let (before, after) = state
                    .text_of(selection.head)
                    .split_at(selection.head.offset);
                state.paste_literal(&super::dictation::at_caret(text, before, after));
            } else {
                state.paste_literal(text);
            }
        });
    }
}

impl Focusable for NoteEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Whether the keyboard is in some other text or field.
fn types_elsewhere(window: &Window) -> bool {
    let contexts = window.context_stack();
    let mut contexts = contexts.iter();
    contexts.any(|context| context.contains("CastleTextInput") || context.contains("Input"))
}

impl Render for NoteEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.window = Some(window.window_handle());
        if self.field.is_some() {
            self.refresh_field_links(cx);
        } else {
            self.prepare_header(window, cx);
            self.sync_footer_rows();
            self.activation.get_or_insert_with(|| {
                cx.observe_window_activation(window, |_, window, cx| {
                    cx.emit(if window.is_window_active() {
                        NoteEvent::Returned
                    } else {
                        NoteEvent::Left
                    });
                })
            });
        }
        match std::mem::take(&mut self.opening) {
            Opening::Write => self.enter_body(window, cx),
            // Something else may have been opened to type in meanwhile.
            Opening::Continue if !types_elsewhere(window) => {
                window.focus(&self.focus, cx);
                self.untouched = Some((self.state.selection(), self.edit_generation));
            }
            _ => {}
        }
        let now = (self.state.selection(), self.edit_generation);
        self.untouched = self.untouched.filter(|before| *before == now);
        self.update_input(window);
        self.follow_pen(window);
        self.sharing_caret = self.focus.is_focused(window) && !self.ink.on();
        let view = cx.entity();
        let inset = self.horizontal_inset(window);
        let embedded = self.field.is_some();
        let auto_height = self.field.as_ref().and_then(|field| field.auto_height);
        let auto_grow = auto_height.is_some();
        let vertical = self.field.as_ref().map_or(px(0.), |field| {
            field.card_zoom.map_or(px(6.), |zoom| px(CARD_TOP * zoom))
        });
        let rows = list(self.list.clone(), {
            let view = view.clone();
            move |index, window, cx| {
                let content = view.update(cx, |editor, cx| {
                    let blocks = editor.rows.len();
                    match index.checked_sub(HEADER_ROWS) {
                        None if embedded => div().h(vertical).into_any_element(),
                        None => editor.render_header(window, cx),
                        Some(block) if block < blocks => editor.row(block, window, cx),
                        Some(_) if embedded => div().h(vertical).into_any_element(),
                        Some(row) => editor.footer(row - blocks, cx),
                    }
                });
                let page = div()
                    .w_full()
                    .when(!embedded, |el| el.max_w(PAGE_WIDTH))
                    .px(inset)
                    .child(content);
                let row = div().w_full().flex().justify_center().child(page);
                row.into_any_element()
            }
        })
        .w_full()
        .when(!auto_grow, |rows| rows.h_full())
        .when_some(auto_height, |rows, height| rows.h(height));
        let surface = Surface {
            view,
            child: rows.into_any_element(),
        };
        // Inline fields scroll with the surrounding form. Move the entire
        // document surface so its ink and text stay aligned during a pull.
        let surface = if embedded {
            surface.into_any_element()
        } else {
            crate::ui::elastic::elastic("note-surface", surface, &self.list).into_any_element()
        };
        let editor = div()
            .id("note-editor")
            .debug_selector(|| "note-editor".into())
            .role(Role::Document)
            .when_some(self.field.as_ref(), |el, field| el.aria_label(field.label))
            .key_context(match self.untouched {
                Some(_) => "CastleNoteEditor",
                None => "CastleTextInput CastleNoteEditor",
            })
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .capture_any_mouse_down(cx.listener(|this, _, window, _| {
                this.had_focus = this.focus.is_focused(window);
                this.untouched = None;
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_action(cx.listener(|this, action: &Move, window, cx| {
                if !this.menu_move(action.step, action.select, cx) {
                    this.move_by(action.step, action.select, window, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &Erase, _, cx| this.erase(action.0, cx)))
            .on_action(cx.listener(|this, action: &Format, _, cx| {
                this.edit(cx, |state| state.toggle(action.0.clone()));
            }))
            .on_action(cx.listener(|this, _: &ToggleSearchPalette, window, cx| {
                if !this.focus.is_focused(window) || !this.edit_current_link(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &Newline, window, cx| {
                if !this.accept(window, cx) {
                    this.edit(cx, EditorState::enter);
                }
            }))
            .on_action(cx.listener(|this, _: &LineBreak, _, cx| {
                this.edit(cx, EditorState::line_break);
            }))
            // Tab never leaves the text. Escape does, and Tab goes on from there.
            .on_action(cx.listener(|this, _: &Indent, window, cx| {
                if this.accept(window, cx) {
                    return;
                }
                this.edit(cx, |state| {
                    state.indent(false);
                });
            }))
            .on_action(cx.listener(|this, _: &Outdent, _, cx| {
                this.edit(cx, |state| {
                    state.indent(true);
                });
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.stop_composing();
                this.menu = None;
                this.dismissed = None;
                this.state.select_all();
                this.goal_x = None;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Cut, _, cx| this.cut(cx)))
            .on_action(cx.listener(|this, _: &Paste, _, cx| this.paste(false, cx)))
            .on_action(cx.listener(|this, _: &PasteLiteral, _, cx| this.paste(true, cx)))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.undo(true, cx)))
            .on_action(cx.listener(|this, _: &Redo, _, cx| this.undo(false, cx)))
            .on_action(cx.listener(|this, _: &Cancel, window, cx| this.cancel_tools(window, cx)))
            .on_drop(cx.listener(Self::drop_tab_link))
            .on_drop(
                cx.listener(|view, paths: &gpui::ExternalPaths, window, cx| {
                    view.drop_images(paths, window, cx)
                }),
            )
            .w_full()
            .when(!auto_grow, |el| el.h_full().min_h_0().flex_1())
            .when(auto_grow, |el| el.relative().flex_none())
            .when_some(
                self.field.as_ref().filter(|_| {
                    auto_grow && !self.focus.is_focused(window) && self.markdown().is_empty()
                }),
                |el, field| {
                    el.child(
                        div()
                            .absolute()
                            .left(inset)
                            .top(vertical)
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .child(field.label),
                    )
                },
            )
            .child(surface);
        let editor = if embedded {
            editor.into_any_element()
        } else {
            let page = div().relative().w_full().flex_1().min_h_0();
            page.flex()
                .flex_col()
                .child(editor)
                .children(self.ink_surface(window, cx))
                .into_any_element()
        };
        div()
            .when_some(self.field.as_ref(), |el, field| {
                el.track_focus(&field.scope)
            })
            .flex()
            .flex_col()
            .w_full()
            .when(!auto_grow, |el| el.h_full().min_h_0().flex_1())
            .when(auto_grow, |el| el.flex_none())
            .on_action(cx.listener(|view, _: &FocusSearch, window, cx| view.open_find(window, cx)))
            .on_action(cx.listener(|view, _: &FindNext, window, cx| view.step_find(1, window, cx)))
            .on_action(
                cx.listener(|view, _: &FindPrevious, window, cx| view.step_find(-1, window, cx)),
            )
            .children(self.find_bar(cx))
            .children(self.image_notice(cx))
            .child(editor)
            .children(self.keyboard_bar(window, cx))
            .children(self.tools(window, cx))
    }
}
