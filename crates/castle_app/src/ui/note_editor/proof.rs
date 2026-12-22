//! Throwaway: shows whether GPUI Kit's `editor_host` can carry the note editor.
//! Build with `CASTLE_NOTE_PROOF=1`, or `CASTLE_NOTE_PROOF=long` for a
//! 10,000-line note, to see it in place of the reader.

use std::{collections::HashMap, ops::Range, time::Instant};

use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, ListAlignment, ListState, MouseButton, MouseDownEvent, Pixels, Point, Render,
    UTF16Selection, Window, div, fill, list, point, prelude::*, px, rgb, size,
};
use gpui_kit::base::text::editor_host::{
    BlockNode, Caret, FlowPosition, InlineNode, LeafGeometry, Paragraph, RenderContext, TextMark,
    collect_leaf_geometry, parse_markdown,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::{
    theme::{ACCENT, CANVAS, TEXT_SECONDARY},
    ui::{
        form_factor::FormFactor,
        text_input::{Backspace, Delete, Down, End, Home, Left, Newline, Right, Up},
    },
};

pub(in crate::ui) const MODE: Option<&str> = option_env!("CASTLE_NOTE_PROOF");

#[derive(Clone, Copy)]
enum LeafKind {
    Paragraph,
    Heading(u8),
    Item,
}

struct Leaf {
    /// `None` for blocks the proof only draws.
    kind: Option<LeafKind>,
    text: String,
    marks: Vec<(Range<usize>, TextMark)>,
    node: BlockNode,
}

impl Leaf {
    fn editable(kind: LeafKind, key: usize, paragraph: &Paragraph) -> Option<Self> {
        let mut text = String::new();
        let mut marks = Vec::new();
        for run in paragraph.children() {
            if run.as_image().is_some() || run.as_custom().is_some() {
                return None;
            }
            let start = text.len();
            text.push_str(run.text());
            marks.extend(
                run.mark_runs()
                    .iter()
                    .filter(|(_, mark)| *mark != TextMark::default())
                    .map(|(range, mark)| (start + range.start..start + range.end, mark.clone())),
            );
        }
        let mut leaf = Self {
            kind: Some(kind),
            text,
            marks,
            node: BlockNode::Unknown,
        };
        leaf.rebuild(key, None);
        Some(leaf)
    }

    fn fixed(node: BlockNode) -> Self {
        Self {
            kind: None,
            text: String::new(),
            marks: Vec::new(),
            node,
        }
    }

    fn rebuild(&mut self, key: usize, composing: Option<&Range<usize>>) {
        let mut marks = self.marks.clone();
        marks.extend(composing.map(|range| (range.clone(), TextMark::default().underline())));
        let mut paragraph = Paragraph::default();
        paragraph.push(InlineNode::new(self.text.clone()).marks(marks));
        let paragraph = paragraph.with_leaf_key(key as u64);
        self.node = match self.kind {
            None => return,
            Some(LeafKind::Paragraph) => BlockNode::Paragraph(paragraph),
            Some(LeafKind::Heading(level)) => BlockNode::Heading {
                level,
                children: paragraph,
                span: None,
            },
            Some(LeafKind::Item) => BlockNode::List {
                children: vec![BlockNode::ListItem {
                    children: vec![BlockNode::Paragraph(paragraph)],
                    spread: false,
                    checked: None,
                    task_marker: None,
                    span: None,
                }],
                ordered: false,
                start: None,
                span: None,
            },
        };
    }

    fn splice(&mut self, range: Range<usize>, with: &str) {
        self.text.replace_range(range.clone(), with);
        let end = range.start + with.len();
        let shift = |offset: usize| end + (offset - range.end);
        self.marks.retain_mut(|(mark, style)| {
            mark.start = if mark.start >= range.end {
                shift(mark.start)
            } else {
                mark.start.min(range.start)
            };
            mark.end = if mark.end > range.end || (mark.end == range.end && style.link.is_none()) {
                shift(mark.end)
            } else {
                mark.end.min(range.start)
            };
            mark.start < mark.end
        });
    }
}

fn flatten(blocks: Vec<BlockNode>, leaves: &mut Vec<Leaf>) {
    for block in blocks {
        let key = leaves.len();
        let leaf = match &block {
            BlockNode::Paragraph(text) => Leaf::editable(LeafKind::Paragraph, key, text),
            BlockNode::Heading {
                level, children, ..
            } => Leaf::editable(LeafKind::Heading(*level), key, children),
            BlockNode::List { children, .. } => {
                for item in children {
                    let BlockNode::ListItem { children, .. } = item else {
                        continue;
                    };
                    for child in children {
                        let key = leaves.len();
                        match child {
                            BlockNode::Paragraph(text) => leaves.push(
                                Leaf::editable(LeafKind::Item, key, text)
                                    .unwrap_or_else(|| Leaf::fixed(child.clone())),
                            ),
                            other => flatten(vec![other.clone()], leaves),
                        }
                    }
                }
                continue;
            }
            _ => None,
        };
        leaves.push(leaf.unwrap_or_else(|| Leaf::fixed(block)));
    }
}

pub(in crate::ui) struct NoteProof {
    focus: FocusHandle,
    leaves: Vec<Leaf>,
    leaf: usize,
    caret: Caret,
    /// Where vertical movement started, kept while Up and Down repeat.
    goal_x: Option<Pixels>,
    composing: Option<Range<usize>>,
    geometry: HashMap<u64, LeafGeometry>,
    list: ListState,
    reveal: bool,
    edited_at: Option<Instant>,
    /// Milliseconds from each edit to the end of its paint.
    samples: Vec<f64>,
    drive: Option<Drive>,
}

/// Types and moves through the note by itself when `CASTLE_NOTE_PROOF_DRIVE`
/// is set, so the measurements do not depend on who is typing.
#[derive(Default)]
struct Drive {
    step: usize,
    previous: Option<(usize, i32, i32)>,
    wrong_lines: usize,
    drift: f32,
}

impl NoteProof {
    pub(in crate::ui) fn new(markdown: &str, cx: &mut Context<Self>) -> Self {
        let started = Instant::now();
        let mut leaves = Vec::new();
        flatten(
            parse_markdown(markdown, Default::default()).unwrap_or_default(),
            &mut leaves,
        );
        if MODE.is_some() {
            eprintln!(
                "note proof: opened {} lines in {:.0} ms",
                markdown.lines().count(),
                started.elapsed().as_secs_f64() * 1000.
            );
        }
        let leaf = leaves
            .iter()
            .position(|leaf| leaf.kind.is_some())
            .unwrap_or(0);
        Self {
            focus: cx.focus_handle().tab_stop(true),
            list: ListState::new(leaves.len(), ListAlignment::Top, px(400.)),
            leaves,
            leaf,
            caret: Caret::default(),
            goal_x: None,
            composing: None,
            geometry: HashMap::new(),
            reveal: false,
            edited_at: None,
            samples: Vec::new(),
            drive: std::env::var_os("CASTLE_NOTE_PROOF_DRIVE").map(|_| Drive::default()),
        }
    }

    fn drive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        const EDITS: usize = 480;
        const MOVES: usize = 400;
        let Some(mut drive) = self.drive.take() else {
            return;
        };
        if drive.step == 0 {
            let middle = self.leaves.len() / 2;
            let leaf = (middle..self.leaves.len()).find(|leaf| self.leaves[*leaf].text.len() > 60);
            self.move_to(leaf.unwrap_or(self.leaf), Caret::new(5), cx);
        } else if drive.step <= EDITS {
            let text = if drive.step.is_multiple_of(6) {
                " "
            } else {
                "e"
            };
            self.replace_text_in_range(None, text, window, cx);
        } else if drive.step <= EDITS + MOVES {
            // Moves settle for a few frames, because they may scroll first.
            if drive.step.is_multiple_of(4) {
                self.check_move(&mut drive);
                self.move_vertical(true, 4, window, cx);
            }
        } else {
            eprintln!(
                "note proof: {} moves down, {} landed on the wrong line, {:.1} px largest drift",
                MOVES / 4,
                drive.wrong_lines,
                drive.drift
            );
            return;
        }
        drive.step += 1;
        self.drive = Some(drive);
        cx.notify();
        cx.on_next_frame(window, |this, window, cx| this.drive(window, cx));
    }

    /// Compares the caret's visual line with the one before the last move.
    fn check_move(&self, drive: &mut Drive) {
        let Some(geometry) = self.geometry.get(&(self.leaf as u64)) else {
            drive.wrong_lines += 1;
            return;
        };
        let at = geometry.position_for_caret(self.caret);
        let bounds = geometry.bounds();
        let line = |y: Pixels| (y / geometry.line_height()).round() as i32;
        let here = (
            self.leaf,
            line(at.y - bounds.top()),
            line(bounds.size.height),
        );
        if let Some((leaf, row, rows)) = drive.previous {
            let next_row = here.0 == leaf && here.1 == row + 1;
            let next_leaf = here.0 > leaf
                && here.1 == 0
                && row == rows - 1
                && self.leaves[leaf + 1..here.0]
                    .iter()
                    .all(|leaf| leaf.kind.is_none());
            if !next_row && !next_leaf {
                drive.wrong_lines += 1;
            }
        }
        let ends_line = at.x + px(12.) < self.goal_x.unwrap_or(at.x);
        if !ends_line {
            let drift = (at.x - self.goal_x.unwrap_or(at.x)).abs();
            drive.drift = drive.drift.max(drift.into());
        }
        drive.previous = Some(here);
    }

    /// Repeats a note until it is long enough to measure.
    pub(in crate::ui) fn sample(markdown: &str) -> String {
        if MODE != Some("long") {
            return markdown.to_owned();
        }
        let lines = markdown.lines().count().max(1) + 1;
        format!("{markdown}\n\n").repeat(10_000_usize.div_ceil(lines))
    }

    fn text_here(&self) -> &str {
        self.leaves.get(self.leaf).map_or("", |leaf| &leaf.text)
    }

    fn move_to(&mut self, leaf: usize, caret: Caret, cx: &mut Context<Self>) {
        self.leaf = leaf;
        self.caret = caret;
        self.reveal = true;
        cx.notify();
    }

    fn neighbor(&self, forward: bool) -> Option<usize> {
        let editable = |index: &usize| self.leaves[*index].kind.is_some();
        if forward {
            (self.leaf + 1..self.leaves.len()).find(editable)
        } else {
            (0..self.leaf).rev().find(editable)
        }
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.goal_x = None;
        let text = self.text_here();
        let at = self.caret.index;
        let index = if forward {
            text[at..]
                .graphemes(true)
                .next()
                .map(|next| at + next.len())
        } else {
            text[..at]
                .graphemes(true)
                .next_back()
                .map(|previous| at - previous.len())
        };
        match (index, self.neighbor(forward)) {
            (Some(index), _) => self.move_to(self.leaf, Caret::new(index), cx),
            (None, Some(leaf)) => {
                let index = if forward {
                    0
                } else {
                    self.leaves[leaf].text.len()
                };
                self.move_to(leaf, Caret::new(index), cx);
            }
            (None, None) => {}
        }
    }

    fn move_vertical(
        &mut self,
        down: bool,
        attempts: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(here) = self.geometry.get(&(self.leaf as u64)) else {
            return self.retry_vertical(self.leaf, down, attempts, window, cx);
        };
        let top = here.position_for_caret(self.caret);
        let x = *self.goal_x.get_or_insert(top.x);
        let line = here.line_height();
        let y = top.y + here.caret_height() / 2. + if down { line } else { -line };
        let bounds = here.bounds();
        if y > bounds.top() && y < bounds.bottom() {
            let caret = here.caret_for_position(point(x, y));
            return self.move_to(self.leaf, caret, cx);
        }
        let Some(leaf) = self.neighbor(down) else {
            return;
        };
        let Some(next) = self.geometry.get(&(leaf as u64)) else {
            return self.retry_vertical(leaf, down, attempts, window, cx);
        };
        let bounds = next.bounds();
        let y = if down {
            bounds.top() + next.line_height() / 2.
        } else {
            bounds.bottom() - next.line_height() / 2.
        };
        let caret = next.caret_for_position(point(x, y));
        self.move_to(leaf, caret, cx);
    }

    /// The leaf is outside the laid-out part of the note: bring it in and
    /// finish the move on the next frame.
    fn retry_vertical(
        &mut self,
        leaf: usize,
        down: bool,
        attempts: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if attempts == 0 {
            return;
        }
        self.list.scroll_to_reveal_item(leaf);
        cx.notify();
        cx.on_next_frame(window, move |_, window, cx| {
            cx.on_next_frame(window, move |this, window, cx| {
                this.move_vertical(down, attempts - 1, window, cx);
            });
        });
    }

    fn splice(&mut self, range: Range<usize>, with: &str, cx: &mut Context<Self>) {
        let leaf = self.leaf;
        let Some(target) = self.leaves.get_mut(leaf).filter(|leaf| leaf.kind.is_some()) else {
            return;
        };
        self.edited_at.get_or_insert_with(Instant::now);
        target.splice(range, with);
        self.goal_x = None;
        self.reveal = true;
        cx.notify();
    }

    fn redraw_leaf(&mut self) {
        let leaf = self.leaf;
        if let Some(target) = self.leaves.get_mut(leaf) {
            target.rebuild(leaf, self.composing.as_ref());
            self.list.remeasure_items(leaf..leaf + 1);
        }
    }

    fn erase(&mut self, forward: bool, cx: &mut Context<Self>) {
        let at = self.caret.index;
        let text = self.text_here();
        let range = if forward {
            at..at + text[at..].graphemes(true).next().map_or(0, str::len)
        } else {
            at - text[..at].graphemes(true).next_back().map_or(0, str::len)..at
        };
        self.caret = Caret::new(range.start);
        self.splice(range, "", cx);
        self.redraw_leaf();
    }

    fn click(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if FormFactor::current().policy().requests_virtual_keyboard {
            window.request_virtual_keyboard();
        }
        let distance = |geometry: &LeafGeometry| {
            let bounds = geometry.bounds();
            (bounds.top() - event.position.y)
                .max(event.position.y - bounds.bottom())
                .max(px(0.))
        };
        let hit = self
            .geometry
            .iter()
            .min_by(|(_, a), (_, b)| distance(a).partial_cmp(&distance(b)).unwrap())
            .map(|(key, geometry)| (*key as usize, geometry.caret_for_position(event.position)));
        if let Some((leaf, caret)) = hit {
            self.goal_x = None;
            self.composing = None;
            self.move_to(leaf, caret, cx);
        }
    }

    fn line_edge(&mut self, end: bool, cx: &mut Context<Self>) {
        let Some(geometry) = self.geometry.get(&(self.leaf as u64)) else {
            return;
        };
        let top = geometry.position_for_caret(self.caret).y + geometry.caret_height() / 2.;
        let bounds = geometry.bounds();
        let x = if end { bounds.right() } else { bounds.left() };
        let caret = geometry.caret_for_position(point(x, top));
        self.goal_x = None;
        self.move_to(self.leaf, caret, cx);
    }

    fn painted(&mut self) {
        let Some(edited_at) = self.edited_at.take() else {
            return;
        };
        self.samples.push(edited_at.elapsed().as_secs_f64() * 1000.);
        if self.samples.len().is_multiple_of(60) {
            let mut latest = self.samples[self.samples.len().saturating_sub(240)..].to_vec();
            latest.sort_by(f64::total_cmp);
            eprintln!(
                "note proof: {} edits, median {:.2} ms, 95th percentile {:.2} ms, worst {:.2} ms",
                latest.len(),
                latest[latest.len() / 2],
                latest[latest.len() * 95 / 100],
                latest[latest.len() - 1],
            );
        }
    }

    fn utf8(&self, offset: usize) -> usize {
        let mut units = 0;
        self.text_here()
            .char_indices()
            .find(|(_, character)| {
                let here = units;
                units += character.len_utf16();
                here >= offset
            })
            .map_or(self.text_here().len(), |(index, _)| index)
    }

    fn utf16(&self, offset: usize) -> usize {
        self.text_here()[..offset].encode_utf16().count()
    }

    fn utf16_range(&self, range: &Range<usize>) -> Range<usize> {
        self.utf16(range.start)..self.utf16(range.end)
    }

    fn target(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|range| self.utf8(range.start)..self.utf8(range.end))
            .or_else(|| self.composing.clone())
            .unwrap_or(self.caret.index..self.caret.index)
    }
}

