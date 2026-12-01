use castle_runtime::AppSnapshot;
use gpui::{AnyElement, Context, Div, FontWeight, Stateful, div, prelude::*, px, rgb};

use super::CastleApp;
use crate::{
    theme::*,
    ui::{
        markdown::{self, Block},
        notes::{
            footnotes::{self, FootnoteNavigation, FootnoteScroll},
            local_markdown_image,
        },
    },
};

impl CastleApp {
    pub(super) fn render_canvas_markdown(
        &self,
        text: &str,
        source_id: &str,
        library: &AppSnapshot,
        zoom: f64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scale = |size| px((size * zoom) as f32);
        let font = |size: f64| px((size * zoom).clamp(7., 34.) as f32);
        let blocks = markdown::parse(text);
        let footnotes =
            matches!(blocks.last(), Some(Block::Footnotes(_))).then(FootnoteNavigation::default);
        let content = div()
            .id("canvas-card-markdown")
            .min_h_0()
            .min_w_0()
            .flex_1()
            .overflow_y_scroll()
            .p(scale(12.))
            .flex()
            .flex_col()
            .gap(scale(6.))
            .text_size(font(12.))
            .line_height(font(18.))
            .children(self.canvas_markdown_children(
                blocks,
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
        blocks: Vec<Block>,
        source_id: &str,
        library: &AppSnapshot,
        zoom: f64,
        footnotes: Option<&FootnoteNavigation>,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        blocks
            .into_iter()
            .enumerate()
            .map(|(index, block)| {
                div()
                    .id(("canvas-markdown-block", index))
                    .flex_none()
                    .child(self.render_canvas_markdown_block(
                        block, source_id, library, zoom, footnotes, cx,
                    ))
            })
            .collect()
    }

    fn render_canvas_markdown_block(
        &self,
        block: Block,
        source_id: &str,
        library: &AppSnapshot,
        zoom: f64,
        footnotes: Option<&FootnoteNavigation>,
        cx: &mut Context<Self>,
    ) -> Div {
        let scale = |size| px((size * zoom) as f32);
        let font = |size: f64| px((size * zoom).clamp(7., 34.) as f32);
        match block {
            Block::Heading { level, parts, .. } => div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(font(match level {
                    1 => 17.,
                    2 => 15.,
                    _ => 13.,
                }))
                .text_color(rgb(TEXT))
                .child(
                    self.canvas_inline_row(parts, source_id, footnotes, cx)
                        .text_color(rgb(TEXT)),
                ),
            Block::Paragraph(parts) => self.canvas_inline_row(parts, source_id, footnotes, cx),
            Block::Quote(blocks) => div()
                .pl(scale(7.))
                .border_l_2()
                .border_color(rgb(ACCENT))
                .children(
                    self.canvas_markdown_children(blocks, source_id, library, zoom, footnotes, cx),
                ),
            Block::List { start, items } => {
                div()
                    .flex()
                    .flex_col()
                    .pl(scale(8.))
                    .children(items.into_iter().enumerate().map(|(index, item)| {
                        div()
                            .id(("canvas-markdown-list-item", index))
                            .flex()
                            .items_start()
                            .gap(scale(5.))
                            .child(div().flex_none().child(markdown::list_marker_label(
                                start,
                                index,
                                item.checked,
                            )))
                            .child(div().min_w_0().flex_1().flex().flex_col().children(
                                self.canvas_markdown_children(
                                    item.blocks,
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
                .child(code),
            Block::Table { headers, rows } => {
                div().children(std::iter::once(headers).chain(rows).enumerate().map(
                    |(row, cells)| {
                        div()
                            .id(("canvas-markdown-table-row", row))
                            .flex()
                            .border_b_1()
                            .border_color(rgb(LINE))
                            .children(cells.into_iter().enumerate().map(|(column, cell)| {
                                div()
                                    .id(("canvas-markdown-table-cell", column))
                                    .min_w_0()
                                    .flex_1()
                                    .p(scale(4.))
                                    .when(row == 0, |cell| cell.font_weight(FontWeight::SEMIBOLD))
                                    .child(self.canvas_inline_row(cell, source_id, footnotes, cx))
                            }))
                    },
                ))
            }
            Block::Image { alt, source } => {
                if let Some(image) =
                    self.render_markdown_web_image(&source, &alt, Some(scale(300.)), cx)
                {
                    return image;
                }
                let asset = library.asset_path(&source).or_else(|| {
                    let path = source.strip_prefix("./").unwrap_or(&source);
                    if source.starts_with('/') || source.contains("://") {
                        return None;
                    }
                    if let Some(note) = library.note_by_id(source_id) {
                        let relative = markdown::relative_source(&note.source_file, path);
                        library.asset_path(&format!("/{relative}"))
                    } else {
                        library.asset_path(&format!("/{path}"))
                    }
                });
                if let Some(path) = asset {
                    div()
                        .on_mouse_down(gpui::MouseButton::Left, cx.listener(Self::pan_canvas_image))
                        .child(local_markdown_image(path).max_h(scale(300.)))
                } else {
                    div()
                        .text_color(rgb(MUTED))
                        .child(if alt.is_empty() { source } else { alt })
                }
            }
            Block::Footnotes(notes) => {
                footnotes::render_section(notes, footnotes, true, |blocks| {
                    self.canvas_markdown_children(blocks, source_id, library, zoom, footnotes, cx)
                        .into_iter()
                        .map(IntoElement::into_any_element)
                        .collect()
                })
            }
            Block::Rule => div().border_t_1().border_color(rgb(LINE)),
        }
    }
}
