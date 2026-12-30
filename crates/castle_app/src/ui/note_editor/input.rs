//! One editable text at a time is exposed to the platform input method.
//! Native ranges use UTF-16. The document and layout use UTF-8 bytes.

use std::ops::Range;

use castle_runtime::{BlockId, Content, EditorState, Position, Selection};
use gpui::{Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window, px, size};
use gpui_kit::base::text::editor_host::Caret;
use unicode_segmentation::UnicodeSegmentation;

use super::{NoteEditor, Step};

/// Text from an input method that is not final yet.
pub(super) struct Composing {
    block: BlockId,
    /// In the text that the caret is in.
    pub(super) range: Range<usize>,
    pub(super) caret: usize,
}

impl NoteEditor {
    /// UIKit deletes *a range* before the caret. Expose the block boundary as
    /// one newline so backspace also reaches an empty list item or the start
    /// of the next paragraph. This character exists only in native queries.
    fn boundary(&self) -> usize {
        if !self.touch.virtual_input {
            return 0;
        }
        let head = self.state.selection().head;
        let first = &self.document().blocks()[0];
        usize::from(
            head.block != first.id()
                || !first.containers().is_empty()
                || !matches!(first.content(), Content::Paragraph(_)),
        )
    }

    fn utf8(&self, offset: usize) -> usize {
        let text = self.state.text_of(self.state.selection().head);
        let mut units = self.boundary();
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
        self.boundary() + text.get(..offset).unwrap_or(text).encode_utf16().count()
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

    /// Selection in the active paragraph or cell, in source bytes. The
    /// input method and accessibility clients use different units for it.
    pub(super) fn local_selection(&self) -> [usize; 2] {
        let Selection { anchor, head } = self.state.selection();
        if let Some(mark) = &self.composing {
            return [mark.caret; 2];
        }
        let other = if (anchor.block, anchor.cell) == (head.block, head.cell) {
            anchor.offset
        } else if self.order(anchor) < self.order(head) {
            0
        } else {
            self.state.text_of(head).len()
        };
        [other, head.offset]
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
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let text = self.state.text_of(self.state.selection().head);
        Some(self.utf16(text.len()))
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // UIKit can echo the projection of a multi-block selection. Keep the
        // far end in the other block until the user actually moves it.
        if range.start > range.end
            || self
                .selected_text_range(false, window, cx)
                .is_some_and(|selection| selection.range == range)
        {
            return;
        }
        let range = self.utf8(range.start)..self.utf8(range.end);
        if let Some(mark) = &mut self.composing
            && range.is_empty()
            && (mark.range.start..=mark.range.end).contains(&range.start)
        {
            mark.caret = range.start;
            cx.notify();
            return;
        }
        self.stop_composing();
        self.select_here(range);
        self.menu = None;
        self.upstream = false;
        self.goal_x = None;
        self.moved(cx);
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        if range.start > range.end {
            return None;
        }
        let boundary = self.boundary();
        let start = range.start;
        let end = range.end;
        let range = self.utf8(start)..self.utf8(end);
        let mut actual = self.utf16_range(&range);
        if start < boundary {
            actual.start = start;
            if end < boundary {
                actual.end = end;
            }
        }
        adjusted.replace(actual);
        let text = self.state.text_of(self.state.selection().head);
        let mut part = String::new();
        if start < boundary && end > start {
            part.push('\n');
        }
        part.push_str(&text[range]);
        Some(part)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let [other, caret] = self.local_selection();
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        let was_composing = self.composing.is_some();
        if !was_composing && range.is_none() && matches!(text, "\n" | "\r" | "\r\n") {
            if !self.accept(window, cx) {
                self.edit(cx, EditorState::enter);
            }
            return;
        }
        let mut range = range;
        if self.touch.virtual_input
            && !was_composing
            && let Some(requested) = &range
        {
            let selection = self.state.selection();
            let edge = selection.is_caret()
                && selection.head.offset == 0
                && self.boundary() == 1
                && *requested == (0..1);
            // A selection ending exactly at the start of the next paragraph
            // projects to an empty range. UIKit asks to delete the preceding
            // character in that case, even though a selection is visible.
            let selected = !selection.is_caret()
                && self
                    .selected_text_range(false, window, cx)
                    .is_some_and(|selection| {
                        *requested == selection.range
                            || (text.is_empty()
                                && selection.range.is_empty()
                                && requested.end == selection.range.start)
                    });
            if text.is_empty() && (edge || selected) {
                self.erase(Step::Character { forward: false }, cx);
                return;
            }
            if selected {
                range = None;
            }
        }
        match self.replaced(range) {
            Some(range) if was_composing => {
                // A symbol can complete some Markdown, as if it was typed.
                let is_symbol = matches!(text, "-" | "---" | "*" | "_" | "~" | "`" | ")" | "]");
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
        self.state
            .compose(range, text, cx.background_executor().now());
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
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let geometry = self.geometry_of(self.state.selection().head)?;
        let start = geometry.position_for_caret(Caret::new(self.utf8(range.start)));
        let end = geometry.position_for_caret(Caret::upstream(self.utf8(range.end)));
        let width = if end.y == start.y {
            (end.x - start.x).max(px(1.))
        } else {
            px(1.)
        };
        let bounds = Bounds::new(start, size(width, geometry.line_height()));
        Some(crate::ui::zoom::native_bounds(bounds, cx))
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let head = self.state.selection().head;
        let Some(geometry) = self.geometry_of(head) else {
            return vec![];
        };
        let range = self.utf8(range.start)..self.utf8(range.end);
        let Some(text) = self.state.text_of(head).get(range.clone()) else {
            return vec![];
        };
        let mut lines: Vec<Bounds<Pixels>> = Vec::new();
        for (index, grapheme) in text.grapheme_indices(true) {
            let from = range.start + index;
            let mut start = geometry.position_for_caret(Caret::new(from));
            let end = geometry.position_for_caret(Caret::upstream(from + grapheme.len()));
            let width = if start.y == end.y {
                let width = (end.x - start.x).abs();
                start.x = start.x.min(end.x);
                width.max(px(1.))
            } else {
                px(1.)
            };
            let fragment = Bounds::new(start, size(width, geometry.line_height()));
            if let Some(line) = lines.last_mut()
                && line.top() == fragment.top()
            {
                *line = line.union(&fragment);
            } else {
                lines.push(fragment);
            }
        }
        lines
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let at = at / crate::ui::zoom::factor(cx);
        let geometry = self.geometry_of(self.state.selection().head)?;
        Some(self.utf16(geometry.index_for_position(at)))
    }
}
