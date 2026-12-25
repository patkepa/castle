//! Drawing over a note. A stroke belongs to the character nearest its center,
//! so it stays with that place in the text however the lines wrap. In the
//! file, blocks are counted, since the file does not name them.
use std::collections::HashMap;

use castle_runtime::{ATOM, Atom, BlockId, DrawingChange, DrawingFile, DrawingPage, Position};
use gpui::{
    Bounds, Context, Div, FocusHandle, Pixels, Point, SharedString, Window, div, point, prelude::*,
    px, rgb,
};
use gpui_kit::{base::text::editor_host::CaretAffinity, component::button::Button};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;

use super::{HEADER_ROWS, NoteEditor, NoteEvent, PAGE_WIDTH, blocks::is_hidden};
use crate::{
    route::Route,
    theme::*,
    ui::{
        CastleApp,
        ink::{self, Action, Frame, Kind, Layer, Pointer, Tool, Tools},
    },
};

/// What a stroke is measured from, in pixels.
#[derive(Clone, Copy, PartialEq)]
enum Pin {
    /// The corner of the title and properties.
    Header,
    /// The top left of a character.
    Text(Position),
    /// The corner of an image, a divider or anything else without text.
    Block(BlockId),
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "lowercase")]
enum FilePin {
    Header,
    Text {
        block: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cell: Option<(usize, usize)>,
        offset: usize,
    },
    Block {
        block: usize,
    },
}

pub(super) struct Ink {
    tools: Tools,
    layer: Layer<Pin>,
    /// The strokes in the file, by ID.
    filed: HashMap<String, Value>,
    focus: FocusHandle,
    /// Where the note was last drawn, and the left edge of its text.
    page: Bounds<Pixels>,
    left: Pixels,
}

impl Ink {
    pub(super) fn new(cx: &mut Context<NoteEditor>) -> Self {
        Self {
            tools: Tools::default(),
            layer: Layer::default(),
            filed: HashMap::new(),
            focus: cx.focus_handle(),
            page: Bounds::default(),
            left: px(0.),
        }
    }

    pub(super) fn on(&self) -> bool {
        self.tools.tool.is_some()
    }
}

impl NoteEditor {
    fn file_pin(pin: &Pin, numbers: &HashMap<BlockId, usize>) -> Value {
        let number = |block: &BlockId| numbers.get(block).copied().unwrap_or_default();
        let pin = match pin {
            Pin::Header => FilePin::Header,
            Pin::Text(at) => FilePin::Text {
                block: number(&at.block),
                cell: at.cell,
                offset: at.offset,
            },
            Pin::Block(block) => FilePin::Block {
                block: number(block),
            },
        };
        serde_json::to_value(pin).unwrap_or_default()
    }

