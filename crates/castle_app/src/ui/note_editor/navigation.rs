//! Map a heading or mention in the compiled reader copy to the corresponding
//! block of the editable note. Never use compiled byte offsets in the source.

use castle_runtime::{
    ATOM, Atom, Block, Content, MarkKind, Position, ResolvedNoteLink, github_slug,
};
use gpui::{AnyElement, App, Context, ListOffset, MouseButton, div, prelude::*, px};
use markdown::mdast::Node;

use super::{HEADER_ROWS, NoteEditor};
use crate::ui::CastleApp;

/// Whether the list of a note's headings has this one.
fn is_listed(block: &Block) -> bool {
    block.containers().is_empty()
        && matches!(block.content(), Content::Heading { level: 2..=4, .. })
}

impl CastleApp {
    /// Which heading in the list of the open note's headings the writing or
    /// reading is under.
    pub(in crate::ui) fn open_note_heading(&self, cx: &App) -> Option<usize> {
        let editor = self.open_note.as_ref()?.editor()?.read(cx);
        editor.heading_here()
    }
}

impl NoteEditor {
    fn heading_here(&self) -> Option<usize> {
        let blocks = self.document().blocks();
        let top = self.list.logical_scroll_top().item_ix;
        let top = top.saturating_sub(HEADER_ROWS);
        // The cursor counts while it is on the page.
        let head = self.document().index_of(self.state.selection().head.block);
        let here = head.filter(|_| self.sharing_caret && self.pen_is_shown());
        let here = here.unwrap_or(top).min(blocks.len().saturating_sub(1));
        let above = blocks.iter().take(here + 1);
        above
            .filter(|block| is_listed(block))
            .count()
            .checked_sub(1)
    }

    pub(super) fn jump_to(&mut self, anchor: &str, cx: &mut Context<Self>) {
        let Some(snapshot) = &self.host.snapshot else {
            return;
        };
        let Some(content) = snapshot.note_content(&self.host.note_id) else {
            return;
        };
        let blocks = self.document().blocks();
        let target = if let Some(occurrence) = anchor.strip_prefix("link-occurrence-") {
            mention_number(&content.content, occurrence).and_then(|nth| self.mention(nth))
        } else {
            // The compiler lists top-level H2 through H4 headings and gives
            // repeated headings different IDs. H1 may already be the title.
            let nth = content
                .headings
                .iter()
                .position(|heading| heading.id == anchor);
            let mut headings = blocks.iter().filter(|block| is_listed(block));
            nth.and_then(|nth| headings.nth(nth)).or_else(|| blocks.iter().find(|block| {
                matches!(block.content(), Content::Heading { text,.. } if github_slug(&text.text)==anchor)
            })).map(|block| Position {block:block.id(), cell:None, offset:0})
        };
        let row = if let Some(at) = target {
            self.row_of(at)
        } else if anchor.is_empty() || github_slug(self.state.title().0) == anchor {
            0
        } else {
            return;
        };
        self.reveal_destination(row, target, cx);
    }

    pub(super) fn jump_to_passage(&mut self, query: &str, cx: &mut Context<Self>) {
        let find = |text| super::find::Find::first_hit(text, &self.state, &self.host);
        let hit = find(query).or_else(|| {
            query
                .contains(' ')
                .then(|| query.split_whitespace().max_by_key(|word| word.len()))
                .flatten()
                .and_then(find)
        });
        if let Some(at) = hit {
            self.reveal_destination(self.row_of(at), Some(at), cx);
        }
    }

    fn reveal_destination(&mut self, row: usize, target: Option<Position>, cx: &mut Context<Self>) {
        self.list.scroll_to(ListOffset {
            item_ix: row,
            offset_in_item: px(0.),
        });
        self.reveal = 0;
        self.pending_lines = None;
        self.destination = target.map(|at| (at.block, cx.background_executor().now()));
        self.jump = target.filter(|p| p.cell.is_some() || p.offset > 0);
        cx.notify();
    }

    fn mention(&self, mut nth: usize) -> Option<Position> {
        for block in self.document().blocks() {
            for (cell, _) in block.leaves() {
                let Some(text) = block.text_at(cell) else {
                    continue;
                };
                let marks = text.marks.iter().filter_map(|mark| {
                    matches!(mark.kind, MarkKind::Link { .. }).then_some(mark.range.start)
                });
                let notes = text.text.match_indices(ATOM).zip(&text.atoms).filter_map(
                    |((offset, _), atom)| {
                        let Atom::NoteLink { target, embed, .. } = atom else {
                            return None;
                        };
                        matches!(
                            self.host.resolve(target, *embed),
                            Some(ResolvedNoteLink::Note { .. })
                        )
                        .then_some(offset)
                    },
                );
                let mut links = marks.chain(notes).collect::<Vec<_>>();
                if nth < links.len() {
                    links.sort_unstable();
                    return Some(Position {
                        block: block.id(),
                        cell,
                        offset: links[nth],
                    });
                }
                nth -= links.len();
            }
        }
        None
    }

    /// On narrow windows the connections share the editor's scroll surface.
    /// Keep a trailing blank row for clicks below the document.
    pub(super) fn sync_footer_rows(&self) {
        let groups = self
            .host
            .snapshot
            .as_ref()
            .filter(|_| self.connections_below)
            .and_then(|library| library.note_content(&self.host.note_id))
            .map_or(0, |content| content.backlinks.len());
        let start = super::HEADER_ROWS + self.rows.len();
        let count = groups + usize::from(groups > 0) + 1;
        let end = self.list.item_count();
        if end != start + count {
            self.list.splice(start..end, count);
        }
    }

    pub(super) fn footer(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        if self.connections_below
            && let Some(library) = &self.host.snapshot
            && let Some(content) = library.note_content(&self.host.note_id)
            && !content.backlinks.is_empty()
            && index <= content.backlinks.len()
            && let Ok(row) = self.host.app.update(cx, |app, cx| {
                app.connection_row(library, content, index, cx)
            })
        {
            return div()
                .when(index == 0, |row| row.pt_8())
                .child(
                    div()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(row),
                )
                .into_any_element();
        }
        div()
            .h(px(if index == 0 { 160. } else { 32. }))
            .into_any_element()
    }
}

/// Backlink anchors count UTF-16 columns in the compiled Markdown. Count only
/// real links, skipping examples in code and destinations inside images.
fn mention_number(source: &str, occurrence: &str) -> Option<usize> {
    let (line, column) = occurrence.split_once('-')?;
    let (line, column) = (line.parse::<usize>().ok()?, column.parse::<usize>().ok()?);
    let root = castle_runtime::parse_markdown_ast(source)?;
    let mut stack = vec![&root];
    let mut nth = 0;
    while let Some(node) = stack.pop() {
        if matches!(node, Node::Link(_) | Node::LinkReference(_)) {
            let at = &node.position()?.start;
            if at.line == line {
                let before = source.get(..at.offset)?.rsplit('\n').next()?;
                if before.encode_utf16().count() + 1 == column {
                    return Some(nth);
                }
            }
            nth += 1;
        } else if let Some(children) = node.children() {
            stack.extend(children.iter().rev());
        }
    }
    None
}

#[test]
fn mention_columns_count_utf16_and_skip_code() {
    assert_eq!(
        mention_number("[earlier](/a)\n\n`[sample](b)`\n\n🪻 [here](/b)", "5-4"),
        Some(1)
    );
}
