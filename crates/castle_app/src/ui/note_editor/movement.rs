//! Where the caret goes, and what is under the pointer.

use std::cmp::Ordering;

use castle_runtime::{ATOM, Atom, Container, Content, MarkKind, Position, Selection, Unit};
use gpui::{Bounds, Context, ListOffset, Pixels, Point, Window, point, px};
use gpui_kit::base::text::editor_host::{Caret, CaretAffinity, LeafGeometry};
use unicode_segmentation::UnicodeSegmentation;

use super::{
    HEADER_ROWS, NoteEditor,
    blocks::{Cell, is_hidden, leaf_key},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Character {
        forward: bool,
    },
    Word {
        forward: bool,
    },
    /// To the start or end of the line as it is shown.
    LineEdge {
        forward: bool,
    },
    /// To the start or end of the block, or of the next one.
    Block {
        forward: bool,
    },
    Document {
        forward: bool,
    },
    Line {
        forward: bool,
    },
    Page {
        forward: bool,
    },
}

impl Step {
    fn is_forward(self) -> bool {
        match self {
            Self::Character { forward }
            | Self::Word { forward }
            | Self::LineEdge { forward }
            | Self::Block { forward }
            | Self::Document { forward }
            | Self::Line { forward }
            | Self::Page { forward } => forward,
        }
    }
}

/// A place in the text, and which side of a wrapped line's end it is on.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hit {
    pub(super) position: Position,
    pub(super) upstream: bool,
}

/// Lines to move by as soon as they are laid out.
#[derive(Clone, Copy)]
pub(super) struct PendingLines {
    forward: bool,
    select: bool,
    count: usize,
    attempts: usize,
}

enum Beside {
    At(Hit),
    /// There is no other line.
    Edge,
    /// The row it is in has to be laid out first.
    Row(usize),
}

#[derive(Clone)]
pub(super) enum Link {
    Address(String),
    Note { target: String, embed: bool },
    Footnote(String),
}

/// How far a point is from a text, first up or down and then sideways.
fn distance(bounds: Bounds<Pixels>, at: Point<Pixels>) -> (Pixels, Pixels) {
    (
        (bounds.top() - at.y)
            .max(at.y - bounds.bottom())
            .max(px(0.)),
        (bounds.left() - at.x)
            .max(at.x - bounds.right())
            .max(px(0.)),
    )
}

fn nearest(a: (Pixels, Pixels), b: (Pixels, Pixels)) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

impl NoteEditor {
    pub(super) fn geometry_of(&self, at: Position) -> Option<&LeafGeometry> {
        self.geometry.get(&leaf_key(at.block, at.cell))
    }

    pub(super) fn caret_at(&self, hit: Hit) -> Caret {
        if hit.upstream {
            Caret::upstream(hit.position.offset)
        } else {
            Caret::new(hit.position.offset)
        }
    }

    pub(super) fn head(&self) -> Hit {
        Hit {
            position: self.state.selection().head,
            upstream: self.upstream,
        }
    }

    fn hit_in(geometry: &LeafGeometry, at: Position, point: Point<Pixels>) -> Hit {
        let caret = geometry.caret_for_position(point);
        Hit {
            position: Position {
                offset: caret.index,
                ..at
            },
            upstream: caret.affinity == CaretAffinity::Upstream,
        }
    }

    /// The text nearest to a point.
    pub(super) fn leaf_near(&self, at: Point<Pixels>) -> Option<(Position, &LeafGeometry)> {
        let (key, geometry) = self
            .geometry
            .iter()
            .min_by(|(_, a), (_, b)| nearest(distance(a.bounds(), at), distance(b.bounds(), at)))?;
        let mut blocks = self.state.document().blocks().iter();
        let block = blocks.find(|block| block.id().number() == key >> 32)?;
        let (cell, _) = block
            .leaves()
            .find(|(cell, _)| leaf_key(block.id(), *cell) == *key)?;
        let start = Position {
            block: block.id(),
            cell,
            offset: 0,
        };
        Some((start, geometry))
    }

    pub(super) fn hit(&self, at: Point<Pixels>) -> Option<Hit> {
        let (start, geometry) = self.leaf_near(at)?;
        Some(Self::hit_in(geometry, start, at))
    }