#[cfg(test)]
impl NoteProof {
    fn text(&self, leaf: usize) -> &str {
        &self.leaves[leaf].text
    }

    fn is_bold(&self, leaf: usize, range: Range<usize>) -> bool {
        range.into_iter().all(|at| {
            self.leaves[leaf]
                .marks
                .iter()
                .any(|(mark, style)| style.bold && mark.contains(&at))
        })
    }

    fn caret(&self) -> (usize, usize) {
        (self.leaf, self.caret.index)
    }

    fn place_caret(&mut self, leaf: usize, index: usize) {
        self.leaf = leaf;
        self.caret = Caret::new(index);
        self.goal_x = None;
    }

    fn marked(&self) -> Option<Range<usize>> {
        self.composing.clone()
    }
}

impl Focusable for NoteProof {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EntityInputHandler for NoteProof {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.utf8(range.start)..self.utf8(range.end);
        adjusted.replace(self.utf16_range(&range));
        Some(self.text_here()[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let at = self.utf16(self.caret.index);
        Some(UTF16Selection {
            range: at..at,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.composing.as_ref().map(|range| self.utf16_range(range))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.composing = None;
        self.redraw_leaf();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.target(range);
        self.composing = None;
        self.caret = Caret::new(range.start + text.len());
        self.splice(range, text, cx);
        self.redraw_leaf();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.target(range);
        let start = range.start;
        self.splice(range, text, cx);
        self.composing = (!text.is_empty()).then(|| start..start + text.len());
        let end = selected.map_or(text.encode_utf16().count(), |selected| selected.end);
        let at = self.utf8(self.utf16(start) + end);
        self.caret = Caret::new(at);
        self.redraw_leaf();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let geometry = self.geometry.get(&(self.leaf as u64))?;
        let start = geometry.position_for_caret(Caret::new(self.utf8(range.start)));
        let end = geometry.position_for_caret(Caret::new(self.utf8(range.end)));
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
        let geometry = self.geometry.get(&(self.leaf as u64))?;
        Some(self.utf16(geometry.index_for_position(at)))
    }
}

impl Render for NoteProof {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.drive.as_ref().is_some_and(|drive| drive.step == 0) {
            window.focus(&self.focus, cx);
            self.drive(window, cx);
        }
        let view = cx.entity();
        let leaves = list(self.list.clone(), {
            let view = view.clone();
            move |index, window, cx| {
                let context = RenderContext::from_app(cx)
                    .with_body_font_size(px(16.))
                    .on_link_click(|_, _, _, _| {});
                view.update(cx, |this, cx| {
                    let node = &this.leaves[index].node;
                    let previous = index.checked_sub(1).map(|index| &this.leaves[index].node);
                    let around = previous.into_iter().chain([node]).collect::<Vec<_>>();
                    let flow = FlowPosition::at(&around, around.len() - 1, false);
                    node.render_with_id(("note-proof", index), flow, &context, window, cx)
                })
            }
        })
        .size_full();
        div()
            .id("note-proof")
            .key_context("CastleTextInput")
            .track_focus(&self.focus)
            .size_full()
            .min_h_0()
            .flex_1()
            .bg(rgb(CANVAS))
            .text_color(rgb(TEXT_SECONDARY))
            .text_base()
            .line_height(px(28.))
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(|this, _: &Left, _, cx| this.step(false, cx)))
            .on_action(cx.listener(|this, _: &Right, _, cx| this.step(true, cx)))
            .on_action(
                cx.listener(|this, _: &Up, window, cx| this.move_vertical(false, 4, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &Down, window, cx| this.move_vertical(true, 4, window, cx)),
            )
            .on_action(cx.listener(|this, _: &Home, _, cx| this.line_edge(false, cx)))
            .on_action(cx.listener(|this, _: &End, _, cx| this.line_edge(true, cx)))
            .on_action(cx.listener(|this, _: &Backspace, _, cx| this.erase(false, cx)))
            .on_action(cx.listener(|this, _: &Delete, _, cx| this.erase(true, cx)))
            .on_action(cx.listener(|this, _: &Newline, window, cx| {
                this.replace_text_in_range(None, "\n", window, cx)
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::click))
            .child(
                div()
                    .mx_auto()
                    .max_w(px(780.))
                    .size_full()
                    .px_4()
                    .child(Surface {
                        view,
                        child: leaves.into_any_element(),
                    }),
            )
    }
}

/// Collects where the visible leaves were laid out, then draws the caret and
/// receives text input on top of them.
struct Surface {
    view: Entity<NoteProof>,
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
            if !std::mem::take(&mut view.reveal) {
                return;
            }
            let Some(leaf) = view.geometry.get(&(view.leaf as u64)) else {
                view.list.scroll_to_reveal_item(view.leaf);
                view.reveal = true;
                cx.notify();
                return;
            };
            let top = leaf.position_for_caret(view.caret).y;
            let bottom = top + leaf.line_height();
            let distance = if top < bounds.top() {
                top - bounds.top()
            } else {
                (bottom - bounds.bottom()).max(px(0.))
            };
            if distance != px(0.) {
                view.list.scroll_by(distance);
                cx.notify();
            }
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
        let view = self.view.read(cx);
        let focus = view.focus.clone();
        if focus.is_focused(window)
            && let Some(leaf) = view.geometry.get(&(view.leaf as u64))
        {
            window.paint_quad(fill(
                Bounds::new(
                    leaf.position_for_caret(view.caret),
                    size(px(1.5), leaf.caret_height()),
                ),
                rgb(ACCENT),
            ));
        }
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.view.clone()),
            cx,
        );
        self.view.update(cx, |view, _| view.painted());
    }
}

#[cfg(test)]
mod tests {
    use gpui::{
        Bounds, Entity, EntityInputHandler, Focusable, Modifiers, TestAppContext,
        VisualTestContext, point, px, size,
    };

