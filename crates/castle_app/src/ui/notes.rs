pub(super) mod footnotes;

use std::{path::PathBuf, time::Duration};

use castle_runtime::{AppSnapshot, CatalogNote, NoteContent, github_slug};
use gpui::{
    Anchor, AnyElement, App, Context, Div, FocusHandle, FontWeight, Pixels, ScrollAnchor,
    ScrollHandle, SharedString, Stateful, Task, Window, anchored, canvas, deferred, div, fill,
    point, prelude::*, px, rgb,
};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

use self::footnotes::FootnoteNavigation;
use super::{
    CastleApp,
    canvas::CanvasText,
    markdown::{self, Block, Inline, LinkPosition, ListItem, TableAlignment},
    markdown_help,
    media::{NoteAssetKind, markdown_image::local_markdown_image, web_url},
    playback::{NATIVE_PLAYBACK_AVAILABLE, PlaybackOwner},
};
use crate::{route::Route, theme::*};

impl TableAlignment {
    pub(super) fn layout_cell(self, content: gpui::Div) -> gpui::Div {
        match self {
            Self::Default | Self::Left => content,
            Self::Center => div().flex().justify_center().text_center().child(content),
            Self::Right => div().flex().justify_end().text_right().child(content),
        }
    }
}

/// The narrowest page that fits the outline beside a note.
const OUTLINE_MIN_WIDTH: f32 = 760.;

pub(super) const LIST_MARGIN: f32 = 12.;
pub(super) const LIST_ITEM_GAP: f32 = 4.;
pub(super) const BULLET_INDENT: f32 = 16.;

/// Center the bullet in the first part of the hanging indent.
pub(super) fn bullet_column(indent: Pixels) -> Div {
    div()
        .flex_none()
        .w(indent)
        .pr(indent * 0.25)
        .text_center()
        .text_color(rgb(MUTED))
}

pub(super) fn horizontal_rule() -> Div {
    div()
        .debug_selector(|| "note-horizontal-rule".into())
        .w_full()
        .h(px(1.))
        .bg(rgb(MUTED).opacity(0.4))
}

struct MentionTarget<'a> {
    position: LinkPosition,
    scroll: &'a ScrollHandle,
}

struct ReaderLayout<'a> {
    heading: Option<ScrollAnchor>,
    inline: InlineNavigation<'a>,
    after_list: bool,
}

#[derive(Clone, Copy, Default)]
struct InlineNavigation<'a> {
    mention: Option<&'a MentionTarget<'a>>,
    footnotes: Option<&'a FootnoteNavigation>,
    highlight: Option<(LinkPosition, gpui::Rgba)>,
}

impl CastleApp {
    pub(super) fn render_note(
        &self,
        library: &AppSnapshot,
        note_id: &str,
        heading: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(editor) = self.render_editor(note_id, cx) {
            return editor;
        }
        let Some(note) = reader_note(library, note_id) else {
            return self
                .render_deleted_note(note_id, cx)
                .unwrap_or_else(|| div().p_8().child("Note not found").into_any_element());
        };
        let content = if note.content_path == markdown_help::CONTENT_PATH {
            Some(&markdown_help::DOCUMENT.1)
        } else {
            library.note_content(note_id)
        };
        let Some(content) = content else {
            return div()
                .p_8()
                .child("Note content is unavailable")
                .into_any_element();
        };
        let outline =
            self.library_state.preferences().table_of_contents && !content.headings.is_empty();
        let has_aside = outline || !content.backlinks.is_empty();
        let beside =
            !self.on_phone() && window.viewport_size().width >= px(760. + self.sidebar_width());
        if let Some(editor) = self.render_open_note(library, note, heading, beside, cx) {
            if !beside || !has_aside {
                return editor;
            }
            let aside = div()
                .id("editor-outline")
                .debug_selector(|| "note-outline".into())
                .h_full()
                .overflow_y_scroll()
                .flex_none()
                .w(px(280.))
                .mr_8();
            let items = self.outline_items(
                div().mt_12().p_5().border_l_1().border_color(rgb(LINE)),
                library,
                note_id,
                content,
                outline,
                cx,
            );
            return div()
                .w_full()
                .h_full()
                .min_w_0()
                .flex_1()
                .flex()
                .justify_center()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .max_w(px(1120.))
                        .flex()
                        .child(div().flex_1().min_w_0().child(editor))
                        .child(aside.child(items)),
                )
                .into_any_element();
        }

        let mut article = div()
            .id("note-article")
            .when(
                note.content_path != markdown_help::CONTENT_PATH,
                |article| {
                    self.library_context_target(article, Route::Note(note.id.clone()), false, cx)
                },
            )
            .min_w_0()
            .max_w(px(780.0))
            .flex_1()
            .px(self.metrics().reader_inset_x)
            .py(self.metrics().reader_inset_y)
            .child(self.note_header(note))
            .children(self.render_note_playback(note_id, None, cx))
            .when_some(self.note_media_error.as_ref(), |article, error| {
                article.child(
                    div()
                        .mt_4()
                        .text_sm()
                        .text_color(rgb(DANGER))
                        .child(error.clone()),
                )
            });
        let headings = content
            .headings
            .iter()
            .map(|heading| (heading.line, &heading.id))
            .collect::<std::collections::HashMap<_, _>>();
        let mention = heading
            .and_then(LinkPosition::from_anchor)
            .map(|position| MentionTarget {
                position,
                scroll: &self.note_scroll,
            });
        let mut requested_heading = heading.filter(|_| mention.is_none());
        // The scroll request lasts one frame. Keep just the destination
        // around for the tint, without asking the reader to scroll again.
        let destination = window.use_keyed_state(
            SharedString::from(format!("reader-destination-{note_id}")),
            cx,
            |_, _| None::<(String, std::time::Instant)>,
        );
        if let Some(anchor) = heading {
            destination.update(cx, |last, cx| {
                *last = Some((anchor.to_owned(), cx.background_executor().now()));
            });
        }
        let tint = destination.read(cx).as_ref().and_then(|(anchor, start)| {
            super::motion::destination_tint(*start, window, cx).map(|color| (anchor.clone(), color))
        });
        let blocks = markdown::parse(&content.content);
        let footnotes = matches!(blocks.last(), Some(Block::Footnotes(_)))
            .then(|| FootnoteNavigation::for_scroll(self.note_scroll.clone()));
        let inline = InlineNavigation {
            mention: mention.as_ref(),
            footnotes: footnotes.as_ref(),
            highlight: tint.as_ref().and_then(|(anchor, color)| {
                LinkPosition::from_anchor(anchor).map(|position| (position, *color))
            }),
        };
        let mut after_list = false;
        for (index, mut block) in blocks.into_iter().enumerate() {
            let mut anchor = None;
            let mut background = None;
            if let Block::Heading { line, id, .. } = &mut block {
                if let Some(compiled_id) = headings.get(line) {
                    id.clone_from(compiled_id);
                }
                if let Some((target, color)) = &tint
                    && target == id
                {
                    background = Some(*color);
                }
                if requested_heading == Some(id.as_str()) {
                    let target = ScrollAnchor::for_handle(self.note_scroll.clone());
                    target.scroll_to(window, cx);
                    window.request_animation_frame();
                    anchor = Some(target);
                    requested_heading = None;
                }
            }
            let is_list = matches!(block, Block::List { .. });
            article = article.child(
                div()
                    .id(("markdown-block", index))
                    .when_some(background, |row, color| row.bg(color).rounded_sm())
                    .child(self.render_reader_block(
                        block,
                        index,
                        ReaderLayout {
                            heading: anchor,
                            inline,
                            after_list,
                        },
                        note_id,
                        library,
                        cx,
                    )),
            );
            after_list = is_list;
        }

