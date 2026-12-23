//! The unified note view, where reading and editing happen in one place.

use std::{collections::HashMap, ops::Range, rc::Rc, sync::Arc, time::Instant};

use castle_runtime::{AppSnapshot, Block, BlockId, EditorState, MarkKind, NoteDocument, Unit};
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
    surface::{Drag, PressedLink, Surface},
};
use super::{
    actions::{Cancel, FindNext, FindPrevious, FocusSearch, ToggleSearchPalette},
    form_factor::FormFactor,
    text_input::{Copy, Cut, Newline, Paste, Redo, SelectAll, Undo},
};
use crate::theme::*;

mod accessibility;
mod bar;
mod blocks;
mod find;
mod header;
mod images;
mod input;
mod links;
mod menus;
mod movement;
mod navigation;
mod saving;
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
    for (keys, select_keys, step) in steps {
        cx.bind_keys(
            [(keys, false), (select_keys, true)]
                .map(|(keys, select)| KeyBinding::new(keys, Move { step, select }, Some(CONTEXT))),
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
    cx.bind_keys(formats.map(|(keys, kind)| KeyBinding::new(keys, Format(kind), Some(CONTEXT))));
    cx.bind_keys([
        // Let Kit activate a focused button on key-up. Text inputs install
        // their own Enter binding below this context.
        KeyBinding::new("enter", gpui::NoAction {}, Some("CastleNoteHeader")),
        KeyBinding::new("enter", Newline, Some(CONTEXT)),
        KeyBinding::new("shift-enter", LineBreak, Some(CONTEXT)),
        KeyBinding::new("tab", Indent, Some(CONTEXT)),
        KeyBinding::new("shift-tab", Outdent, Some(CONTEXT)),
        KeyBinding::new("cmd-a", SelectAll, Some(CONTEXT)),
        KeyBinding::new("cmd-c", Copy, Some(CONTEXT)),
        KeyBinding::new("cmd-x", Cut, Some(CONTEXT)),
        KeyBinding::new("cmd-v", Paste, Some(CONTEXT)),
        KeyBinding::new("shift-cmd-v", PasteLiteral, Some(CONTEXT)),
        KeyBinding::new("cmd-z", Undo, Some(CONTEXT)),
        KeyBinding::new("shift-cmd-z", Redo, Some(CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
    ]);
}

const PAGE_WIDTH: Pixels = px(780.);
/// Rows of the list above the first block.
const HEADER_ROWS: usize = 1;

pub(super) enum NoteEvent {
    Edited,
    /// Another window or app has the keyboard now.
    Left,
    Returned,
}

pub(super) struct NoteEditor {
    focus: FocusHandle,
    state: EditorState,
    host: Host,
    header: Option<header::Header>,
    focus_new_body: bool,
    jump: Option<castle_runtime::Position>,
    destination: Option<(BlockId, Instant)>,
    connections_below: bool,
    reading_progress: bool,
    find: find::Find,
    menu: Option<menus::Menu>,
    form: Option<links::Form>,
    hover: links::Hover,
    anchor: Option<gpui::Bounds<Pixels>>,
    dismissed: Option<castle_runtime::Selection>,
    images: images::Images,
    numbering: Numbering,
    /// What each block's texts are drawn from, until the block changes.
    rows: Vec<Option<Rc<[BlockNode]>>>,
    context: RenderContext,
    geometry: HashMap<u64, LeafGeometry>,
    tables: HashMap<BlockId, gpui::ScrollHandle>,
    list: ListState,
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
    fn new(source: &str, host: Host, cx: &mut Context<Self>) -> Self {
        let state = EditorState::for_note(source, &host.source_file);
        let blocks = state.document().blocks();
        let count = blocks.len();
        Self {
            focus: cx.focus_handle().tab_stop(true),
            header: None,
            focus_new_body: false,
            jump: None,
            destination: None,
            connections_below: false,
            reading_progress: false,
            find: find::Find::default(),
            menu: None,
            form: None,
            hover: links::Hover::default(),
            anchor: None,
            dismissed: None,
            images: images::Images::default(),
            numbering: Numbering::of(blocks),
            rows: vec![None; count],
            context: blocks::render_context(&host, cx),
            geometry: HashMap::new(),
            tables: HashMap::new(),
            // The header stands above the blocks, and room to click below.
            list: ListState::new(count + HEADER_ROWS + 1, ListAlignment::Top, px(400.)),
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

    /// Shows another version of the note's file.
    fn take_in(&mut self, markdown: &str, cx: &mut Context<Self>) {
        self.stop_composing();
        self.drag = None;
        self.touch.cancel();
        // The page holds on to the first visible block that is in both.
        let top = self.list.logical_scroll_top();
        let blocks = self.state.document().blocks();
        let first = top.item_ix.saturating_sub(HEADER_ROWS);
        let visible = blocks.iter().skip(first).take(60);
        let visible = visible.map(Block::id).collect::<Vec<_>>();
        self.state.take_in(NoteDocument::read(markdown));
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
            cx.emit(NoteEvent::Edited);
            cx.notify();
        }
    }

    fn erase(&mut self, step: Step, cx: &mut Context<Self>) {
        let now = Instant::now();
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
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        if !is_literal && self.paste_image(&item, cx) {
            return;
        }
        let Some(text) = item.text() else {
            return;
        };
        self.edit(cx, |state| {
            if is_literal {
                state.paste_literal(&text);
            } else {
                state.paste(&text);
            }
        });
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
        let leaves = self.rows[index]
            .get_or_insert_with(|| {
                blocks::leaves(block, &self.host, &self.numbering, composing).into()
            })
            .clone();
        let is_shown = |block: &&Block| !blocks::is_hidden(block);
        let layout = RowLayout {
            accessible: self.accessible_row(block, window),
            scroll: matches!(block.content(), castle_runtime::Content::Table(_))
                .then(|| self.tables.entry(block.id()).or_default().clone()),
            previous: blocks[..index].iter().rfind(is_shown),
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

impl EventEmitter<NoteEvent> for NoteEditor {}

impl Focusable for NoteEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for NoteEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.window = Some(window.window_handle());
        self.prepare_header(window, cx);
        if std::mem::take(&mut self.focus_new_body) {
            self.enter_body(window, cx);
        }
        self.update_input(window);
        self.activation.get_or_insert_with(|| {
            cx.observe_window_activation(window, |_, window, cx| {
                cx.emit(if window.is_window_active() {
                    NoteEvent::Returned
                } else {
                    NoteEvent::Left
                });
            })
        });
        let view = cx.entity();
        let inset = FormFactor::current().metrics().reader_inset_x;
        let rows = list(self.list.clone(), {
            let view = view.clone();
            move |index, window, cx| {
                let content = view.update(cx, |editor, cx| {
                    let blocks = editor.rows.len();
                    match index.checked_sub(HEADER_ROWS) {
                        None => editor.render_header(window, cx),
                        Some(block) if block < blocks => editor.row(block, window, cx),
                        Some(_) => editor.footer(cx),
                    }
                });
                let page = div().w_full().max_w(PAGE_WIDTH).px(inset).child(content);
                let row = div().w_full().flex().justify_center().child(page);
                row.into_any_element()
            }
        })
        .size_full();
        let editor = div()
            .id("note-editor")
            .debug_selector(|| "note-editor".into())
            .role(Role::Document)
            .key_context("CastleTextInput CastleNoteEditor")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .capture_any_mouse_down(cx.listener(|this, _, window, _| {
                this.had_focus = this.focus.is_focused(window);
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
            .on_drop(
                cx.listener(|view, paths: &gpui::ExternalPaths, window, cx| {
                    view.drop_images(paths, window, cx)
                }),
            )
            .size_full()
            .min_h_0()
            .flex_1()
            .bg(rgb(CANVAS))
            .child(Surface {
                view,
                child: rows.into_any_element(),
            });
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .flex_1()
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
