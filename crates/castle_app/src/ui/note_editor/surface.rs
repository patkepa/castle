//! Lays out the visible texts, paints the caret and the selection, and takes
//! what the pointer and the keyboard give.

use std::{
    collections::HashMap,
    ops::Range,
    time::{Duration, Instant},
};

use castle_runtime::{Position, Selection, Unit};
use gpui::{
    AnyElement, App, Bounds, Context, DispatchPhase, Element, ElementId, ElementInputHandler,
    Entity, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Task, Window, fill,
    point, px, rgb, rgba, size,
};
use gpui_kit::base::text::editor_host::{Caret, collect_leaf_geometry};

use super::{
    HEADER_ROWS, NoteEditor, PAGE_WIDTH,
    blocks::leaf_key,
    movement::{Hit, Link},
};
use crate::{route::Route, theme::ACCENT};
use castle_runtime::ResolvedNoteLink;

const SELECTION: u32 = 0x3d7d_ba55;
/// How far the pointer moves before a press on a link becomes a selection.
const DRAG_START: f64 = 4.;
/// Rows around the visible ones that can be laid out too.
const ROWS_AROUND: usize = 40;
const ROWS_VISIBLE: usize = 300;

#[derive(Default)]
pub(super) struct CaretBlink {
    hidden: bool,
    paused: bool,
    since: Option<Instant>,
    timer: Option<Task<()>>,
}

impl CaretBlink {
    pub(super) fn pause(&mut self) {
        if self.since.is_none() {
            return;
        }
        *self = Self {
            paused: true,
            ..Self::default()
        };
    }

    fn visible(&mut self, cx: &mut Context<NoteEditor>) -> bool {
        let policy = cx
            .try_global::<gpui_kit::base::Theme>()
            .map(|theme| theme.cursor_blink)
            .unwrap_or_default();
        let Some(interval) = policy.interval() else {
            *self = Self::default();
            return true;
        };
        if self.timer.is_some() {
            return !self.hidden;
        }

        // Match the title input's shorter first blink after typing or moving.
        let now = cx.background_executor().now();
        let elapsed = now - *self.since.get_or_insert(now);
        let mut delay = if std::mem::take(&mut self.paused) {
            Duration::from_millis(300)
        } else {
            interval
        };
        if let Some(timeout) = policy.idle_timeout() {
            if elapsed >= timeout {
                return true;
            }
            delay = delay.min(timeout - elapsed);
        }
        // Only a drawn editor schedules the next blink.
        let wait = cx.background_executor().timer(delay);
        self.timer = Some(cx.spawn(async move |view, cx| {
            wait.await;
            let _ = view.update(cx, |view, cx| {
                view.blink.timer = None;
                view.blink.hidden = !view.blink.hidden;
                cx.notify();
            });
        }));
        !self.hidden
    }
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
    pub(super) fn peer_position(&self, caret: castle_runtime::NoteCaret) -> Option<Hit> {
        let block = self.document().blocks().get(caret.block)?;
        let (_, text) = block.leaves().find(|(cell, _)| *cell == caret.cell)?;
        // The text revision may still be in flight. Never pass an invalid
        // UTF-8 boundary or a remote block ID to the local text layout.
        Some(Hit {
            position: Position {
                block: block.id(),
                cell: caret.cell,
                offset: text.floor_char_boundary(caret.offset.min(text.len())),
            },
            upstream: caret.upstream,
        })
    }

    fn paint_peers(&self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        for &(caret, ref name, color) in &self.peers {
            let Some(hit) = self.peer_position(caret) else {
                continue;
            };
            let Some(geometry) = self.geometry_of(hit.position) else {
                continue;
            };
            let height = geometry.caret_height();
            let mut p = geometry.position_for_caret(self.caret_at(hit));
            p.y += (geometry.line_height() - height) / 2.;
            if !bounds.contains(&p) {
                continue;
            }
            window.paint_quad(fill(Bounds::new(p, size(px(2.), height)), rgb(color)));
            let label = point(p.x, (p.y - px(18.)).max(bounds.top()));
            crate::ui::cloud::live::paint_label(name, color, label, bounds, window, cx);
        }
    }