        // Without room beside the note, its connections go below it. The phone
        // shows neither.
        let outline_beside =
            has_aside && !self.on_phone() && self.page_width(window) >= OUTLINE_MIN_WIDTH;
        let outline_below = !self.on_phone() && !outline_beside && !content.backlinks.is_empty();
        let reader = div()
            .id(SharedString::from(format!("note-reader-{note_id}")))
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&self.note_scroll)
            .bg(rgb(CANVAS))
            .pb(self.scroll_clearance())
            .child(
                div()
                    .max_w(px(if outline_beside { 1120. } else { 780. }))
                    .mx_auto()
                    .flex()
                    .map(|layout| {
                        if outline_below {
                            layout.flex_col()
                        } else {
                            layout.items_start()
                        }
                    })
                    .child(article)
                    .when(outline_beside || outline_below, |layout| {
                        layout.child(self.note_outline(
                            library,
                            note_id,
                            content,
                            outline_beside,
                            cx,
                        ))
                    }),
            );
        let scroll = self.note_scroll.clone();
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(reader)
            .when(
                self.library_state.preferences().reading_progress,
                |layout| {
                    layout.child(
                        canvas(
                            |_, _, _| {},
                            move |mut bounds, (), window, _| {
                                if let Some(progress) = reading_progress(
                                    (-scroll.offset().y).into(),
                                    scroll.max_offset().y.into(),
                                ) {
                                    bounds.size.width *= progress;
                                    window.paint_quad(fill(bounds, rgb(ACCENT)));
                                }
                            },
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .h(px(2.)),
                    )
                },
            )
            .into_any_element()
    }

    pub(super) fn note_header(&self, note: &CatalogNote) -> impl IntoElement {
        div().pb_7().border_b_1().border_color(rgb(LINE)).child(
            div()
                .text_size(self.metrics().note_title_size)
                .line_height(self.metrics().note_title_line_height)
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(TEXT))
                .child(note.title.clone()),
        )
    }

    pub(super) fn render_markdown_block(
        &self,
        block: Block,
        index: usize,
        heading: Option<ScrollAnchor>,
        source_id: &str,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_reader_block(
            block,
            index,
            ReaderLayout {
                heading,
                inline: InlineNavigation::default(),
                after_list: false,
            },
            source_id,
            library,
            cx,
        )
    }

    fn render_reader_block(
        &self,
        block: Block,
        index: usize,
        layout: ReaderLayout<'_>,
        source_id: &str,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match block {
            Block::Heading {
                level, id, parts, ..
            } => div()
                .id(SharedString::from(format!("heading-{id}-{index}")))
                .anchor_scroll(layout.heading)
                .mt(px(if level == 1 { 38.0 } else { 28.0 }))
                .mb_3()
                .text_size(px(match level {
                    1 => 32.0,
                    2 => 26.0,
                    3 => 21.0,
                    _ => 17.0,
                }))
                .line_height(px(match level {
                    1 => 38.0,
                    2 => 32.0,
                    _ => 26.0,
                }))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(TEXT))
                .child(
                    self.inline_row(parts, source_id, layout.inline, cx)
                        .text_color(rgb(TEXT)),
                )
                .into_any_element(),
            Block::Paragraph(parts) => self
                .inline_row(parts, source_id, layout.inline, cx)
                .mt(px(if layout.after_list { LIST_MARGIN } else { 20. }))
                .text_base()
                .line_height(px(28.0))
                .into_any_element(),
            Block::Quote(blocks) => div()
                .mt_6()
                .pl_5()
                .py_2()
                .border_l_2()
                .border_color(rgb(ACCENT))
                .text_color(rgb(TEXT_SECONDARY))
                .children(self.render_markdown_children(
                    blocks,
                    source_id,
                    library,
                    layout.inline,
                    cx,
                ))
                .into_any_element(),
            Block::List { start, items } => self
                .render_markdown_list(items, start, source_id, library, layout.inline, cx)
                .mt(px(LIST_MARGIN))
                .into_any_element(),
            Block::Code { language, code } => div()
                .mt_6()
                .border_1()
                .border_color(rgb(LINE))
                .bg(rgb(PANEL))
                .when(!language.is_empty(), |block| {
                    block.child(
                        div()
                            .px_4()
                            .py_2()
                            .border_b_1()
                            .border_color(rgb(LINE))
                            .text_size(px(9.0))
                            .text_color(rgb(MUTED))
                            .child(language.to_uppercase()),
                    )
                })
                .child(
                    div()
                        .p_5()
                        .font_family(CODE_FONT)
                        .text_sm()
                        .line_height(px(22.0))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(code),
                )
                .into_any_element(),
            Block::Table {
                alignments,
                headers,
                rows,
            } => {
                let mut table = div()
                    .mt_6()
                    .border_t_1()
                    .border_l_1()
                    .border_color(rgb(LINE));
                for (index, row) in std::iter::once(headers).chain(rows).enumerate() {
                    table = table.child(self.table_row(
                        row,
                        &alignments,
                        index,
                        source_id,
                        layout.inline,
                        cx,
                    ));
                }
                table.into_any_element()
            }
            Block::Image { alt, source } => {
                self.render_note_asset(library, source_id, &source, &alt, cx)
            }
            Block::Footnotes(notes) => {
                footnotes::render_section(notes, layout.inline.footnotes, false, |blocks| {
                    self.render_markdown_children(blocks, source_id, library, layout.inline, cx)
                })
                .into_any_element()
            }
            Block::Rule => horizontal_rule().mt_5().into_any_element(),
        }
    }

    /// A file that a note shows, alone in its paragraph or within a line.
    pub(super) fn note_asset(
        &self,
        note_id: &str,
        source: &str,
        alt: &str,
        is_alone: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match self.library_state.snapshot() {
            Some(library) if is_alone => self.render_note_asset(library, note_id, source, alt, cx),
            _ => self.inline_image(note_id, source, alt.to_owned(), None, cx),
        }
    }

    fn render_note_asset(
        &self,
        library: &AppSnapshot,
        source_id: &str,
        source: &str,
        alt: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let route = library
            .note_by_id(source_id)
            .and_then(|note| asset_route(&note.source_file, source))
            .or_else(|| asset_route("", source));
        if let Some(route) = &route
            && let Some(player) = self.render_note_playback(source_id, Some(route), cx)
        {
            return player;
        }
        let asset = route.as_deref().and_then(|route| library.asset_path(route));
        let kind = route.as_deref().and_then(asset_kind);
        let caption = if alt.is_empty() {
            source.to_owned()
        } else {
            alt.to_owned()
        };
        if let Some(image) = self.render_markdown_web_image(source, alt, None, cx) {
            return div().mt_7().child(image).into_any_element();
        }
        match (asset, kind) {
            (Some(path), Some(NoteAssetKind::Image)) => div()
                .mt_7()
                .child(local_markdown_image(path, None, None))
                .when(!alt.is_empty(), |image| {
                    image.child(div().mt_2().text_xs().text_color(rgb(MUTED)).child(caption))
                })
                .into_any_element(),
            (Some(_), Some(kind)) => {
                let route = route.unwrap_or_default();
                let action = if NATIVE_PLAYBACK_AVAILABLE {
                    match kind {
                        NoteAssetKind::Audio => "Play audio",
                        NoteAssetKind::Video => "Play video",
                        _ => kind.open_label(),
                    }
                } else {
                    kind.open_label()
                };
                div()
                    .id(SharedString::from(format!("note-media-{source}")))
                    .tab_index(0)
                    .cursor_pointer()
                    .mt_5()
                    .p_3()
                    .border_1()
                    .border_color(rgb(LINE))
                    .text_color(rgb(ACCENT_HOVER))
                    .hover(|style| style.bg(rgb(ACTIVE)))
                    .child(format!("{action} · {caption}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_note_attachment(&route, &caption, true, cx);
                    }))
                    .into_any_element()
            }
            _ if web_url(source).is_some() => {
                let url = source.to_owned();
                div()
                    .id(SharedString::from(format!("note-remote-media-{source}")))
                    .tab_index(0)
                    .cursor_pointer()
                    .mt_5()
                    .p_3()
                    .text_color(rgb(ACCENT_HOVER))
                    .child(format!("Open source · {caption}"))
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url)))
                    .into_any_element()
            }
            _ => div()
                .mt_5()
                .p_4()
                .border_1()
                .border_color(rgb(LINE))
                .text_sm()
                .text_color(rgb(MUTED))
                .child(format!("Missing asset · {caption}"))
                .into_any_element(),
        }
    }

    pub(super) fn note_attachment_url(&self, path: &std::path::Path) -> Option<url::Url> {
        self.library_state.snapshot().and_then(|library| {
            if let Some(base) = &library.media_base
                && castle_runtime::media_mime(path.to_str()?).is_some()
            {
                let relative = path.strip_prefix(library.library_root()).ok()?;
                let mut url = url::Url::parse(base).ok()?;
                url.path_segments_mut()
                    .ok()?
                    .pop_if_empty()
                    .extend(relative.iter().map(|part| part.to_string_lossy()));
                Some(url)
            } else {
                url::Url::from_file_path(path).ok()
            }
        })
    }

    fn open_note_attachment(
        &mut self,
        route: &str,
        label: &str,
        inline: bool,
        cx: &mut Context<Self>,
    ) {
        let path = self
            .library_state
            .snapshot()
            .and_then(|library| library.asset_path(route));
        self.note_media_error = if let Some(path) = path {
            let kind = asset_kind(route);
            let video = kind == Some(NoteAssetKind::Video);
            let url = self.note_attachment_url(&path);
            let played = matches!(kind, Some(NoteAssetKind::Video | NoteAssetKind::Audio))
                && matches!(&self.route, Route::Note(_))
                && url.as_ref().is_some_and(|url| {
                    let Route::Note(note) = &self.route else {
                        return false;
                    };
                    self.start_playback(
                        PlaybackOwner::Note {
                            note: note.clone(),
                            asset: route.to_owned(),
                            inline,
                        },
                        url,
                        video,
                        cx,
                    )
                });
            if !played {
                if let Some(url) = url.filter(|u| u.scheme() == "http") {
                    cx.open_url(url.as_str());
                } else {
                    cx.open_with_system(&path);
                }
            } else if !inline {
                self.note_scroll.set_offset(gpui::point(px(0.), px(0.)));
            }
            None
        } else {
            Some(format!("Missing asset · {label}"))
        };
        cx.notify();
    }

    fn render_markdown_list(
        &self,
        items: Vec<ListItem>,
        start: Option<usize>,
        source_id: &str,
        library: &AppSnapshot,
        inline: InlineNavigation<'_>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut list = div().flex().flex_col().gap(px(LIST_ITEM_GAP));
        for (item_index, item) in items.into_iter().enumerate() {
            let marker = if start.is_none() && item.checked.is_none() {
                bullet_column(px(BULLET_INDENT))
            } else {
                div()
                    .w(px(22.))
                    .mr_3()
                    .flex_none()
                    .text_color(rgb(ACCENT_HOVER))
            };
            list = list.child(
                div()
                    .id(("list-item", item_index))
                    .flex()
                    .items_start()
                    .text_base()
                    .line_height(px(26.0))
                    .child(marker.child(markdown::list_marker_label(
                        start,
                        item_index,
                        item.checked,
                    )))
                    .child(div().min_w_0().flex_1().flex().flex_col().gap_1().children(
                        self.render_markdown_children(item.blocks, source_id, library, inline, cx),
                    )),
            );
        }
        list
    }

    /// Descriptions in record details use the same reader as other embedded notes.
    pub(super) fn render_description(
        &self,
        description: &str,
        note_id: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let body = div()
            .text_sm()
            .line_height(px(20.))
            .flex()
            .flex_col()
            .gap_1();
        let Some(library) = self.library_state.snapshot() else {
            return body.child(description.to_owned());
        };
        body.children(self.render_markdown_children(
            markdown::parse(description),
            note_id,
            library,
            InlineNavigation::default(),
            cx,
        ))
    }

    fn render_markdown_children(
        &self,
        blocks: Vec<Block>,
        source_id: &str,
        library: &AppSnapshot,
        inline: InlineNavigation<'_>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        blocks
            .into_iter()
            .enumerate()
            .map(|(index, block)| {
                let child = match block {
                    Block::Paragraph(parts) => self
                        .inline_row(parts, source_id, inline, cx)
                        .into_any_element(),
                    Block::List { start, items } => self
                        .render_markdown_list(items, start, source_id, library, inline, cx)
                        .into_any_element(),
                    other => self.render_reader_block(
                        other,
                        index,
                        ReaderLayout {
                            heading: None,
                            inline,
                            after_list: false,
                        },
                        source_id,
                        library,
                        cx,
                    ),
                };
                div()
                    .id(("markdown-child", index))
                    .child(child)
                    .into_any_element()
            })
            .collect()
    }

    fn table_row(
        &self,
        cells: Vec<Vec<Inline>>,
        alignments: &[TableAlignment],
        index: usize,
        source_id: &str,
        inline: InlineNavigation<'_>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut row = div().id(("reader-table-row", index)).flex();
        for (column, cell) in cells.into_iter().enumerate() {
            row = row.child(
                div()
                    .id(("reader-table-cell", column))
                    .min_w(px(120.0))
                    .flex_1()
                    .p_3()
                    .border_r_1()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(if index == 0 { PANEL } else { CANVAS }))
                    .when(index == 0, |cell| cell.font_weight(FontWeight::BOLD))
                    .child(
                        alignments[column]
                            .layout_cell(self.inline_row(cell, source_id, inline, cx)),
                    ),
            );
        }
        row
    }

    fn inline_row(
        &self,
        parts: Vec<Inline>,
        source_id: &str,
        inline: InlineNavigation<'_>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        self.render_inline_row(parts, source_id, None, inline, cx)
            .text_color(rgb(TEXT_SECONDARY))
    }

    pub(super) fn canvas_inline_row(
        &self,
        parts: Vec<Inline>,
        source_id: &str,
        footnotes: Option<&FootnoteNavigation>,
        zoom: f64,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        self.render_inline_row(
            parts,
            source_id,
            Some(zoom),
            InlineNavigation {
                mention: None,
                footnotes,
                highlight: None,
            },
            cx,
        )
        .text_color(rgb(TEXT_SECONDARY))
    }

    fn render_inline_row(
        &self,
        parts: Vec<Inline>,
        source_id: &str,
        canvas_zoom: Option<f64>,
        inline: InlineNavigation<'_>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let inside_canvas = canvas_zoom.is_some();
        let zoom = canvas_zoom.unwrap_or(1.);
        if inside_canvas && let [Inline::Text(text)] = parts.as_slice() {
            return div()
                .min_w_0()
                .max_w_full()
                .whitespace_normal()
                .child(CanvasText::new(text.clone(), zoom));
        }
        let has_math = parts.iter().any(|part| matches!(part, Inline::Math { .. }));
        let alone = parts.len() == 1;
        let line = || {
            div()
                .min_w_0()
                .flex()
                .flex_wrap()
                .when(has_math, |row| row.items_center())
        };
        let mut lines = Vec::new();
        let mut row = line();
        for (index, part) in parts.into_iter().enumerate() {
            row = match part {
                Inline::Text(text) if inside_canvas => row.child(
                    div()
                        .min_w_0()
                        .max_w_full()
                        .whitespace_normal()
                        .child(CanvasText::new(text, zoom)),
                ),
                Inline::Text(text) => {
                    row.child(div().min_w_0().max_w_full().whitespace_normal().child(text))
                }
                Inline::Strong(parts) => row.child(
                    div()
                        .id(("strong", index))
                        .min_w_0()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(TEXT))
                        .child(self.render_inline_row(parts, source_id, canvas_zoom, inline, cx)),
                ),
                Inline::Emphasis(parts) => {
                    row.child(
                        div().id(("emphasis", index)).min_w_0().italic().child(
                            self.render_inline_row(parts, source_id, canvas_zoom, inline, cx),
                        ),
                    )
                }
                Inline::Strike(parts) => {
                    row.child(
                        div().id(("strike", index)).min_w_0().line_through().child(
                            self.render_inline_row(parts, source_id, canvas_zoom, inline, cx),
                        ),
                    )
                }
                Inline::Break => {
                    lines.push(row);
                    line()
                }
                Inline::FootnoteReference { number, occurrence } => {
                    row.child(footnotes::render_reference(
                        number,
                        occurrence,
                        inline.footnotes,
                        inside_canvas,
                    ))
                }
                Inline::Math { latex, display } => row.child(
                    div()
                        .id(("math", index))
                        .role(gpui::Role::Math)
                        .aria_label(latex.clone())
                        .max_w_full()
                        .when(display && alone, |el| el.w_full().flex().justify_center())
                        .child(markdown::math::Formula {
                            latex: latex.into(),
                            display,
                        }),
                ),
                Inline::Code(text) => row.child(
                    div()
                        .mx_1()
                        .px_1()
                        .bg(rgb(PANEL))
                        .font_family(CODE_FONT)
                        .text_sm()
                        .text_color(rgb(TEXT))
                        .child(if inside_canvas {
                            CanvasText::new(text, zoom).into_any_element()
                        } else {
                            text.into_any_element()
                        }),
                ),
                Inline::Image { alt, source } => row.child(
                    div()
                        .id(("inline-image", index))
                        .min_w_0()
                        .max_w_full()
                        .child(self.inline_image(source_id, &source, alt, canvas_zoom, cx)),
                ),
                Inline::InternalLink {
                    label,
                    note_id,
                    heading,
                } => {
                    let preview = self
                        .library_state
                        .snapshot()
                        .and_then(|library| reader_note(library, &note_id));
                    let id = format!("internal-link-{index}-{note_id}");
                    let link = markdown_link(id.clone(), inside_canvas)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if inside_canvas {
                                cx.stop_propagation();
                            }
                            this.follow_reader_route(
                                Route::Note(note_id.clone()),
                                heading.clone(),
                                window,
                                cx,
                            )
                        }))
                        .child(if inside_canvas {
                            CanvasText::new(label, zoom).into_any_element()
                        } else {
                            label.into_any_element()
                        });
                    row.child(note_link_element(id, link, preview, None))
                }
                Inline::Link {
                    label,
                    target,
                    position,
                } => {
                    let preview = self.library_state.snapshot().and_then(|library| {
                        if target.starts_with('#') {
                            return None;
                        }
                        match resolve_reader_link(library, source_id, &target) {
                            ReaderLink::Route(Route::Note(id), _) => reader_note(library, &id),
                            _ => None,
                        }
                    });
                    let id = format!("reader-link-{index}-{target}");
                    let jump = inline
                        .mention
                        .filter(|mention| position == Some(mention.position))
                        .map(|mention| mention.scroll.clone());
                    let label = self.render_inline_row(
                        label,
                        source_id,
                        canvas_zoom,
                        InlineNavigation::default(),
                        cx,
                    );
                    let source_id = source_id.to_owned();
                    let link = markdown_link(id.clone(), inside_canvas)
                        .when_some(
                            inline
                                .highlight
                                .filter(|(target, _)| Some(*target) == position),
                            |link, (_, color)| link.bg(color).rounded_sm(),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if inside_canvas {
                                cx.stop_propagation();
                            }
                            this.follow_reader_link(&source_id, &target, window, cx)
                        }))
                        .child(label);
                    row.child(note_link_element(id, link, preview, jump))
                }
            };
        }
        if lines.is_empty() {
            row
        } else {
            lines.push(row);
            div().min_w_0().flex().flex_col().children(
                lines
                    .into_iter()
                    .enumerate()
                    .map(|(index, line)| div().id(("inline-line", index)).child(line)),
            )
        }
    }

    fn inline_image(
        &self,
        source_id: &str,
        source: &str,
        alt: String,
        canvas_zoom: Option<f64>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let max_height = canvas_zoom.map(|zoom| px((300. * zoom) as f32));
        if let Some(image) = self.render_markdown_web_image(source, &alt, max_height, cx) {
            return image.into_any_element();
        }
        let local = self
            .library_state
            .snapshot()
            .and_then(|library| inline_image_path(library, source_id, source));
        let caption = if alt.is_empty() {
            source.to_owned()
        } else {
            alt
        };
        let fallback = move || {
            div()
                .text_color(rgb(MUTED))
                .child(caption.clone())
                .into_any_element()
        };
        if let Some(path) = local {
            local_markdown_image(path, max_height, Some(Box::new(fallback))).into_any_element()
        } else {
            fallback()
        }
    }

    pub(super) fn follow_reader_route(
        &mut self,
        route: Route,
        heading: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed_route = self.route != route;
        if self.navigate_with_history(super::Navigation::push(route, heading), cx) && changed_route
        {
            self.focus_shell(window, cx);
        }
    }

    pub(super) fn follow_reader_link(
        &mut self,
        source_id: &str,
        target: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        if !self.on_phone()
            && let Some(document) = super::document_tabs::Document::from_address(target)
        {
            self.open_document(document, window, cx);
            return;
        }
        match resolve_reader_link(library, source_id, target) {
            ReaderLink::Attachment(route, label) => {
                self.open_note_attachment(&route, label, false, cx);
            }
            ReaderLink::Route(route, heading) => {
                self.follow_reader_route(route, heading, window, cx)
            }
            ReaderLink::External => cx.open_url(target),
            ReaderLink::Unresolved => {}
        }
    }

    fn note_outline(
        &self,
        library: &AppSnapshot,
        note_id: &str,
        content: &NoteContent,
        beside: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let aside = div()
            .debug_selector(|| "note-outline".into())
            .flex_none()
            .border_color(rgb(LINE))
            .map(|aside| {
                if beside {
                    aside.w(px(280.0)).mt_12().mr_8().p_5().border_l_1()
                } else {
                    aside
                        .mx(self.metrics().reader_inset_x)
                        .mb_12()
                        .pt_5()
                        .border_t_1()
                }
            });

        let show_outline = beside
            && self.library_state.preferences().table_of_contents
            && !content.headings.is_empty();
        self.outline_items(aside, library, note_id, content, show_outline, cx)
    }

    pub(super) fn outline_items(
        &self,
        mut aside: Div,
        library: &AppSnapshot,
        note_id: &str,
        content: &NoteContent,
        show_outline: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        aside = aside.when(show_outline, |aside| {
            aside.child(self.outline_label("On this page"))
        });
        for heading in content.headings.iter().filter(|_| show_outline) {
            let heading_id = heading.id.clone();
            let route = Route::Note(note_id.to_owned());
            aside = aside.child(
                div()
                    .id(SharedString::from(format!("outline-{}", heading.id)))
                    .tab_index(0)
                    .mt_2()
                    .ml(px((heading.depth.saturating_sub(1) * 10) as f32))
                    .truncate()
                    .text_xs()
                    .text_color(rgb(TEXT_SECONDARY))
                    .cursor_pointer()
                    .hover(|style| style.text_color(rgb(TEXT)))
                    .focus(|style| style.text_color(rgb(TEXT)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.follow_reader_route(
                            route.clone(),
                            Some(heading_id.clone()),
                            window,
                            cx,
                        );
                    }))
                    .child(heading.label.clone()),
            );
        }

        if content.backlinks.is_empty() {
            return aside;
        }
        aside = aside.child(
            div()
                .mt_6()
                .mb_1()
                .child(self.outline_label(format!("Connections ({})", content.backlinks.len()))),
        );
        for backlink in &content.backlinks {
            let Some(note) = library.note_by_id(&backlink.source_note_id) else {
                continue;
            };
            let route = Route::Note(note.id.clone());
            let id = note.id.clone();
            let expanded = self.expanded_backlink.as_ref() == Some(&id);
            let count = backlink.occurrences.len();
            let title = markdown_link("source-note".into(), false)
                .min_w_0()
                .flex_1()
                .truncate()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .on_click(cx.listener({
                    let route = route.clone();
                    move |this, _, window, cx| {
                        this.follow_reader_route(route.clone(), None, window, cx)
                    }
                }))
                .child(note.title.clone());
            let toggle =
                super::controls::toolbar_button(SharedString::from(format!("mentions-{id}")))
                    .size(px(26.))
                    .p_0()
                    .accessibility_label(format!(
                        "{} mentions in {}",
                        if expanded { "Hide" } else { "Show" },
                        note.title
                    ))
                    .aria_expanded(expanded)
                    .child(super::icons::motion::disclosure(expanded, 14, MUTED))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.expanded_backlink = (!expanded).then(|| id.clone());
                        if let Some(open) = &this.open_note {
                            open.refresh_connections(cx);
                        }
                        cx.notify();
                    }));
            let mut group = div()
                .id(SharedString::from(format!("backlink-{}", note.id)))
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .items_center()
                        .min_h(px(30.))
                        .child(title)
                        .when(count > 1, |row| {
                            row.child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(MUTED))
                                    .child(count.to_string()),
                            )
                        })
                        .when(count > 0, |row| row.child(toggle)),
                );
            if expanded {
                for (index, occurrence) in backlink.occurrences.iter().enumerate() {
                    let anchor = occurrence.anchor_id.clone();
                    let route = route.clone();
                    let excerpt = super::preview::plain_preview(&occurrence.context);
                    group = group.child(
                        markdown_link(anchor.clone(), false)
                            .mb_2()
                            .text_xs()
                            .text_color(rgb(TEXT_SECONDARY))
                            .line_clamp(4)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.follow_reader_route(
                                    route.clone(),
                                    Some(anchor.clone()),
                                    window,
                                    cx,
                                );
                            }))
                            .child(if excerpt.is_empty() {
                                format!("Mention {}", index + 1)
                            } else {
                                excerpt
                            }),
                    );
                }
            }
            aside = aside.child(group);
        }
        aside
    }

    fn outline_label(&self, label: impl Into<SharedString>) -> impl IntoElement {
        div()
            .text_xs()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(MUTED))
            .child(label.into())
    }
}