    use super::{Caret, NoteProof};

    fn open<'a>(
        markdown: &str,
        cx: &'a mut TestAppContext,
    ) -> (Entity<NoteProof>, &'a mut VisualTestContext) {
        cx.update(crate::theme::init_kit);
        cx.update(crate::ui::bind_keys);
        let markdown = markdown.to_owned();
        let (proof, cx) = cx.add_window_view(|_, cx| NoteProof::new(&markdown, cx));
        cx.simulate_resize(size(px(400.), px(600.)));
        cx.update(|window, cx| {
            window.activate_window();
            window.focus(&proof.focus_handle(cx), cx);
            window.draw(cx).clear(cx);
        });
        (proof, cx)
    }

    #[gpui::test]
    fn typing_inside_bold_text_keeps_it_bold_after_a_space(cx: &mut TestAppContext) {
        let (proof, cx) = open("Walk **slowly** home", cx);
        proof.update(cx, |proof, _| proof.place_caret(0, "Walk slowly".len()));
        cx.simulate_input(" now");
        proof.read_with(cx, |proof, _| {
            assert_eq!(proof.text(0), "Walk slowly now home");
            assert!(proof.is_bold(0, 5..15));
            assert!(!proof.is_bold(0, 15..20));
        });
    }

    #[gpui::test]
    fn moving_down_then_up_returns_to_the_same_character(cx: &mut TestAppContext) {
        let long =
            "Alex and **Sofia Rossi** walked from the [harbor](/x) steps to the pocket garden. "
                .repeat(3);
        let (proof, cx) = open(&format!("{long}\n\nShort\n\n{long}"), cx);
        proof.update(cx, |proof, _| proof.place_caret(0, 30));
        for _ in 0..8 {
            cx.simulate_keystrokes("down");
        }
        assert!(proof.read_with(cx, |proof, _| proof.caret().0) > 0);
        for _ in 0..8 {
            cx.simulate_keystrokes("up");
        }
        assert_eq!(proof.read_with(cx, |proof, _| proof.caret()), (0, 30));
    }

