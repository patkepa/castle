//! Lays out the visible texts, paints the caret and the selection, and takes
//! what the pointer and the keyboard give.

use std::{collections::HashMap, ops::Range, time::Instant};

use castle_runtime::{BlockId, Position, Selection, Unit};
use gpui::{
    AnyElement, App, Bounds, Context, DispatchPhase, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, GlobalElementId, Hsla, InspectorElementId, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, UTF16Selection, Window, fill,
    point, px, rgb, rgba, size,
};
use gpui_kit::base::text::editor_host::{Caret, collect_leaf_geometry};

use super::{
    HEADER_ROWS, NoteEditor, PAGE_WIDTH,
    blocks::leaf_key,
    movement::{Hit, Link},
};
use crate::{route::Route, theme::ACCENT, ui::form_factor::FormFactor};
use castle_runtime::ResolvedNoteLink;

const SELECTION: u32 = 0x3d7d_ba55;
/// How far the pointer moves before a press on a link becomes a selection.
const DRAG_START: f64 = 4.;
/// Rows around the visible ones that can be laid out too.
const ROWS_AROUND: usize = 40;
const ROWS_VISIBLE: usize = 300;

/// Text from an input method that is not final yet.
pub(super) struct Composing {
    block: BlockId,
    /// In the text that the caret is in.
    pub(super) range: Range<usize>,
    caret: usize,
}

/// A selection that the pointer is making.
pub(super) struct Drag {
    /// Where it began: a place, or a word or text that stays selected.
    from: (Position, Position),
    unit: Unit,
    pointer: Point<Pixels>,
}

pub(super) struct PressedLink {
    at: Point<Pixels>,
    link: Link,
}