    /// Shows the ink that the note's file has, in place of any other.
    pub(super) fn show_ink(&mut self, file: &DrawingFile, cx: &mut Context<Self>) {
        let numbers = self.document().numbers_in_file();
        // Empty paragraphs share a number with the block they stand before.
        let block = |number: usize| {
            let mut found = numbers.iter().rev();
            found.find(|(_, it)| *it <= number).map(|(id, _)| *id)
        };
        let pin = |value: &Value| {
            Some(match FilePin::deserialize(value).ok()? {
                FilePin::Header => Pin::Header,
                FilePin::Text {
                    block: number,
                    cell,
                    offset,
                } => block(number).map_or(Pin::Header, |block| {
                    Pin::Text(Position {
                        block,
                        cell,
                        offset,
                    })
                }),
                FilePin::Block { block: number } => block(number).map_or(Pin::Header, Pin::Block),
            })
        };
        let ink = &mut self.ink;
        ink.layer.load(|_| true, file, pin);
        ink.layer.forget_steps();
        let strokes = file.strokes.iter().filter_map(|stroke| {
            let id = stroke["id"].as_str()?;
            ink.layer.holds(id).then(|| (id.to_owned(), stroke.clone()))
        });
        ink.filed = strokes.collect();
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn has_ink(&self) -> bool {
        self.ink.layer.any(|_| true)
    }

    /// What the file lacks of the ink on the page.
    fn ink_change(&self) -> DrawingChange {
        let numbers = self.document().numbers_in_file().into_iter().collect();
        let strokes = self.ink.layer.values(|pin| Self::file_pin(pin, &numbers));
        let filed = &self.ink.filed;
        DrawingChange {
            remove: filed
                .keys()
                .filter(|id| !self.ink.layer.holds(id))
                .cloned()
                .collect(),
            put: strokes
                .into_iter()
                .filter(|(id, stroke)| filed.get(id) != Some(stroke))
                .map(|(_, stroke)| stroke)
                .collect(),
        }
    }

    fn ink_filed(&mut self, change: &DrawingChange) {
        for id in &change.remove {
            self.ink.filed.remove(id);
        }
        for stroke in &change.put {
            if let Some(id) = stroke["id"].as_str() {
                self.ink.filed.insert(id.to_owned(), stroke.clone());
            }
        }
    }

    pub(super) fn measure_ink(&mut self, page: Bounds<Pixels>, window: &Window) {
        let width = page.size.width.min(PAGE_WIDTH);
        self.ink.page = page;
        self.ink.left =
            page.left() + (page.size.width - width) / 2. + self.horizontal_inset(window);
    }

    pub(super) fn paint_ink(&self, window: &mut Window) {
        let picture = self.ink.layer.picture(|_| true);
        picture.paint(|pin| self.ink_frame(pin), window);
    }

    /// Where a pin is on the screen, if its row is laid out.
    fn ink_frame(&self, pin: &Pin) -> Option<Frame> {
        let corner = |row: usize| {
            let row = self.list.bounds_for_item(row)?;
            Some(point(self.ink.left, row.top()))
        };
        let origin = match pin {
            Pin::Header => corner(0)?,
            Pin::Block(block) => corner(self.document().index_of(*block)? + HEADER_ROWS)?,
            Pin::Text(at) => {
                // The words can have become shorter.
                let text = self.state.text_of(*at);
                let mut offset = at.offset.min(text.len());
                while !text.is_char_boundary(offset) {
                    offset -= 1;
                }
                self.geometry_of(*at)?.position_for_index(offset)
            }
        };
        Some(Frame {
            origin,
            scale: (1., 1.),
            clip: self.ink.page,
        })
    }

    /// The place in the note nearest to a point.
    fn ink_pin_near(&self, at: Point<Pixels>) -> Option<(Pin, Frame)> {
        let blocks = self.document().blocks();
        let distance =
            |row: &Bounds<Pixels>| (row.top() - at.y).max(at.y - row.bottom()).max(px(0.));
        let rows = (0..HEADER_ROWS + blocks.len()).filter(|row| {
            row.checked_sub(HEADER_ROWS)
                .is_none_or(|index| !is_hidden(&blocks[index]))
        });
        let (row, _) = rows
            .filter_map(|row| Some((row, distance(&self.list.bounds_for_item(row)?))))
            .min_by(|(_, a), (_, b)| f32::from(*a).total_cmp(&f32::from(*b)))?;
        let pin = match row.checked_sub(HEADER_ROWS) {
            None => Pin::Header,
            Some(index) => {
                let block = &blocks[index];
                let has_text = block.leaves().next().is_some();
                let text = has_text.then(|| self.character_near(at)).flatten();
                text.map_or(Pin::Block(block.id()), |at| {
                    if self.is_picture(at) {
                        Pin::Block(at.block)
                    } else {
                        Pin::Text(at)
                    }
                })
            }
        };
        Some((pin, self.ink_frame(&pin)?))
    }

    /// The character that a point is on, or else the closest one.
    fn character_near(&self, at: Point<Pixels>) -> Option<Position> {
        let (start, geometry) = self.leaf_near(at)?;
        if let Some(atom) = geometry.atom_at(at) {
            return Some(Position {
                offset: atom.start,
                ..start
            });
        }
        let text = self.state.text_of(start);
        let caret = geometry.caret_for_position(at);
        let here = geometry.position_for_caret(caret);
        let is_after =
            at.x < here.x || caret.affinity == CaretAffinity::Upstream || caret.index == text.len();
        let before = text[..caret.index].grapheme_indices(true).next_back();
        let before = before
            .map(|(offset, _)| offset)
            .filter(|offset| is_after && geometry.position_for_index(*offset).y == here.y);
        Some(Position {
            offset: before.unwrap_or(caret.index),
            ..start
        })
    }

    fn is_picture(&self, at: Position) -> bool {
        let document = self.document();
        let block = document
            .index_of(at.block)
            .map(|index| &document.blocks()[index]);
        let Some(text) = block.and_then(|block| block.text_at(at.cell)) else {
            return false;
        };
        let Some(rest) = text.text.get(at.offset..) else {
            return false;
        };
        let atom = text.text[..at.offset].matches(ATOM).count();
        rest.starts_with(ATOM)
            && matches!(
                text.atoms.get(atom),
                Some(Atom::Image { .. } | Atom::NoteLink { embed: true, .. })
            )
    }

    /// What a finished stroke is about.
    fn ink_pin_for(&self, stroke: Bounds<Pixels>) -> Option<(Pin, Frame)> {
        let mut at = stroke.center();
        // An underline is about the words above it, not the next line.
        if let Some((_, geometry)) = self.leaf_near(at) {
            let line = geometry.line_height();
            let is_flat = stroke.size.height < line * 0.6;
            if is_flat && stroke.size.width > stroke.size.height * 2. {
                at.y -= line * 0.35;
            }
        }
        self.ink_pin_near(at)
    }

    fn draw(
        &mut self,
        pointer: Pointer,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if pointer == Pointer::Down {
            self.ink.tools.styles_open = false;
            self.ink.focus.focus(window, cx);
        } else if !self.ink.layer.is_drawing() {
            return false;
        }
        let mut layer = std::mem::take(&mut self.ink.layer);
        let frame_of = |pin: &Pin| self.ink_frame(pin);
        let mut is_changed = false;
        match pointer {
            Pointer::Down => {
                if let Some(start) = self.ink_pin_near(at) {
                    layer.begin(&self.ink.tools, at, start, frame_of);
                }
            }
            Pointer::Move => layer.extend(at, false, frame_of),
            Pointer::Up => {
                let change = layer.finish(at, frame_of, |stroke| self.ink_pin_for(stroke));
                is_changed = change.is_some();
            }
            Pointer::Cancel => {
                layer.cancel();
            }
        }
        self.ink.layer = layer;
        if is_changed {
            cx.emit(NoteEvent::Drew);
        }
        cx.notify();
        true
    }

    fn step_ink(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.ink.layer.cancel();
        if self.ink.layer.step(forward).is_some() {
            cx.emit(NoteEvent::Drew);
        }
        cx.notify();
    }

    fn use_ink_tools(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        self.ink.layer.cancel();
        self.ink.tools.apply(action);
        self.ink.focus.focus(window, cx);
        cx.notify();
    }

    fn start_drawing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_composing();
        self.touch.cancel();
        self.drag = None;
        self.pressed_link = None;
        self.menu = None;
        self.form = None;
        self.hover = Default::default();
        self.use_ink_tools(Action::Tool(Tool::Draw(Kind::Pen)), window, cx);
    }

