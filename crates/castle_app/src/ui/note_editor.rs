//! The unified note view, where reading and editing happen in one place.

use std::{collections::HashMap, ops::Range, rc::Rc, sync::Arc, time::Instant};

use castle_runtime::{
    AppSnapshot, Block, BlockId, CatalogNote, EditorState, MarkKind, NoteDocument, Unit,
};
use gpui::{
    Action, AnyElement, App, ClipboardItem, Context, CursorStyle, FocusHandle, Focusable, Global,
    IntoElement, KeyBinding, ListAlignment, ListState, MouseButton, Pixels, Render, Role,
    SharedString, Window, actions, div, list, prelude::*, px, rgb,
};
use gpui_kit::base::text::editor_host::{BlockNode, LeafGeometry, RenderContext};

use self::{
    blocks::{Host, Neighbors, Numbering},
    movement::{PendingLines, Step},
    surface::{Composing, Drag, PressedLink, Surface},
};
use super::{
    CastleApp,
    actions::Cancel,
    form_factor::FormFactor,
    markdown_help,
    text_input::{Copy, Cut, Newline, Paste, Redo, SelectAll, Undo},
};
use crate::theme::*;

mod blocks;
mod movement;
// The app starts using it with the next task of the plan.
#[cfg_attr(not(test), expect(dead_code))]
mod saving;
mod surface;
#[cfg(test)]
mod tests;

/// Present when notes open in this view instead of the reader.
pub(super) struct UnifiedNotes;

impl Global for UnifiedNotes {}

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

const CONTEXT: &str = "CastleNoteEditor";

pub(super) fn bind_keys(cx: &mut App) {
    if std::env::var_os("CASTLE_NOTE_EDITOR").is_some_and(|value| value == "1") {
        cx.set_global(UnifiedNotes);
    }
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
    /// The caret stands at the end of a wrapped line, not at the start of the
    /// next one.
    upstream: bool,
    /// Where vertical movement started, kept while it goes on.
    goal_x: Option<Pixels>,
    pending_lines: Option<PendingLines>,
    composing: Option<Composing>,
    drag: Option<Drag>,
    pressed_link: Option<PressedLink>,
    /// How many more layouts may scroll to the caret.
    reveal: usize,
    /// Whether the keyboard was here when the pointer was pressed.
    had_focus: bool,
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
            upstream: false,
            goal_x: None,
            pending_lines: None,
            composing: None,
            drag: None,
            pressed_link: None,
            reveal: 0,
            had_focus: false,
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
        self.list.remeasure_items(row - 1..row + count + 1);
    }

    /// The caret or the selection is somewhere else.
    fn moved(&mut self, cx: &mut Context<Self>) {
        self.composing = None;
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

    fn erase(&mut self, step: Step, cx: &mut Context<Self>) {
        let now = Instant::now();
        let line_start = self.line_edge(false).position;
        self.edit(cx, |state| match step {
            Step::Word { forward: false } => state.backspace(Unit::Word, now),
            Step::Word { .. } => state.delete_forward(Unit::Word, now),
            Step::LineEdge { .. }
                if state.selection().is_caret() && line_start != state.selection().head =>
            {
                state.delete(line_start, now);
            }
            Step::Character { forward: true } => state.delete_forward(Unit::Character, now),
            _ => state.backspace(Unit::Character, now),
        });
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
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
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
        #[cfg(test)]
        cx.set_global(tests::Opened(editor.clone()));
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
            .key_context("CastleTextInput CastleNoteEditor")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .capture_any_mouse_down(cx.listener(|this, _, window, _| {
                this.had_focus = this.focus.is_focused(window);
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_action(cx.listener(|this, action: &Move, window, cx| {
                this.move_by(action.step, action.select, window, cx);
            }))
            .on_action(cx.listener(|this, action: &Erase, _, cx| this.erase(action.0, cx)))
            .on_action(cx.listener(|this, action: &Format, _, cx| {
                this.edit(cx, |state| state.toggle(action.0.clone()));
            }))
            .on_action(cx.listener(|this, _: &Newline, _, cx| {
                this.edit(cx, EditorState::enter);
            }))
            .on_action(cx.listener(|this, _: &LineBreak, _, cx| {
                this.edit(cx, EditorState::line_break);
            }))
            // Tab never leaves the text. Escape does, and Tab goes on from there.
            .on_action(cx.listener(|this, _: &Indent, _, cx| {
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
                this.state.select_all();
                this.goal_x = None;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Cut, _, cx| this.cut(cx)))
            .on_action(cx.listener(|this, _: &Paste, _, cx| this.paste(false, cx)))
            .on_action(cx.listener(|this, _: &PasteLiteral, _, cx| this.paste(true, cx)))
            .on_action(cx.listener(|this, _: &Undo, _, cx| {
                this.edit(cx, |state| {
                    state.undo();
                });
            }))
            .on_action(cx.listener(|this, _: &Redo, _, cx| {
                this.edit(cx, |state| {
                    state.redo();
                });
            }))
            .on_action(cx.listener(|this, _: &Cancel, window, cx| this.leave(window, cx)))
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