    /// The character drawn under a point.
    pub(super) fn character_at(&self, at: Point<Pixels>) -> Option<Position> {
        let (start, geometry) = self.leaf_near(at)?;
        if !geometry.bounds().contains(&at) {
            return None;
        }
        if let Some(atom) = geometry.atom_at(at) {
            return Some(Position {
                offset: atom.start,
                ..start
            });
        }
        let caret = geometry.caret_for_position(at);
        let here = geometry.position_for_caret(caret);
        if at.y < here.y || at.y > here.y + geometry.line_height() {
            return None;
        }
        let text = self.state.text_of(start);
        let offset = if at.x < here.x {
            text[..caret.index].grapheme_indices(true).next_back()?.0
        } else {
            let next = text[caret.index..].graphemes(true).next()?;
            let end = geometry.position_for_caret(Caret::upstream(caret.index + next.len()));
            if end.y != here.y || at.x > end.x {
                return None;
            }
            caret.index
        };
        Some(Position { offset, ..start })
    }

    pub(super) fn link_at(&self, at: Point<Pixels>) -> Option<Link> {
        self.link_at_position(self.character_at(at)?)
    }

    pub(super) fn link_at_position(&self, at: Position) -> Option<Link> {
        let document = self.state.document();
        let block = &document.blocks()[document.index_of(at.block)?];
        let text = block.text_at(at.cell)?;
        if text.text[at.offset..].starts_with(ATOM) {
            let atom = text.text[..at.offset].matches(ATOM).count();
            return match text.atoms.get(atom)? {
                Atom::NoteLink { target, embed, .. } => Some(Link::Note {
                    target: target.clone(),
                    embed: *embed,
                }),
                Atom::Footnote { label } => Some(Link::Footnote(label.clone())),
                Atom::Image { .. } | Atom::Math { .. } => None,
            };
        }
        text.marks.iter().find_map(|mark| match &mark.kind {
            MarkKind::Link { address, .. } if mark.range.contains(&at.offset) => {
                Some(Link::Address(address.clone()))
            }
            _ => None,
        })
    }

    /// The row where a footnote's text or its number is.
    pub(super) fn footnote_row(&self, label: &str, is_text: bool) -> Option<usize> {
        let is_same = |other: &str| other.to_lowercase() == label.to_lowercase();
        let mut blocks = self.state.document().blocks().iter();
        let index = blocks.position(|block| {
            if is_text {
                return block
                    .containers()
                    .iter()
                    .any(|it| matches!(it, Container::Footnote { label, .. } if is_same(label)));
            }
            let mut texts = block.leaves().filter_map(|(cell, _)| block.text_at(cell));
            texts.any(|text| {
                let mut atoms = text.atoms.iter();
                atoms.any(|atom| matches!(atom, Atom::Footnote { label } if is_same(label)))
            })
        })?;
        Some(index + HEADER_ROWS)
    }

    /// Orders places as they follow each other in the note.
    pub(super) fn order(&self, at: Position) -> (Option<usize>, Cell, usize) {
        (self.state.document().index_of(at.block), at.cell, at.offset)
    }

    /// The word or the whole text under a point, and just the place for
    /// `Unit::Character`.
    pub(super) fn unit_at(&self, at: Point<Pixels>, unit: Unit) -> Option<(Hit, Hit)> {
        let hit = self.hit(at)?;
        let text = self.state.text_of(hit.position);
        let range = match unit {
            Unit::Character | Unit::Document => return Some((hit, hit)),
            Unit::Block => 0..text.len(),
            Unit::Word => {
                let offset = self
                    .character_at(at)
                    .map_or(hit.position.offset, |character| character.offset);
                let mut words = text.split_word_bound_indices().rev();
                let word = words.find(|(start, _)| *start <= offset);
                word.map_or(0..0, |(start, word)| start..start + word.len())
            }
        };
        let place = |offset| Hit {
            position: Position {
                offset,
                ..hit.position
            },
            upstream: false,
        };
        Some((place(range.start), place(range.end)))
    }