    fn stop_drawing(&mut self, cx: &mut Context<Self>) {
        self.ink.tools.close();
        self.ink.layer.cancel();
        self.ink.layer.forget_steps();
        cx.notify();
    }

    /// Lies over the page while it is drawn on. It has a key context of its
    /// own, so nothing typed meanwhile gets into the text.
    pub(super) fn ink_surface(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if !self.ink.on() {
            return None;
        }
        let page = div().absolute().inset_0();
        let (tools, steps, view) = (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let page = ink::keys(
            page,
            &self.ink.focus,
            move |tool, window, cx| {
                let _ = tools.update(cx, |view, cx| {
                    view.use_ink_tools(Action::Tool(tool), window, cx);
                });
            },
            move |forward, cx| {
                let _ = steps.update(cx, |view, cx| view.step_ink(forward, cx));
            },
        );
        Some(page.child(ink::surface(move |pointer, at, window, cx| {
            view.update(cx, |view, cx| view.draw(pointer, at, window, cx))
                .unwrap_or(false)
        })))
    }
}

impl CastleApp {
    /// The note that can be drawn on now.
    fn note_to_draw_on(&self) -> Option<&gpui::Entity<NoteEditor>> {
        let open = self.open_note.as_ref()?;
        let is_shown = matches!(&self.route, Route::Note(id) if open.is_note(id));
        open.editor().filter(|_| is_shown && self.editor.is_none())
    }

