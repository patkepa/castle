mod heights;

use castle_runtime::AppSnapshot;
use gpui::{AnyElement, Context, Div, FontWeight, Stateful, div, prelude::*, px, rgb};
pub(super) use heights::BlockHeights;
use heights::CardHeights;
use std::{collections::HashMap, rc::Rc};

use super::{
    CastleApp,
    structured::{
        BoardRows, CARD_LINE, CARD_SIDES, CARD_TEXT, CARD_TOP, Cell, MarkdownLayout, RowKind,
        card_heading,
    },
};
use crate::{
    theme::*,
    ui::{
        brick::Inks,
        markdown::{self, Block, Inline, TableAlignment},
        media::markdown_image::local_markdown_image,
        notes::{
            footnotes::{self, FootnoteNavigation, FootnoteScroll},
            inline_image_path,
        },
    },
};

#[derive(Default)]
pub(super) struct MarkdownCache {
    entries: HashMap<String, CachedBlocks>,
}

struct CachedBlocks {
    blocks: Rc<[Block]>,
    visible: bool,
}

impl MarkdownCache {
    pub(super) fn begin_frame(&mut self) {
        self.entries
            .retain(|_, entry| std::mem::take(&mut entry.visible));
    }

    pub(super) fn blocks_for(&mut self, text: &str) -> Rc<[Block]> {
        if let Some(entry) = self.entries.get_mut(text) {
            entry.visible = true;
            return entry.blocks.clone();
        }
        let blocks: Rc<[Block]> = markdown::parse(text).into();
        self.entries.insert(
            text.to_owned(),
            CachedBlocks {
                blocks: blocks.clone(),
                visible: true,
            },
        );
        blocks
    }
}

pub(super) struct CardLayout {
    pub inner_width: f64,
    pub ink: Option<super::drawing::NoteLayout>,
    pub inks: Inks,
}

impl CastleApp {
    pub(super) fn render_canvas_markdown(
        &self,
        blocks: Rc<[Block]>,
        source_id: &str,
        library: &AppSnapshot,
        CardLayout {
            inner_width,
            ink,
            inks,
        }: CardLayout,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let zoom = self.canvas.zoom();
        let scale = |size: f32| px(size * zoom as f32);
        let width = px((inner_width as f32 - 2. * CARD_SIDES).max(0.));
        let content_width = width * zoom as f32;
        let footnotes =
            matches!(blocks.last(), Some(Block::Footnotes(_))).then(FootnoteNavigation::default);
        let content = div()
            .id("canvas-card-markdown")
            .debug_selector(|| "canvas-card-markdown".into())
            .min_h_0()
            .min_w_0()
            .flex_1()
            .overflow_y_scroll()
            .px(scale(CARD_SIDES))
            .pt(scale(if source_id.is_empty() { CARD_TOP } else { 5. }))
            .pb(scale(CARD_TOP))
            .flex()
            .flex_col()
            .gap(scale(6.))
            .text_color(rgb(inks.body))
            .text_size(scale(CARD_TEXT))
            // GPUI snaps each editor line to a device pixel before measuring a paragraph.
            .line_height(if source_id.is_empty() {
                window.pixel_snap(scale(CARD_LINE))
            } else {
                scale(CARD_LINE)
            });
        // Long notes can extend many screens below a card. Keep footnote
        // navigation on the scroll container that owns its anchor locations.
        if blocks.len() >= 12 && footnotes.is_none() {
            let heights = CardHeights::for_card(&blocks, width, window, cx);
            let state = window.use_keyed_state("canvas-block-list", cx, |_, _| {
                // GPUI clamps scrolling to measured rows. Keep a few more
                // measured so Option-wheel can advance past the first screen.
                gpui::ListState::new(blocks.len(), gpui::ListAlignment::Top, px(120.))
            });
            let state = state.read(cx).clone();
            if state.item_count() != blocks.len() {
                state.reset(blocks.len());
            }
            let source_id = source_id.to_owned();
            let render = cx.processor(move |this, index: usize, window, cx| {
                let Some(library) = this.library_state.snapshot() else {
                    return div().into_any_element();
                };
                let block = this
                    .render_canvas_markdown_block(
                        &blocks[index],
                        &source_id,
                        library,
                        MarkdownLayout {
                            zoom,
                            width,
                            measuring: false,
                            inks,
                            text: window.text_system(),
                            heights: heights.block(index),
                        },
                        None,
                        cx,
                    )
                    .when_some(ink.as_ref(), |row, ink| ink.track(row, index))
                    .id(("canvas-markdown-block", index))
                    .debug_selector(move || format!("canvas-markdown-block-{index}"));
                div()
                    // The list viewport is pixel-snapped. Keep its rows at the
                    // same board width used by non-virtualized cards.
                    .w(content_width)
                    .when(index > 0, |row| row.pt(px((6. * zoom) as f32)))
                    .child(block)
                    .into_any_element()
            });
            return content
                .overflow_hidden()
                .child(gpui::list(state, render).flex_1().min_h_0().w_full())
                .into_any_element();
        }
        let structured = blocks
            .iter()
            .any(|block| matches!(block, Block::List { .. } | Block::Table { .. }));
        let heights = structured.then(|| CardHeights::for_card(&blocks, width, window, cx));
        let layout = MarkdownLayout {
            zoom,
            width,
            measuring: false,
            inks,
            text: window.text_system(),
            heights: None,
        };
        let content =
            if let Some(heights) = heights {
                let rows = blocks
                    .iter()
                    .enumerate()
                    .map(|(index, block)| {
                        let heights = heights.block(index);
                        let layout = MarkdownLayout { heights, ..layout };
                        vec![Cell::new(
                            layout,
                            px(0.),
                            heights.map(|h| &h.note),
                            |cell| {
                                self.render_canvas_markdown_block(
                                    block,
                                    source_id,
                                    library,
                                    cell,
                                    footnotes.as_ref(),
                                    cx,
                                )
                                .when_some(ink.as_ref().filter(|_| !cell.measuring), |row, ink| {
                                    ink.track(row, index)
                                })
                            },
                        )]
                    })
                    .collect();
                content.child(BoardRows {
                    kind: RowKind::Note,
                    inks,
                    zoom,
                    rows,
                })
            } else {
                let rows = self.canvas_markdown_children(
                    &blocks,
                    source_id,
                    library,
                    layout,
                    footnotes.as_ref(),
                    cx,
                );
                content.children(rows.into_iter().enumerate().map(|(index, row)| {
                    row.when_some(ink.as_ref(), |row, ink| ink.track(row, index))
                }))
            };
        if let Some(navigation) = footnotes {
            FootnoteScroll {
                content,
                navigation,
            }
            .into_any_element()
        } else {
            content.into_any_element()
        }
    }