    #[gpui::test]
    fn composed_text_stays_marked_until_it_is_committed(cx: &mut TestAppContext) {
        let (proof, cx) = open("Hi there", cx);
        cx.update(|window, cx| {
            proof.update(cx, |proof, cx| {
                proof.place_caret(0, 3);
                proof.replace_and_mark_text_in_range(None, "に", Some(1..1), window, cx);
                assert_eq!(proof.marked(), Some(3..6));
                proof.replace_text_in_range(None, "日本", window, cx);
                assert_eq!((proof.text(0), proof.marked()), ("Hi 日本there", None));
            });
        });
    }

    /// Every character's edges, as laid out: its start, end, and the points a
    /// quarter of the way in from both sides.
    fn edges(proof: &NoteProof) -> Vec<(usize, usize, [gpui::Point<gpui::Pixels>; 2])> {
        let geometry = &proof.geometry[&0];
        proof
            .text(0)
            .char_indices()
            .filter_map(|(start, character)| {
                let end = start + character.len_utf8();
                let from = geometry.position_for_caret(Caret::new(start));
                let to = geometry.position_for_caret(Caret::new(end));
                let quarter = (to.x - from.x) / 4.;
                let y = from.y + geometry.line_height() / 2.;
                (from.y == to.y && quarter > px(0.)).then_some((
                    start,
                    end,
                    [point(from.x + quarter, y), point(to.x - quarter, y)],
                ))
            })
            .collect()
    }