pub(super) fn reader_note<'a>(library: &'a AppSnapshot, note_id: &str) -> Option<&'a CatalogNote> {
    library
        .note_by_id(note_id)
        .or_else(|| (note_id == markdown_help::NOTE_ID).then(|| &markdown_help::DOCUMENT.0))
}

#[derive(Debug, PartialEq, Eq)]
enum ReaderLink<'a> {
    Attachment(String, &'a str),
    Route(Route, Option<String>),
    External,
    Unresolved,
}

fn resolve_reader_link<'a>(
    library: &AppSnapshot,
    source_id: &str,
    target: &'a str,
) -> ReaderLink<'a> {
    let (path, heading) = target
        .split_once('#')
        .map_or((target, None), |(path, heading)| {
            (
                path,
                Some(percent_decode_str(heading).decode_utf8_lossy().into_owned()),
            )
        });
    let current = reader_note(library, source_id);
    let source_file = current.map_or("", |note| note.source_file.as_str());
    if let Some(asset) = asset_route(source_file, path)
        && asset_kind(&asset).is_some()
    {
        return ReaderLink::Attachment(asset, path);
    }
    if target.starts_with('#') {
        return ReaderLink::Route(Route::Note(source_id.to_owned()), heading);
    }
    if path.starts_with('/') && !path.starts_with("//") {
        let route = Route::from_library_path(target, library);
        return ReaderLink::Route(route, heading);
    }
    if let Some((scheme, _)) = path.split_once(':') {
        return if matches!(
            scheme.to_ascii_lowercase().as_str(),
            "http" | "https" | "mailto" | "irc" | "ircs" | "xmpp"
        ) {
            ReaderLink::External
        } else {
            ReaderLink::Unresolved
        };
    }
    if !path.starts_with("//") && current.is_some() {
        let decoded = percent_decode_str(path).decode_utf8_lossy();
        let source = markdown::relative_source(source_file, &decoded);
        let note = library.note_by_source(&source).or_else(|| {
            (source == markdown_help::DOCUMENT.0.source_file).then(|| &markdown_help::DOCUMENT.0)
        });
        if let Some(note) = note {
            return ReaderLink::Route(
                Route::Note(note.id.clone()),
                heading.map(|heading| github_slug(&heading)),
            );
        }
    }
    ReaderLink::Unresolved
}

