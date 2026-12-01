use castle_runtime::AppSnapshot;
use gpui::{AnyElement, Context, Div, FontWeight, Stateful, div, prelude::*, px, rgb};
use std::{collections::HashMap, rc::Rc};

use super::CastleApp;
use crate::{
    theme::*,
    ui::{
        markdown::{self, Block},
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

impl CastleApp {
    pub(super) fn render_canvas_markdown(
        &self,
        blocks: Rc<[Block]>,
        source_id: &str,
        library: &AppSnapshot,
        card_inner_width: f64,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let zoom = self.canvas.zoom();
        let scale = |size| px((size * zoom) as f32);
        let content_width = scale((card_inner_width - 32.).max(0.));
        let footnotes =
            matches!(blocks.last(), Some(Block::Footnotes(_))).then(FootnoteNavigation::default);
        let content = div()
            .id("canvas-card-markdown")
            .min_h_0()
            .min_w_0()
            .flex_1()
            .overflow_y_scroll()
            .px(scale(16.))
            .pt(scale(if source_id.is_empty() { 14. } else { 8. }))
            .pb(scale(14.))
            .flex()
            .flex_col()
            .gap(scale(6.))
            .text_size(super::viewport::zoomed_font_size(12., zoom))
            .line_height(scale(18.));
        // Long notes can extend many screens below a card. Keep footnote
        // navigation on the scroll container that owns its anchor locations.
        if blocks.len() >= 12 && footnotes.is_none() {
            let state = window.use_keyed_state("canvas-block-list", cx, |_, _| {
                gpui::ListState::new(blocks.len(), gpui::ListAlignment::Top, px(0.))
            });
            let state = state.read(cx).clone();
            if state.item_count() != blocks.len() {
                state.reset(blocks.len());
            }
            let source_id = source_id.to_owned();
            let render = cx.processor(move |this, index: usize, _, cx| {
                let Some(library) = this.library_state.snapshot() else {
                    return div().into_any_element();
                };
                let block = this
                    .render_canvas_markdown_block(
                        &blocks[index],
                        &source_id,
                        library,
                        zoom,
                        None,
                        cx,
                    )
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
        let content = content.children(self.canvas_markdown_children(
            &blocks,
            source_id,
            library,
            zoom,
            footnotes.as_ref(),
            cx,
        ));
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

    fn canvas_markdown_children(
        &self,
        blocks: &[Block],
        source_id: &str,
        library: &AppSnapshot,
        zoom: f64,
        footnotes: Option<&FootnoteNavigation>,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        blocks
            .iter()
            .enumerate()
            .map(|(index, block)| {
                self.render_canvas_markdown_block(block, source_id, library, zoom, footnotes, cx)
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
        zoom: f64,
        footnotes: Option<&FootnoteNavigation>,
        cx: &mut Context<Self>,
    ) -> Div {
        let scale = |size| px((size * zoom) as f32);
        match block {
            Block::Heading { level, parts, .. } => div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(super::viewport::zoomed_font_size(
                    match level {
                        1 => 17.,
                        2 => 15.,
                        _ => 13.,
                    },
                    zoom,
                ))
                .text_color(rgb(TEXT))
                .child(
                    self.canvas_inline_row(parts.clone(), source_id, footnotes, cx)
                        .text_color(rgb(TEXT)),
                ),
            Block::Paragraph(parts) => {
                self.canvas_inline_row(parts.clone(), source_id, footnotes, cx)
            }
            Block::Quote(blocks) => div()
                .pl(scale(7.))
                .border_l(scale(2.))
                .border_color(rgb(ACCENT))
                .children(
                    self.canvas_markdown_children(blocks, source_id, library, zoom, footnotes, cx),
                ),
            Block::List { start, items } => {
                div()
                    .flex()
                    .flex_col()
                    .pl(scale(8.))
                    .children(items.iter().enumerate().map(|(index, item)| {
                        div()
                            .id(("canvas-markdown-list-item", index))
                            .flex()
                            .items_start()
                            .gap(scale(5.))
                            .child(div().flex_none().child(super::CanvasText::new(
                                markdown::list_marker_label(*start, index, item.checked),
                                zoom,
                            )))
                            .child(div().min_w_0().flex_1().flex().flex_col().children(
                                self.canvas_markdown_children(
                                    &item.blocks,
                                    source_id,
                                    library,
                                    zoom,
                                    footnotes,
                                    cx,
                                ),
                            ))
                    }))
            }
            Block::Code { code, .. } => div()
                .p(scale(6.))
                .bg(rgb(NAV))
                .font_family("SFMono-Regular")
                .child(super::CanvasText::new(code.clone(), zoom)),
            Block::Table {
                alignments,
                headers,
                rows,
            } => div().children(std::iter::once(headers).chain(rows).enumerate().map(
                |(row, cells)| {
                    div()
                        .id(("canvas-markdown-table-row", row))
                        .flex()
                        .border_b(scale(1.))
                        .border_color(rgb(LINE))
                        .children(cells.iter().enumerate().map(|(column, cell)| {
                            div()
                                .id(("canvas-markdown-table-cell", column))
                                .min_w_0()
                                .flex_1()
                                .p(scale(4.))
                                .when(row == 0, |cell| cell.font_weight(FontWeight::SEMIBOLD))
                                .child(alignments[column].layout_cell(self.canvas_inline_row(
                                    cell.clone(),
                                    source_id,
                                    footnotes,
                                    cx,
                                )))
                        }))
                },
            )),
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
                    div().text_color(rgb(MUTED)).child(if alt.is_empty() {
                        source.clone()
                    } else {
                        alt.clone()
                    })
                }
            }
            Block::Footnotes(notes) => {
                footnotes::render_section(notes.clone(), footnotes, true, |blocks| {
                    self.canvas_markdown_children(&blocks, source_id, library, zoom, footnotes, cx)
                        .into_iter()
                        .map(IntoElement::into_any_element)
                        .collect()
                })
            }
            Block::Rule => div().border_t(scale(1.)).border_color(rgb(LINE)),
        }
    }
}