impl NoteEditor {
    pub(super) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = None;
        self.hover = Default::default();
        self.dismissed = None;
        let at = event.position;
        let header = self.list.bounds_for_item(0);
        if header.is_some_and(|header| at.y < header.bottom()) {
            return;
        }
        let extends = event.modifiers.shift;
        if !extends && event.click_count == 1 && self.select_image(at, window, cx) {
            return;
        }
        if event.click_count == 1
            && !extends
            && let Some(link) = self.link_at(at)
        {
            self.pressed_link = Some(PressedLink { at, link });
            return;
        }
        self.begin_drag(at, event.click_count, extends, window, cx);
    }

    fn begin_drag(
        &mut self,
        at: Point<Pixels>,
        clicks: usize,
        extends: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        if FormFactor::current().policy().requests_virtual_keyboard {
            window.request_virtual_keyboard();
        }
        let unit = match clicks {
            0 | 1 => Unit::Character,
            2 => Unit::Word,
            _ => Unit::Block,
        };
        let last = self.rows.len() + HEADER_ROWS - 1;
        let end = self.list.bounds_for_item(last);
        let is_below = end.is_some_and(|end| at.y > end.bottom());
        if is_below && !extends && self.state.make_room(true) {
            return self.after_edit(cx);
        }
        let found = if is_below {
            let head = self.state.selection().head;
            let hit = Hit {
                position: self.state.next(head, Unit::Document, true),
                upstream: false,
            };
            Some((hit, hit))
        } else {
            self.unit_at(at, unit)
        };
        let Some((start, end)) = found else {
            return;
        };
        let anchor = if extends {
            let anchor = self.state.selection().anchor;
            (anchor, anchor)
        } else {
            (start.position, end.position)
        };
        self.drag = Some(Drag {
            from: anchor,
            unit,
            pointer: at,
        });
        self.state.select(Selection {
            anchor: anchor.0,
            head: end.position,
        });
        self.upstream = end.upstream;
        self.goal_x = None;
        self.stop_composing();
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.pressed_link = None;
            self.drag = None;
            return;
        }
        if let Some(pressed) = &self.pressed_link
            && (event.position - pressed.at).magnitude() > DRAG_START
        {
            let at = pressed.at;
            self.pressed_link = None;
            self.begin_drag(at, 1, false, window, cx);
        }
        if let Some(drag) = &mut self.drag {
            drag.pointer = event.position;
            self.drag_to(event.position, cx);
        }
    }

    fn drag_to(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(Drag { from, unit, .. }) = &self.drag else {
            return;
        };
        let (from, unit) = (*from, *unit);
        let Some((start, end)) = self.unit_at(at, unit) else {
            return;
        };
        let (anchor, head) = if self.order(start.position) < self.order(from.0) {
            (from.1, start)
        } else if self.order(end.position) < self.order(from.1) {
            let position = from.1;
            (from.0, Hit { position, ..end })
        } else {
            (from.0, end)
        };
        self.state.select(Selection {
            anchor,
            head: head.position,
        });
        self.upstream = head.upstream;
        cx.notify();
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.drag.take().is_some() {
            cx.notify();
        }
        if let Some(pressed) = self.pressed_link.take() {
            self.follow(pressed.link, window, cx);
        }
    }

    pub(super) fn follow(&mut self, link: Link, window: &mut Window, cx: &mut Context<Self>) {
        let app = self.host.app.clone();
        let note = self.host.note_id.clone();
        match link {
            Link::Footnote(label) => {
                if let Some(row) = self.footnote_row(&label, true) {
                    self.show_row(row, cx);
                }
            }
            // Leaving the note reads it, which cannot happen during its update.
            Link::Address(address) => window.defer(cx, move |window, cx| {
                let _ = app.update(cx, |app, cx| {
                    app.follow_reader_link(&note, &address, window, cx);
                });
            }),
            Link::Note { target, embed } => {
                if let Some(ResolvedNoteLink::Note { route, heading, .. }) =
                    self.host.resolve(&target, embed)
                    && let Some(library) = &self.host.snapshot
                {
                    let route = Route::from_library_path(&route, library);
                    window.defer(cx, move |window, cx| {
                        let _ = app.update(cx, |app, cx| {
                            app.follow_reader_route(route, heading, window, cx);
                        });
                    });
                }
            }
        }
    }

    /// Goes on with what the last layout was missing.
    fn laid_out(&mut self, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        if let Some(lines) = self.pending_lines {
            self.pending_lines = None;
            self.move_lines(lines, cx);
        }
        if let Some(drag) = &self.drag {
            let pointer = drag.pointer;
            let beyond = if pointer.y < bounds.top() {
                pointer.y - bounds.top()
            } else {
                (pointer.y - bounds.bottom()).max(px(0.))
            };
            if beyond != px(0.) {
                let speed = (beyond.abs() / 4.).max(px(4.)).min(px(40.));
                self.list
                    .scroll_by(if beyond > px(0.) { speed } else { -speed });
                let inside = pointer.y.max(bounds.top()).min(bounds.bottom());
                self.drag_to(point(pointer.x, inside), cx);
            }
        }
        if let Some(at) = self.jump.take()
            && let Some(geometry) = self.geometry_of(at)
        {
            let top = geometry.position_for_index(at.offset).y;
            if top > bounds.bottom() - geometry.line_height() {
                self.list.scroll_by(top - bounds.center().y);
                cx.notify();
            }
        }
        if self.reveal > 0 {
            self.reveal -= 1;
            self.reveal_caret(bounds, cx);
        }
    }

    fn reveal_caret(&mut self, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        let head = self.head();
        let Some(geometry) = self.geometry_of(head.position) else {
            return self.show_row(self.row_of(head.position), cx);
        };
        let caret = geometry.position_for_caret(self.caret_at(head));
        if let Some(scroll) = self.tables.get(&head.position.block) {
            let frame = scroll.bounds();
            let delta = if caret.x < frame.left() {
                frame.left() - caret.x + px(12.)
            } else if caret.x > frame.right() {
                frame.right() - caret.x - px(12.)
            } else {
                px(0.)
            };
            if delta != px(0.) {
                let x = (scroll.offset().x + delta).clamp(-scroll.max_offset().x, px(0.));
                scroll.set_offset(point(x, px(0.)));
                cx.notify();
            }
        }
        let top = caret.y;
        let bottom = top + geometry.line_height();
        let distance = if top < bounds.top() {
            top - bounds.top()
        } else {
            (bottom - bounds.bottom()).max(px(0.))
        };
        if distance == px(0.) {
            self.reveal = 0;
        } else {
            self.list.scroll_by(distance);
            cx.notify();
        }
    }

    /// The selected ranges of the texts that can be on the screen.
    fn selected_ranges(&self, color: Hsla) -> HashMap<u64, Vec<(Range<usize>, Hsla)>> {
        let mut ranges = HashMap::new();
        let top = self.list.logical_scroll_top().item_ix;
        let visible = top.saturating_sub(ROWS_AROUND)..top + ROWS_VISIBLE;
        self.find.highlight(visible.clone(), &mut ranges);
        if self.state.selection().is_caret() || self.find.is_current(self.state.selection()) {
            return ranges;
        }
        let (start, end) = self.state.range();
        let document = self.state.document();
        let (Some(first), Some(last)) =
            (document.index_of(start.block), document.index_of(end.block))
        else {
            return ranges;
        };
        for index in first.max(visible.start)..=last.min(visible.end) {
            let Some(block) = document.blocks().get(index) else {
                break;
            };
            for (cell, text) in block.leaves() {
                let from = if index == first && cell <= start.cell {
                    if cell < start.cell {
                        continue;
                    }
                    start.offset
                } else {
                    0
                };
                let to = if index == last && cell >= end.cell {
                    if cell > end.cell {
                        continue;
                    }
                    end.offset
                } else {
                    text.len()
                };
                ranges.insert(leaf_key(block.id(), cell), vec![(from..to, color)]);
            }
        }
        ranges
    }

    fn utf8(&self, offset: usize) -> usize {
        let text = self.state.text_of(self.state.selection().head);
        let mut units = 0;
        text.char_indices()
            .find(|(_, character)| {
                let here = units;
                units += character.len_utf16();
                here >= offset
            })
            .map_or(text.len(), |(index, _)| index)
    }

    fn utf16(&self, offset: usize) -> usize {
        let text = self.state.text_of(self.state.selection().head);
        // An input method can still ask about text that is gone.
        text.get(..offset).unwrap_or(text).encode_utf16().count()
    }

    fn utf16_range(&self, range: &Range<usize>) -> Range<usize> {
        self.utf16(range.start)..self.utf16(range.end)
    }

    /// What an input method wants to replace, as a range of the text that the
    /// caret is in. `None` stands for the selection.
    fn replaced(&mut self, range: Option<Range<usize>>) -> Option<Range<usize>> {
        let range = range.map(|range| self.utf8(range.start)..self.utf8(range.end));
        range.or_else(|| Some(self.composing.as_ref()?.range.clone()))
    }

    /// Selects a range of the text that the caret is in.
    fn select_here(&mut self, range: Range<usize>) {
        let head = self.state.selection().head;
        let at = |offset| Position { offset, ..head };
        self.state.select(Selection {
            anchor: at(range.start),
            head: at(range.end),
        });
    }

    /// What was composed so far is ordinary text now.
    pub(super) fn stop_composing(&mut self) {
        if let Some(composing) = self.composing.take()
            && let Some(index) = self.state.document().index_of(composing.block)
        {
            self.rows[index] = None;
        }
    }
}