    /// Puts the pen away when the note is left.
    pub(in crate::ui) fn ensure_note_ink(&mut self, cx: &mut Context<Self>) {
        if self.note_to_draw_on().is_none()
            && let Some(editor) = self.open_note.as_ref().and_then(|open| open.editor())
            && editor.read(cx).ink.on()
        {
            editor.update(cx, |editor, cx| editor.stop_drawing(cx));
        }
    }

    pub(in crate::ui) fn note_draw_button(
        &self,
        size: Pixels,
        cx: &mut Context<Self>,
    ) -> Option<Button> {
        let on = self.note_to_draw_on()?.read(cx).ink.on();
        let toggle = cx.listener(|this, _, window, cx| this.toggle_note_drawing(window, cx));
        Some(ink::draw_button("note-draw", on, size).on_click(toggle))
    }

    /// The tools, while the note is drawn on.
    pub(in crate::ui) fn note_ink_tools(&self, cx: &mut Context<Self>) -> Option<Div> {
        let editor = self.note_to_draw_on()?;
        let view = editor.downgrade();
        let ink = &editor.read(cx).ink;
        let size = self.metrics().canvas_action;
        ink.on().then(|| {
            ink::row(&ink.tools, "note-ink", size, move |action, window, cx| {
                let _ = view.update(cx, |view, cx| view.use_ink_tools(action, window, cx));
            })
        })
    }

    /// The tools in a row of their own, for a narrow page.
    pub(in crate::ui) fn note_ink_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let tools = self.note_ink_tools(cx)?;
        let bar = div().flex_none().flex().justify_end().px_3().py_1();
        Some(bar.border_b_1().border_color(rgb(LINE_SOFT)).child(tools))
    }

    fn toggle_note_drawing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.note_to_draw_on().cloned() else {
            return;
        };
        let was_on = editor.read(cx).ink.on();
        editor.update(cx, |editor, cx| {
            if was_on {
                editor.stop_drawing(cx);
            } else {
                editor.start_drawing(window, cx);
            }
        });
        if was_on {
            self.focus_shell(window, cx);
        }
        cx.notify();
    }

    /// Drops an unfinished stroke, or else ends drawing.
    pub(in crate::ui) fn escape_note_ink(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = self.note_to_draw_on().cloned() else {
            return false;
        };
        if !editor.read(cx).ink.on() {
            return false;
        }
        let is_dropped = editor.update(cx, |editor, cx| {
            cx.notify();
            editor.ink.layer.cancel()
        });
        if !is_dropped {
            self.toggle_note_drawing(window, cx);
        }
        true
    }

    /// Saves what was drawn, unless the text has to be saved with it.
    pub(super) fn save_note_ink(&mut self, cx: &mut Context<Self>) {
        let Some((note_id, editor)) = self.saved_note() else {
            return;
        };
        let change = editor.update(cx, |editor, _| {
            let change = editor.ink_change();
            editor.ink_filed(&change);
            change
        });
        if !change.is_empty() {
            self.save_ink(DrawingPage::Note(note_id), change, cx);
        }
    }

    /// Shows what the file holds after something in it could not be changed.
    pub(in crate::ui) fn reload_note_ink(
        &mut self,
        note_id: &str,
        message: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.show_context_feedback(message, cx);
        let open = self.open_note.as_ref().filter(|open| open.is_note(note_id));
        let editor = open.and_then(|open| open.editor()).cloned();
        let (Some(editor), Some(client)) = (editor, self.client.clone()) else {
            return;
        };
        let page = DrawingPage::Note(note_id.to_owned());
        let read = cx.background_spawn(async move { client.drawings(page) });
        cx.spawn(async move |_, cx| {
            // A file that cannot be read has nothing to show.
            let file = read.await.unwrap_or_default();
            editor.update(cx, |editor, cx| editor.show_ink(&file, cx));
        })
        .detach();
    }
}