    pub(super) fn canvas_markdown_children(
        &self,
        blocks: &[Block],
        source_id: &str,
        library: &AppSnapshot,
        layout: MarkdownLayout,
        footnotes: Option<&FootnoteNavigation>,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        // Nested grids have their own row indices. Their total height is
        // covered by the enclosing cell.
        let layout = MarkdownLayout {
            heights: None,
            ..layout
        };
        blocks
            .iter()
            .enumerate()
            .map(|(index, block)| {
                self.render_canvas_markdown_block(block, source_id, library, layout, footnotes, cx)
                    .id(("canvas-markdown-block", index))
                    .debug_selector(move || format!("canvas-markdown-block-{index}"))
                    .flex_none()
            })
            .collect()
    }

    fn render_canvas_markdown_block(
        &self,
        block: &Block,
        source_id: &str,
        library: &AppSnapshot,
        layout: MarkdownLayout,
        footnotes: Option<&FootnoteNavigation>,
        cx: &mut Context<Self>,
    ) -> Div {
        let zoom = layout.zoom;
        let inks = layout.inks;
        let scale = |size| px((size * zoom) as f32);
        match block {
            Block::Heading { level, parts, .. } => div()
                .font_family(HEAD_FONT)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(card_heading(*level) * zoom as f32))
                .text_color(rgb(inks.title))
                .child(self.canvas_inline_row(
                    parts.clone(),
                    source_id,
                    footnotes,
                    (zoom, inks),
                    cx,
                )),
            Block::Paragraph(parts) => {
                self.canvas_inline_row(parts.clone(), source_id, footnotes, (zoom, inks), cx)
            }
            Block::Quote(blocks) => div()
                .pl(scale(7.))
                .border_l(scale(2.))
                .border_color(rgb(inks.faint))
                .children(self.canvas_markdown_children(
                    blocks,
                    source_id,
                    library,
                    layout.inset(px(9.)),
                    footnotes,
                    cx,
                )),
            Block::List { start, items } => {
                let rows = items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        let marker = markdown::list_marker_label(*start, index, item.checked);
                        let run = gpui::TextStyle {
                            font_family: UI_FONT.into(),
                            ..Default::default()
                        }
                        .to_run(marker.len());
                        let marker_width = layout
                            .text
                            .shape_line(marker.clone().into(), px(CARD_TEXT), &[run], None)
                            .width
                            .ceil();
                        let body_left = px(13.) + marker_width;
                        let body = match item.blocks.as_slice() {
                            [Block::Paragraph(parts)] => plain_text(parts),
                            _ => None,
                        };
                        vec![
                            Cell::new(
                                MarkdownLayout {
                                    width: marker_width,
                                    ..layout
                                },
                                px(8.),
                                layout.heights.map(|h| &h.cells[index][0]),
                                |cell| {
                                    div().child(super::CanvasText::new(marker.clone(), cell.zoom))
                                },
                            )
                            .plain(Some(&marker), gpui::TextAlign::Left),
                            Cell::new(
                                layout.inset(body_left),
                                body_left,
                                layout.heights.map(|h| &h.cells[index][1]),
                                |cell| {
                                    div().min_w_0().flex().flex_col().children(
                                        self.canvas_markdown_children(
                                            &item.blocks,
                                            source_id,
                                            library,
                                            cell,
                                            footnotes,
                                            cx,
                                        ),
                                    )
                                },
                            )
                            .plain(body, gpui::TextAlign::Left),
                        ]
                    })
                    .collect();
                div().child(BoardRows {
                    kind: RowKind::List,
                    inks: layout.inks,
                    zoom,
                    rows,
                })
            }
            Block::Code { code, .. } => div()
                .px(scale(8.))
                .py(scale(6.))
                .rounded(scale(4.))
                .bg(gpui::rgba(inks.ground))
                .font_family(CODE_FONT)
                .text_size(scale(12.))
                .child(super::CanvasText::new(code.clone(), zoom)),
            Block::Table {
                alignments,
                headers,
                rows,
            } => {
                let rows = std::iter::once(headers)
                    .chain(rows)
                    .enumerate()
                    .map(|(row, cells)| {
                        let width = layout.width / cells.len().max(1) as f32;
                        let content = MarkdownLayout { width, ..layout }.inset(px(8.));
                        cells
                            .iter()
                            .enumerate()
                            .map(|(column, parts)| {
                                Cell::new(
                                    content,
                                    width * column as f32 + px(4.),
                                    layout.heights.map(|h| &h.cells[row][column]),
                                    |cell| {
                                        div()
                                            .when(row == 0, |cell| {
                                                cell.font_weight(FontWeight::SEMIBOLD)
                                            })
                                            .child(alignments[column].layout_cell(
                                                self.canvas_inline_row(
                                                    parts.clone(),
                                                    source_id,
                                                    footnotes,
                                                    (cell.zoom, inks),
                                                    cx,
                                                ),
                                            ))
                                    },
                                )
                                .plain(
                                    plain_text(parts),
                                    match alignments[column] {
                                        TableAlignment::Center => gpui::TextAlign::Center,
                                        TableAlignment::Right => gpui::TextAlign::Right,
                                        _ => gpui::TextAlign::Left,
                                    },
                                )
                            })
                            .collect()
                    })
                    .collect();
                div().child(BoardRows {
                    kind: RowKind::Table,
                    inks: layout.inks,
                    zoom,
                    rows,
                })
            }
            Block::Image { alt, source } => {
                if let Some(image) =
                    self.render_markdown_web_image(source, alt, Some(scale(300.)), cx)
                {
                    return image;
                }
                let asset = library
                    .asset_path(source)
                    .or_else(|| inline_image_path(library, source_id, source));
                if let Some(path) = asset {
                    div()
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(Self::pan_canvas_image))
                        .child(local_markdown_image(path, Some(scale(300.)), None))
                } else {
                    div().text_color(rgb(inks.faint)).child(if alt.is_empty() {
                        source.clone()
                    } else {
                        alt.clone()
                    })
                }
            }
            Block::Footnotes(notes) => {
                footnotes::render_section(notes.clone(), footnotes, true, |blocks| {
                    self.canvas_markdown_children(
                        &blocks, source_id, library, layout, footnotes, cx,
                    )
                    .into_iter()
                    .map(IntoElement::into_any_element)
                    .collect()
                })
            }
            Block::Rule => div().border_t(scale(1.)).border_color(rgb(inks.line)),
        }
    }
}

fn plain_text(parts: &[Inline]) -> Option<&str> {
    match parts {
        [Inline::Text(text)] => Some(text),
        [] => Some(""),
        _ => None,
    }
}
