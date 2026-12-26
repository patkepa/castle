use super::{Block, Inline};
use crate::ui::canvas::structured::Height;
use gpui::{App, Font, Pixels, Window};
use std::{cell::OnceCell, rc::Rc};

/// One set of board-space measurements per visible card. Panning and zooming
/// only change the screen transform. Resizing or reparsing replaces the set.
pub(super) struct CardHeights {
    blocks: Rc<[Block]>,
    width: Pixels,
    font: Font,
    rem: Pixels,
    scale: f32,
    heights: Vec<OnceCell<Option<BlockHeights>>>,
}

impl CardHeights {
    pub(super) fn for_card(
        blocks: &Rc<[Block]>,
        width: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> Rc<Self> {
        let font = window.text_style().font();
        let rem = window.rem_size();
        let scale = window.scale_factor();
        let state = window.use_keyed_state("canvas-row-heights", cx, |_, _| None::<Rc<Self>>);
        if let Some(cached) = state.read(cx)
            && Rc::ptr_eq(&cached.blocks, blocks)
            && cached.width == width
            && cached.font == font
            && cached.rem == rem
            && cached.scale == scale
        {
            return cached.clone();
        }
        let heights = Rc::new(Self {
            blocks: blocks.clone(),
            width,
            font,
            rem,
            scale,
            heights: (0..blocks.len()).map(|_| OnceCell::new()).collect(),
        });
        state.update(cx, |state, _| *state = Some(heights.clone()));
        heights
    }

    pub(super) fn block(&self, index: usize) -> Option<&BlockHeights> {
        self.heights[index]
            .get_or_init(|| BlockHeights::new(&self.blocks[index]))
            .as_ref()
    }
}

pub(in crate::ui::canvas) struct BlockHeights {
    pub(super) note: Height,
    pub(super) cells: Vec<Vec<Height>>,
}

impl BlockHeights {
    fn new(block: &Block) -> Option<Self> {
        if !static_block(block) {
            return None;
        }
        let cells = match block {
            Block::List { items, .. } => items
                .iter()
                .map(|_| vec![Height::default(), Height::default()])
                .collect(),
            Block::Table { headers, rows, .. } => std::iter::once(headers)
                .chain(rows)
                .map(|row| row.iter().map(|_| Height::default()).collect())
                .collect(),
            _ => Vec::new(),
        };
        Some(Self {
            note: Height::default(),
            cells,
        })
    }
}

// Images and formulae can change size after loading. Footnotes own live
// navigation state. Keep measuring their enclosing blocks on every frame.
fn static_block(block: &Block) -> bool {
    match block {
        Block::Paragraph(parts) | Block::Heading { parts, .. } => static_text(parts),
        Block::List { items, .. } => items
            .iter()
            .all(|item| item.blocks.iter().all(static_block)),
        Block::Quote(blocks) => blocks.iter().all(static_block),
        Block::Table { headers, rows, .. } => std::iter::once(headers)
            .chain(rows)
            .flatten()
            .all(|cell| static_text(cell)),
        Block::Rule | Block::Code { .. } => true,
        Block::Image { .. } | Block::Footnotes(_) => false,
    }
}

fn static_text(parts: &[Inline]) -> bool {
    parts.iter().all(|part| match part {
        Inline::Strong(parts)
        | Inline::Emphasis(parts)
        | Inline::Strike(parts)
        | Inline::Link { label: parts, .. } => static_text(parts),
        Inline::Image { .. } | Inline::Math { .. } | Inline::FootnoteReference { .. } => false,
        Inline::Text(_) | Inline::Break | Inline::Code(_) | Inline::InternalLink { .. } => true,
    })
}