    pub(super) fn move_by(
        &mut self,
        step: Step,
        select: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let forward = step.is_forward();
        let selection = self.state.selection();
        if !select && !selection.is_caret() {
            // What was selected collapses to the side of the movement.
            let (start, end) = self.state.range();
            let at = if forward { end } else { start };
            self.state.select(Selection::caret(at));
            self.upstream = false;
            self.goal_x = None;
            if matches!(step, Step::Character { .. }) {
                return self.moved(cx);
            }
        }
        let head = self.state.selection().head;
        let unit = match step {
            Step::Line { .. } => {
                if !select
                    && !forward
                    && self.line_edge(false).position
                        == self.state.next(head, Unit::Document, false)
                    && self.enter_title(window, cx)
                {
                    return;
                }
                return self.move_lines(
                    PendingLines {
                        forward,
                        select,
                        count: 1,
                        attempts: 4,
                    },
                    cx,
                );
            }
            Step::Page { .. } => return self.move_page(forward, select, window, cx),
            Step::LineEdge { .. } => {
                let hit = self.line_edge(forward);
                return self.go_to(hit, select, cx);
            }
            Step::Character { .. } => Unit::Character,
            Step::Word { .. } => Unit::Word,
            Step::Block { .. } => Unit::Block,
            Step::Document { .. } => {
                // The caret cannot be on a divider, but it can be past it.
                let blocks = self.state.document().blocks().iter();
                let mut shown = blocks.filter(|block| !is_hidden(block));
                let last = if forward {
                    shown.next_back()
                } else {
                    shown.next()
                };
                let is_divider = last.is_some_and(|block| block.leaves().next().is_none());
                if is_divider && !select && self.state.make_room(forward) {
                    return self.after_edit(cx);
                }
                Unit::Document
            }
        };
        let position = self.state.next(head, unit, forward);
        let hit = Hit {
            position,
            upstream: false,
        };
        self.go_to(hit, select, cx);
    }

    /// Puts the caret somewhere, or that end of the selection.
    pub(super) fn go_to(&mut self, hit: Hit, select: bool, cx: &mut Context<Self>) {
        let anchor = if select {
            self.state.selection().anchor
        } else {
            hit.position
        };
        self.state.select(Selection {
            anchor,
            head: hit.position,
        });
        self.upstream = hit.upstream;
        self.goal_x = None;
        self.moved(cx);
    }

    /// The start or end of the line that the caret is in.
    pub(super) fn line_edge(&self, forward: bool) -> Hit {
        let head = self.head();
        let Some(geometry) = self.geometry_of(head.position) else {
            let position = Position {
                offset: if forward {
                    self.state.text_of(head.position).len()
                } else {
                    0
                },
                ..head.position
            };
            return Hit {
                position,
                upstream: false,
            };
        };
        let bounds = geometry.bounds();
        let x = if forward {
            bounds.right() + px(1.)
        } else {
            bounds.left() - px(1.)
        };
        let top = geometry.position_for_caret(self.caret_at(head)).y;
        let y = top + geometry.line_height() / 2.;
        Self::hit_in(geometry, head.position, point(x, y))
    }

    pub(super) fn move_lines(&mut self, mut lines: PendingLines, cx: &mut Context<Self>) {
        if let Some(pending) = self.pending_lines.take()
            && pending.forward == lines.forward
        {
            lines.count += pending.count;
        }
        while lines.count > 0 {
            let head = self.head();
            let x = match (self.goal_x, self.geometry_of(head.position)) {
                (Some(x), _) => Some(x),
                (None, Some(here)) => Some(here.position_for_caret(self.caret_at(head)).x),
                (None, None) => None,
            };
            let beside = match x {
                Some(x) => self.line_beside(head, lines.forward, x),
                None => Beside::Row(self.row_of(head.position)),
            };
            let hit = match beside {
                Beside::At(hit) => hit,
                Beside::Edge if !lines.select && self.state.make_room(lines.forward) => {
                    return self.after_edit(cx);
                }
                Beside::Edge => Hit {
                    position: Position {
                        offset: if lines.forward {
                            self.state.text_of(head.position).len()
                        } else {
                            0
                        },
                        ..head.position
                    },
                    upstream: false,
                },
                Beside::Row(row) => {
                    if lines.attempts > 0 {
                        lines.attempts -= 1;
                        self.pending_lines = Some(lines);
                        self.show_row(row, cx);
                    }
                    return;
                }
            };
            self.go_to(hit, lines.select, cx);
            self.goal_x = x;
            lines.count -= 1;
        }
    }

    pub(super) fn row_of(&self, at: Position) -> usize {
        let index = self.state.document().index_of(at.block);
        index.unwrap_or_default() + HEADER_ROWS
    }

    /// Scrolls a row into view, wherever it is.
    pub(super) fn show_row(&mut self, row: usize, cx: &mut Context<Self>) {
        if self.list.bounds_for_item(row).is_some() {
            self.list.scroll_to_reveal_item(row);
        } else {
            // The list does not know how tall the rows on the way are.
            self.list.scroll_to(ListOffset {
                item_ix: row.saturating_sub(2),
                offset_in_item: px(0.),
            });
        }
        cx.notify();
    }