impl EntityInputHandler for NoteEditor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.utf8(range.start)..self.utf8(range.end);
        adjusted.replace(self.utf16_range(&range));
        let text = self.state.text_of(self.state.selection().head);
        Some(text[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let Selection { anchor, head } = self.state.selection();
        let caret = self
            .composing
            .as_ref()
            .map_or(head.offset, |composing| composing.caret);
        let other = if self.composing.is_some() {
            caret
        } else if (anchor.block, anchor.cell) == (head.block, head.cell) {
            anchor.offset
        } else if self.order(anchor) < self.order(head) {
            0
        } else {
            self.state.text_of(head).len()
        };
        Some(UTF16Selection {
            range: self.utf16(caret.min(other))..self.utf16(caret.max(other)),
            reversed: caret < other,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let composing = self.composing.as_ref()?;
        Some(self.utf16_range(&composing.range))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.stop_composing();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = Instant::now();
        let was_composing = self.composing.is_some();
        match self.replaced(range) {
            Some(range) if was_composing => {
                // A symbol can complete some Markdown, as if it was typed.
                let is_symbol = matches!(text, "*" | "_" | "~" | "`" | ")" | "]");
                self.state
                    .compose(range, if is_symbol { "" } else { text }, now);
                if is_symbol {
                    self.state.typed(text, now);
                }
            }
            range => {
                if let Some(range) = range {
                    self.select_here(range);
                }
                self.state.typed(text, now);
            }
        }
        self.after_typing(text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.replaced(range).unwrap_or(0..0);
        self.state.compose(range, text, Instant::now());
        self.after_edit(cx);
        let end = self.state.selection().head.offset;
        let start = end.saturating_sub(text.len());
        if !text.is_empty() {
            let units = selected.map_or(text.encode_utf16().count(), |selected| selected.end);
            self.composing = Some(Composing {
                block: self.state.selection().head.block,
                range: start..end,
                caret: self.utf8(self.utf16(start) + units),
            });
        }
        // The row was made without the underline.
        let head = self.state.selection().head;
        if let Some(index) = self.state.document().index_of(head.block) {
            self.rows[index] = None;
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let geometry = self.geometry_of(self.state.selection().head)?;
        let start = geometry.position_for_caret(Caret::new(self.utf8(range.start)));
        let end = geometry.position_for_caret(Caret::upstream(self.utf8(range.end)));
        let width = if end.y == start.y {
            (end.x - start.x).max(px(1.))
        } else {
            px(1.)
        };
        Some(Bounds::new(start, size(width, geometry.line_height())))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let geometry = self.geometry_of(self.state.selection().head)?;
        Some(self.utf16(geometry.index_for_position(at)))
    }
}

pub(super) struct Surface {
    pub(super) view: Entity<NoteEditor>,
    pub(super) child: AnyElement,
}

impl Element for Surface {
    type RequestLayoutState = ();
    /// Where selected texts are empty, which would not show otherwise.
    type PrepaintState = Vec<Bounds<Pixels>>;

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
    ) -> Vec<Bounds<Pixels>> {
        let selected = self.view.read(cx).selected_ranges(rgba(SELECTION).into());
        let empty = selected
            .iter()
            .filter(|(_, ranges)| ranges.iter().all(|(range, _)| *range == (0..0)))
            .map(|(key, _)| *key)
            .collect::<Vec<_>>();
        let (_, geometry) = collect_leaf_geometry(selected, || self.child.prepaint(window, cx));
        let empty = empty.iter().filter_map(|key| geometry.get(key));
        let empty = empty
            .filter(|geometry| geometry.is_empty())
            .map(|geometry| {
                let start = geometry.position_for_index(0);
                Bounds::new(start, size(px(6.), geometry.line_height()))
            })
            .collect();
        self.view.update(cx, |view, cx| {
            view.geometry = geometry;
            let inset = FormFactor::current().metrics().reader_inset_x;
            let inset = inset.to_pixels(window.rem_size());
            let page = bounds.size.width.min(PAGE_WIDTH) - inset * 2.;
            if view.host.set_page_width(page) {
                cx.notify();
            }
            view.laid_out(bounds, cx);
            view.update_anchor(bounds, cx);
        });
        empty
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        empty: &mut Vec<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
        for bounds in empty.drain(..) {
            window.paint_quad(fill(bounds, rgba(SELECTION)));
        }
        let view = self.view.read(cx);
        if view.reading_progress
            && let Some(progress) = crate::ui::notes::reading_progress(
                (-view.list.scroll_px_offset_for_scrollbar().y).into(),
                view.list.max_offset_for_scrollbar().y.into(),
            )
        {
            window.paint_quad(fill(
                Bounds::new(bounds.origin, size(bounds.size.width * progress, px(2.))),
                rgb(ACCENT),
            ));
        }
        let focus = view.focus.clone();
        if focus.is_focused(window)
            && view.state.selection().is_caret()
            && let Some(geometry) = view.geometry_of(view.state.selection().head)
        {
            let caret = match &view.composing {
                Some(composing) => Caret::new(composing.caret),
                None => view.caret_at(view.head()),
            };
            let height = geometry.caret_height();
            let mut origin = geometry.position_for_caret(caret);
            origin.y += (geometry.line_height() - height) / 2.;
            window.paint_quad(fill(
                Bounds::new(origin, size(px(1.5), height)),
                rgb(ACCENT),
            ));
        }
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );
        window.on_mouse_event({
            let view = self.view.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                let is_pressed = {
                    let view = view.read(cx);
                    view.drag.is_some() || view.pressed_link.is_some()
                };
                if phase == DispatchPhase::Bubble {
                    if is_pressed {
                        view.update(cx, |view, cx| view.mouse_move(event, window, cx));
                    } else if event.pressed_button.is_none() {
                        view.update(cx, |view, cx| view.hover_link(event.position, bounds, cx));
                    }
                }
            }
        });
        window.on_mouse_event({
            let view = self.view.clone();
            move |event: &MouseUpEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                    view.update(cx, |view, cx| view.mouse_up(event, window, cx));
                }
            }
        });
    }
}