    fn caret_width(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<Pixels> {
        let focused = self.focus.is_focused(window) && self.state.selection().is_caret();
        if self.field.is_some() {
            return focused.then_some(px(1.5));
        }
        if !focused
            || !window.is_window_active()
            || self.geometry_of(self.state.selection().head).is_none()
        {
            self.blink = CaretBlink::default();
            return None;
        }
        if self.drag.is_some() || self.touch.dragging() || self.composing.is_some() {
            self.blink.pause();
            return Some(px(2.));
        }
        self.blink.visible(cx).then_some(px(2.))
    }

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
        if self.field.is_none() && header.is_some_and(|header| at.y < header.bottom()) {
            return;
        }
        self.touch.cancel();
        self.touch.virtual_input |= window.last_input_was_touch();
        let extends = event.modifiers.shift;
        if !extends && event.click_count == 1 && self.select_object(at, window, cx) {
            return;
        }
        if event.click_count == 1
            && !extends
            && let Some(link) = self.link_at(at)
        {
            self.pressed_link = Some(PressedLink { at, link });
            window.prevent_default();
            cx.notify();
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
        if self.touch.virtual_input {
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
        self.blink.pause();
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
        if let Some(pointer) = self
            .drag
            .as_ref()
            .map(|drag| drag.pointer)
            .or_else(|| self.touch.pointer())
        {
            let beyond = if pointer.y < bounds.top() {
                pointer.y - bounds.top()
            } else {
                (pointer.y - bounds.bottom()).max(px(0.))
            };
            if beyond != px(0.) {
                let speed = (beyond.abs() / 4.).max(px(4.)).min(px(40.));
                let before = self.list.logical_scroll_top();
                self.list
                    .scroll_by(if beyond > px(0.) { speed } else { -speed });
                let inside = pointer.y.max(bounds.top()).min(bounds.bottom());
                let at = point(pointer.x, inside);
                if self.drag.is_some() {
                    self.drag_to(at, cx);
                } else if before != self.list.logical_scroll_top() {
                    self.move_touch(at, cx);
                }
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
}

pub(super) struct Surface {
    pub(super) view: Entity<NoteEditor>,
    pub(super) child: AnyElement,
}

impl Element for Surface {
    type RequestLayoutState = ();
    /// Where selected texts are empty, which would not show otherwise.
    type PrepaintState = (Vec<Bounds<Pixels>>, Hitbox, Option<Pixels>);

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
    ) -> Self::PrepaintState {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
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
        let caret_width = self.view.update(cx, |view, cx| {
            view.geometry = geometry;
            let width = if view.field.is_some() {
                bounds.size.width
            } else {
                bounds.size.width.min(PAGE_WIDTH)
            };
            let page = (width - view.horizontal_inset(window) * 2.).max(px(0.));
            if view.host.set_page_width(page) {
                cx.notify();
            }
            view.measure_ink(bounds, window);
            view.measure_field(cx);
            view.resize_body(bounds, window);
            view.laid_out(bounds, cx);
            view.update_anchor(bounds, cx);
            view.caret_width(window, cx)
        });
        (empty, hitbox, caret_width)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (empty, hitbox, caret_width): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
        for bounds in empty.drain(..) {
            window.paint_quad(fill(bounds, rgba(SELECTION)));
        }
        self.view.read(cx).paint_ink(window);
        if !self.view.read(cx).peers.is_empty() {
            self.view
                .update(cx, |editor, cx| editor.paint_peers(bounds, window, cx));
        }
        let view = self.view.read(cx);
        view.paint_touch_handles(bounds, window);
        NoteEditor::listen_touch(self.view.clone(), hitbox.clone(), window);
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
        let drop_hit = if cx.has_active_drag() && hitbox.is_hovered(window) {
            view.tab_link_hit(window, cx)
        } else {
            None
        };
        let caret = if let Some(hit) = drop_hit {
            Some((hit.position, view.caret_at(hit), px(1.5)))
        } else if let Some(width) = *caret_width {
            let caret = match &view.composing {
                Some(composing) => Caret::new(composing.caret),
                None => view.caret_at(view.head()),
            };
            Some((view.state.selection().head, caret, width))
        } else {
            None
        };
        if let Some((at, caret, width)) = caret
            && let Some(geometry) = view.geometry_of(at)
        {
            let height = geometry.caret_height();
            let mut origin = geometry.position_for_caret(caret);
            origin.y += (geometry.line_height() - height) / 2.;
            window.paint_quad(fill(Bounds::new(origin, size(width, height)), rgb(ACCENT)));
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
                    } else if event.pressed_button.is_none() && !view.read(cx).ink.on() {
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