    fn line_beside(&self, from: Hit, down: bool, x: Pixels) -> Beside {
        let Some(here) = self.geometry_of(from.position) else {
            return Beside::Row(self.row_of(from.position));
        };
        let bounds = here.bounds();
        let top = here.position_for_caret(self.caret_at(from)).y;
        // Lines with an image are taller than others.
        let step = here.line_height() / 2.;
        let mut y = top + step;
        loop {
            y += if down { step } else { -step };
            if y <= bounds.top() || y >= bounds.bottom() {
                break;
            }
            let hit = Self::hit_in(here, from.position, point(x, y));
            let found = here.position_for_caret(self.caret_at(hit)).y;
            if (down && found > top + px(1.)) || (!down && found < top - px(1.)) {
                return Beside::At(hit);
            }
        }

        let Some((index, cells)) = self.leaves_beside(from.position, down) else {
            return Beside::Edge;
        };
        let block = self.state.document().blocks()[index].id();
        let mut found = Vec::new();
        for cell in cells {
            let start = Position {
                block,
                cell,
                offset: 0,
            };
            match self.geometry_of(start) {
                Some(geometry) => found.push((start, geometry)),
                None => return Beside::Row(index + HEADER_ROWS),
            }
        }
        let sideways = |geometry: &LeafGeometry| {
            let bounds = geometry.bounds();
            distance(bounds, point(x, bounds.top())).1
        };
        let next = found
            .into_iter()
            .min_by(|(_, a), (_, b)| nearest((sideways(a), px(0.)), (sideways(b), px(0.))));
        let Some((start, geometry)) = next else {
            return Beside::Edge;
        };
        let bounds = geometry.bounds();
        let half = geometry.line_height().min(bounds.size.height) / 2.;
        let y = if down {
            bounds.top() + half
        } else {
            bounds.bottom() - half
        };
        Beside::At(Self::hit_in(geometry, start, point(x, y)))
    }

    /// The block with the texts above or below this one. A table has several
    /// beside each other.
    fn leaves_beside(&self, from: Position, down: bool) -> Option<(usize, Vec<Cell>)> {
        let blocks = self.state.document().blocks();
        let index = self.state.document().index_of(from.block)?;
        let cells_in = |index: usize, row: usize| {
            let cells = blocks[index].leaves().map(|(cell, _)| cell);
            let in_row = cells.filter(|cell| cell.is_none_or(|(at, _)| at == row));
            in_row.collect::<Vec<_>>()
        };
        if let Some((row, _)) = from.cell {
            let row = if down {
                Some(row + 1)
            } else {
                row.checked_sub(1)
            };
            let cells = row.map_or(Vec::new(), |row| cells_in(index, row));
            if !cells.is_empty() {
                return Some((index, cells));
            }
        }
        let has_text = |index: &usize| blocks[*index].leaves().next().is_some();
        let index = if down {
            (index + 1..blocks.len()).find(has_text)?
        } else {
            (0..index).rev().find(has_text)?
        };
        let row = match blocks[index].content() {
            Content::Table(table) if !down => table.rows.len().saturating_sub(1),
            _ => 0,
        };
        Some((index, cells_in(index, row)))
    }

    fn move_page(
        &mut self,
        forward: bool,
        select: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let viewport = self.list.viewport_bounds();
        let head = self.head();
        let Some(geometry) = self.geometry_of(head.position) else {
            return self.go_to(head, select, cx);
        };
        let line = geometry.line_height();
        let at = geometry.position_for_caret(self.caret_at(head));
        let x = *self.goal_x.get_or_insert(at.x);
        let y = (at.y + line / 2.)
            .max(viewport.top() + line)
            .min(viewport.bottom() - line);
        let distance = viewport.size.height - line * 2.;
        let before = self.list.scroll_px_offset_for_scrollbar().y;
        self.list
            .scroll_by(if forward { distance } else { -distance });
        cx.notify();
        cx.on_next_frame(window, move |editor, _, cx| {
            let is_edge = editor.list.scroll_px_offset_for_scrollbar().y == before;
            if is_edge {
                let step = Unit::Document;
                let position = editor.state.next(editor.head().position, step, forward);
                let hit = Hit {
                    position,
                    upstream: false,
                };
                return editor.go_to(hit, select, cx);
            }
            if let Some(hit) = editor.hit(point(x, y)) {
                editor.go_to(hit, select, cx);
                editor.goal_x = Some(x);
            }
        });
    }
}