    #[gpui::test]
    fn a_click_lands_on_the_nearest_edge_of_a_character(cx: &mut TestAppContext) {
        let text = "Alex and **Sofia Rossi** walked from the [old harbor](/x) steps to the *pocket* garden.";
        let (proof, cx) = open(text, cx);
        let edges = proof.read_with(cx, |proof, _| edges(proof));
        let lines = edges
            .iter()
            .map(|(.., [at, _])| f32::from(at.y) as i32)
            .collect::<std::collections::BTreeSet<_>>();
        assert!(lines.len() > 1, "the paragraph should wrap");
        assert!(edges.len() > 60);
        for (start, end, points) in edges {
            for (at, expected) in points.into_iter().zip([start, end]) {
                cx.simulate_click(at, Modifiers::default());
                assert_eq!(proof.read_with(cx, |proof, _| proof.caret()), (0, expected));
            }
        }
    }

    #[gpui::test]
    fn one_key_press_moves_over_or_deletes_a_whole_character(cx: &mut TestAppContext) {
        let (proof, cx) = open("a👩\u{200D}👩\u{200D}👧e\u{301}b", cx);
        proof.update(cx, |proof, _| proof.place_caret(0, 0));
        let mut stops = vec![];
        for _ in 0..4 {
            cx.simulate_keystrokes("right");
            stops.push(proof.read_with(cx, |proof, _| proof.caret().1));
        }
        assert_eq!(stops, [1, 19, 22, 23]);
        cx.simulate_keystrokes("left backspace");
        proof.read_with(cx, |proof, _| {
            assert_eq!(proof.text(0), "a👩\u{200D}👩\u{200D}👧b");
        });
        cx.simulate_keystrokes("backspace");
        proof.read_with(cx, |proof, _| assert_eq!(proof.text(0), "ab"));
    }

    #[gpui::test]
    fn reports_where_the_caret_is_to_the_input_method(cx: &mut TestAppContext) {
        let text = "Alex and **Sofia Rossi** walked from the harbor steps to the 日本 garden.";
        let (proof, cx) = open(text, cx);
        let at = proof.read_with(cx, |proof, _| proof.text(0).find("garden").unwrap());
        cx.update(|window, cx| {
            proof.update(cx, |proof, cx| {
                proof.place_caret(0, at);
                let caret = proof.geometry[&0].position_for_caret(Caret::new(at));
                let top = proof.geometry[&0].bounds().top();
                assert!(caret.y > top, "the caret should be on a wrapped line");
                let utf16 = proof.utf16(at);
                let bounds = proof
                    .bounds_for_range(utf16..utf16, Bounds::default(), window, cx)
                    .unwrap();
                assert_eq!(bounds.origin, caret);
            });
        });
    }
}