pub(super) fn reading_progress(offset: f32, scrollable_distance: f32) -> Option<f32> {
    (scrollable_distance > 1.).then(|| (offset / scrollable_distance).clamp(0., 1.))
}

fn asset_kind(path: &str) -> Option<NoteAssetKind> {
    NoteAssetKind::from_path(&percent_decode_str(path).decode_utf8().ok()?)
}

pub(super) fn inline_image_path(
    library: &AppSnapshot,
    source_id: &str,
    source: &str,
) -> Option<PathBuf> {
    let source_file = reader_note(library, source_id).map_or("", |note| note.source_file.as_str());
    let route = asset_route(source_file, source)?;
    if asset_kind(&route) != Some(NoteAssetKind::Image) {
        return None;
    }
    library.asset_path(&route)
}

fn asset_route(source_file: &str, raw: &str) -> Option<String> {
    let raw = raw.trim();
    let raw = raw
        .strip_prefix('<')
        .and_then(|value| value.strip_suffix('>'))
        .unwrap_or(raw);
    let path = raw.split(['?', '#']).next()?;
    if path.is_empty() || path.starts_with("//") || path.contains([':', '\\', '\0']) {
        return None;
    }
    let directory = if path.starts_with('/') || path.starts_with("assets/") {
        ""
    } else {
        source_file
            .rsplit_once('/')
            .map_or("", |(parent, _)| parent)
    };
    let mut segments = directory
        .split('/')
        .filter(|part| !part.is_empty())
        .map(|part| utf8_percent_encode(part, NON_ALPHANUMERIC).to_string())
        .collect::<Vec<_>>();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            _ => segments.push(segment.to_owned()),
        }
    }
    (!segments.is_empty()).then(|| format!("/{}", segments.join("/")))
}

fn markdown_link(id: String, inside_canvas: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id))
        .tab_index(0)
        .cursor_pointer()
        .text_color(rgb(ACCENT_HOVER))
        .hover(|style| style.text_color(rgb(TEXT)))
        .focus(|style| style.text_color(rgb(TEXT)))
        .when(inside_canvas, |link| {
            link.on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        })
}

fn note_link_preview(note: &CatalogNote) -> NoteLinkPreview {
    let excerpt = super::preview::plain_preview(&note.excerpt);
    NoteLinkPreview {
        title: note.title.clone().into(),
        section_label: note.section_label.clone().into(),
        excerpt: if excerpt.is_empty() {
            "No preview available.".into()
        } else {
            excerpt.into()
        },
    }
}

pub(super) fn editor_link_card(
    library: &AppSnapshot,
    source_id: &str,
    address: &str,
) -> Option<Div> {
    let ReaderLink::Route(Route::Note(id), _) = resolve_reader_link(library, source_id, address)
    else {
        return None;
    };
    Some(note_link_preview(library.note_by_id(&id)?).card())
}

fn note_link_element(
    id: String,
    link: Stateful<Div>,
    note: Option<&CatalogNote>,
    jump: Option<ScrollHandle>,
) -> AnyElement {
    let preview = note.map(note_link_preview);
    NoteLinkElement {
        id: id.into(),
        link,
        preview,
        jump,
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct NoteLinkElement {
    id: SharedString,
    link: Stateful<Div>,
    preview: Option<NoteLinkPreview>,
    jump: Option<ScrollHandle>,
}

pub(super) const PREVIEW_OPEN_DELAY: Duration = Duration::from_millis(500);
pub(super) const PREVIEW_CLOSE_DELAY: Duration = Duration::from_millis(160);

struct NoteLinkState {
    focus: FocusHandle,
    target_hovered: bool,
    card_hovered: bool,
    hover_open: bool,
    hover_timer: Option<Task<()>>,
}

impl NoteLinkState {
    fn hover(&mut self, target: bool, hovered: bool, window: &mut Window, cx: &mut Context<Self>) {
        let was_hovered = self.target_hovered || self.card_hovered;
        if target {
            self.target_hovered = hovered;
        } else {
            self.card_hovered = hovered;
        }
        let is_hovered = self.target_hovered || self.card_hovered;
        if self.card_hovered && !self.hover_open {
            self.hover_timer = None;
            self.hover_open = true;
            cx.notify();
            return;
        }
        if was_hovered == is_hovered {
            return;
        }
        self.hover_timer = None;
        if self.hover_open != is_hovered {
            let delay = if is_hovered {
                PREVIEW_OPEN_DELAY
            } else {
                PREVIEW_CLOSE_DELAY
            };
            let timer = cx.background_executor().timer(delay);
            let state = cx.weak_entity();
            self.hover_timer = Some(window.spawn(cx, async move |cx| {
                timer.await;
                let _ = state.update(cx, |state, cx| {
                    state.hover_open = is_hovered;
                    cx.notify();
                });
            }));
        }
    }
}

impl RenderOnce for NoteLinkElement {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id, cx, |_, cx| NoteLinkState {
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
            target_hovered: false,
            card_hovered: false,
            hover_open: false,
            hover_timer: None,
        });
        let focus = state.read(cx).focus.clone();
        let preview_open = focus.is_focused(window) || state.read(cx).hover_open;
        self.link
            .track_focus(&focus)
            .when_some(self.preview, |link, preview| {
                let target_state = state.downgrade();
                link.on_hover(move |hovered, window, cx| {
                    let _ = target_state
                        .update(cx, |state, cx| state.hover(true, *hovered, window, cx));
                })
                .when(preview_open, |link| {
                    let card_state = state.downgrade();
                    let card = preview
                        .card()
                        .id("note-link-preview")
                        .debug_selector(|| "note-link-preview".to_owned())
                        .block_mouse_except_scroll()
                        .on_hover(move |hovered, window, cx| {
                            let _ = card_state
                                .update(cx, |state, cx| state.hover(false, *hovered, window, cx));
                        });
                    link.child(
                        div().absolute().top_0().left_0().child(deferred(
                            anchored()
                                .anchor(Anchor::BottomLeft)
                                .offset(point(px(0.), px(-6.)))
                                .snap_to_window()
                                .child(super::motion::popover("note-preview-in", card)),
                        )),
                    )
                })
            })
            .when_some(self.jump, |link, scroll| {
                let focus = focus.clone();
                link.child(
                    canvas(
                        move |bounds, window, cx| {
                            window.defer(cx, move |window, cx| {
                                let mut offset = scroll.offset();
                                offset.y = (offset.y + scroll.bounds().center().y
                                    - bounds.center().y)
                                    .clamp(-scroll.max_offset().y, px(0.));
                                scroll.set_offset(offset);
                                focus.focus(window, cx);
                                window.refresh();
                            });
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
            })
    }
}

struct NoteLinkPreview {
    title: SharedString,
    section_label: SharedString,
    excerpt: SharedString,
}

impl NoteLinkPreview {
    fn card(&self) -> Div {
        div()
            .w(px(300.))
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .shadow_md()
            .text_sm()
            .text_color(rgb(TEXT))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(self.section_label.clone()),
            )
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title.clone()),
            )
            .child(
                div()
                    .line_clamp(6)
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(self.excerpt.clone()),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(ACCENT_HOVER))
                    .child("Open note"),
            )
    }
}

#[cfg(test)]
mod asset_tests {
    use super::*;

    #[gpui::test]
    fn link_preview_opens_on_focus_and_follows_electron_hover_delays(
        cx: &mut gpui::TestAppContext,
    ) {
        struct TestReader;

        impl Render for TestReader {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full().p_20().child(NoteLinkElement {
                    id: "test-link-state".into(),
                    link: div()
                        .id("test-link")
                        .debug_selector(|| "test-link".to_owned())
                        .w(px(100.))
                        .child("Read the note"),
                    preview: Some(NoteLinkPreview {
                        title: "Destination".into(),
                        section_label: "Notes".into(),
                        excerpt: "Linked note excerpt.".into(),
                    }),
                    jump: None,
                })
            }
        }

        use gpui_kit::test::TestWindowExt;
        let clock = cx.executor().clone();
        let (_, cx) = cx.add_window_view(|_, _| TestReader);
        cx.update(|window, cx| window.render_frame(cx));
        let outside = point(px(4.), px(4.));
        let target = cx.debug_bounds("test-link").unwrap().center();
        let preview = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| window.render_frame(cx));
            cx.debug_bounds("note-link-preview")
        };
        let delay_step = Duration::from_millis(1);

        cx.simulate_mouse_move(target, None, Default::default());
        clock.advance_clock(PREVIEW_OPEN_DELAY - delay_step);
        cx.run_until_parked();
        assert!(preview(cx).is_none());
        clock.advance_clock(delay_step);
        cx.run_until_parked();
        let card = preview(cx).unwrap();
        assert!(card.center().y < target.y);

        cx.simulate_mouse_move(outside, None, Default::default());
        clock.advance_clock(PREVIEW_CLOSE_DELAY - delay_step);
        cx.run_until_parked();
        assert!(preview(cx).is_some());
        cx.simulate_mouse_move(card.center(), None, Default::default());
        clock.advance_clock(PREVIEW_CLOSE_DELAY);
        cx.run_until_parked();
        assert!(preview(cx).is_some());

        cx.simulate_mouse_move(outside, None, Default::default());
        clock.advance_clock(PREVIEW_CLOSE_DELAY);
        cx.run_until_parked();
        assert!(preview(cx).is_none());
        cx.update(|window, cx| window.focus_next(cx));
        assert!(preview(cx).is_some());
    }

    #[test]
    fn reader_links_match_compiled_backlink_anchors_across_markdown_blocks() {
        use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
        use std::{fs, path::Path, time::Duration};

        fn anchors(blocks: &[Block], result: &mut Vec<LinkPosition>) {
            fn collect(parts: &[Inline], result: &mut Vec<LinkPosition>) {
                for part in parts {
                    match part {
                        Inline::Link {
                            position: Some(position),
                            ..
                        } => result.push(*position),
                        Inline::Strong(parts) | Inline::Emphasis(parts) | Inline::Strike(parts) => {
                            collect(parts, result);
                        }
                        _ => {}
                    }
                }
            }
            for block in blocks {
                match block {
                    Block::Paragraph(parts) | Block::Heading { parts, .. } => {
                        collect(parts, result)
                    }
                    Block::Quote(blocks) => anchors(blocks, result),
                    Block::List { items, .. } => {
                        for item in items {
                            anchors(&item.blocks, result);
                        }
                    }
                    Block::Table { headers, rows, .. } => {
                        for cell in std::iter::once(headers).chain(rows).flatten() {
                            collect(cell, result);
                        }
                    }
                    _ => {}
                }
            }
        }

        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        fs::create_dir_all(library.join("notes")).unwrap();
        fs::write(library.join("notes/target.md"), "# Target\n").unwrap();
        fs::write(
            library.join("notes/source.md"),
            "---\ntitle: Source\n---\n\nZażółć 😀 [first](target.md) [second](target.md).\n\n\
             > - [quoted](target.md)\n\n\
             | Column |\n| --- |\n| [cell](target.md) |\n\n\
             ## [heading](target.md)\n\n**A *[formatted](target.md) link***\n",
        )
        .unwrap();
        let (_session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            crate::ui::import_test_project(&library),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
            temporary.path().join("cache"),
        ));
        let snapshot = loop {
            if let RuntimeEvent::LibraryReady { snapshot, .. } =
                events.recv_timeout(Duration::from_secs(30)).unwrap()
            {
                break snapshot;
            }
        };
        let source = snapshot.note_content("notes/source").unwrap();
        let target = snapshot.note_content("notes/target").unwrap();
        let group = &target.backlinks[0];
        assert_eq!(group.source_note_id, source.id);
        assert_eq!(group.occurrences.len(), 6);
        assert_eq!(group.occurrences[0].anchor_id, "link-occurrence-1-11");
        let mut rendered = Vec::new();
        anchors(&markdown::parse(&source.content), &mut rendered);
        assert_eq!(
            rendered,
            group
                .occurrences
                .iter()
                .map(|occurrence| LinkPosition::from_anchor(&occurrence.anchor_id).unwrap())
                .collect::<Vec<_>>(),
        );
    }

    #[test]
    fn resolves_note_preview_destinations_and_preserves_other_links() {
        use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
        use std::{fs, path::Path, time::Duration};

        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        fs::create_dir_all(library.join("notes/Trips")).unwrap();
        fs::write(library.join("notes/Trips/brief.md"), "# Brief\n").unwrap();
        let image = library.join("notes/Trips/City map.png");
        image::RgbImage::new(1, 1).save(&image).unwrap();
        let animation = library.join("notes/Trips/Animated map.apng");
        fs::write(
            &animation,
            include_bytes!("../../tests/fixtures/two-frames.apng"),
        )
        .unwrap();
        fs::write(
            library.join("notes/Read me.md"),
            "# Read me\n\n## Next steps\n\nWhat to do next.\n",
        )
        .unwrap();
        let (_session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            crate::ui::import_test_project(&library),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
            temporary.path().join("cache"),
        ));
        let snapshot = loop {
            if let RuntimeEvent::LibraryReady { snapshot, .. } =
                events.recv_timeout(Duration::from_secs(30)).unwrap()
            {
                break snapshot;
            }
        };
        let image = snapshot.library_root().join("notes/Trips/City map.png");
        let animation = snapshot
            .library_root()
            .join("notes/Trips/Animated map.apng");
        let source = snapshot.note_by_source("notes/Trips/brief.md").unwrap();
        let destination = snapshot.note_by_source("notes/Read me.md").unwrap();
        let route = Route::Note(destination.id.clone());

        let relative = resolve_reader_link(&snapshot, &source.id, "../Read%20me.md#Next%20steps");
        assert_eq!(
            relative,
            ReaderLink::Route(route.clone(), Some("next-steps".into()))
        );
        assert_eq!(
            resolve_reader_link(
                &snapshot,
                &source.id,
                &format!("{}#next-steps", destination.route)
            ),
            relative
        );
        assert_eq!(
            resolve_reader_link(&snapshot, &source.id, "../castle_help.md"),
            ReaderLink::Route(Route::Note(markdown_help::NOTE_ID.into()), None)
        );
        assert_eq!(
            resolve_reader_link(&snapshot, &source.id, "#here"),
            ReaderLink::Route(Route::Note(source.id.clone()), Some("here".into()))
        );
        assert_eq!(
            resolve_reader_link(&snapshot, &source.id, "./map.png"),
            ReaderLink::Attachment("/notes/Trips/map.png".into(), "./map.png")
        );
        assert_eq!(
            resolve_reader_link(&snapshot, &source.id, "https://example.test/Read%20me.md"),
            ReaderLink::External
        );
        assert_eq!(
            resolve_reader_link(&snapshot, &source.id, "../Missing.md"),
            ReaderLink::Unresolved
        );
        assert_eq!(
            inline_image_path(&snapshot, &source.id, "./City%20map.png"),
            Some(image.canonicalize().unwrap()),
        );
        assert_eq!(
            inline_image_path(&snapshot, "", "/notes/Trips/City map.png"),
            Some(image.canonicalize().unwrap()),
        );
        assert_eq!(
            inline_image_path(&snapshot, &source.id, "./Animated%20map.apng"),
            Some(animation.canonicalize().unwrap()),
        );
        assert!(inline_image_path(&snapshot, &source.id, "../City%20map.png").is_none());
    }

    #[test]
    fn reading_progress_matches_electrons_scroll_limits() {
        assert_eq!(reading_progress(0., 1.), None);
        assert_eq!(reading_progress(-5., 200.), Some(0.));
        assert_eq!(reading_progress(50., 200.), Some(0.25));
        assert_eq!(reading_progress(200., 200.), Some(1.));
        assert_eq!(reading_progress(220., 200.), Some(1.));
    }

    #[test]
    fn resolves_note_relative_and_root_assets_without_crossing_the_library_boundary() {
        let note = "notes/Travel 100%/brief.md";
        assert_eq!(
            asset_route(note, "./Meeting%20clip.mp4").as_deref(),
            Some("/notes/Travel%20100%25/Meeting%20clip.mp4")
        );
        assert_eq!(
            asset_route(note, "assets/reference.pdf").as_deref(),
            Some("/assets/reference.pdf")
        );
        assert_eq!(
            asset_route(note, "../reference.pdf").as_deref(),
            Some("/notes/reference.pdf")
        );
        assert!(asset_route(note, "../../../outside.pdf").is_none());
        assert!(asset_route(note, "file:///private/notes.pdf").is_none());
        assert!(asset_route(note, "//other.host/file.pdf").is_none());
    }
}
