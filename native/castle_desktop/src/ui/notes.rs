use castle_runtime::{AppSnapshot, CatalogNote, NoteContent, UpdateViewPreference, github_slug};
use gpui::{
    AnyElement, App, Context, Corner, Div, FontWeight, ScrollAnchor, SharedString, Stateful,
    Window, anchored, canvas, deferred, div, fill, img, point, prelude::*, px, rgb,
};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

use super::{
    CastleApp,
    markdown::{self, Block, Inline, ListItem},
    markdown_help,
    media::{NoteAssetKind, web_url},
    playback::{NATIVE_PLAYBACK_AVAILABLE, PlaybackOwner},
};
use crate::{route::Route, theme::*};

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
            return div().p_8().child("Note not found").into_any_element();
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
            .px_10()
            .py_12()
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
        let mut requested_heading = heading;
        for (index, mut block) in markdown::parse(&content.content).into_iter().enumerate() {
            let mut anchor = None;
            if let Block::Heading { line, id, .. } = &mut block {
                if let Some(compiled_id) = headings.get(line) {
                    id.clone_from(compiled_id);
                }
                if requested_heading == Some(id.as_str()) {
                    let target = ScrollAnchor::for_handle(self.note_scroll.clone());
                    target.scroll_to(window, cx);
                    window.request_animation_frame();
                    anchor = Some(target);
                    requested_heading = None;
                }
            }
            article = article.child(
                div()
                    .id(("markdown-block", index))
                    .child(self.render_markdown_block(block, index, anchor, note_id, library, cx)),
            );
        }

        let reader = div()
            .id(SharedString::from(format!("note-reader-{note_id}")))
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&self.note_scroll)
            .bg(rgb(CANVAS))
            .child(
                div()
                    .max_w(px(1120.0))
                    .mx_auto()
                    .flex()
                    .items_start()
                    .child(article)
                    .child(self.note_outline(library, note_id, content, cx)),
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
                                    scroll.max_offset().height.into(),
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

    pub(super) fn note_reading_progress_button(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        self.client.as_ref()?;
        let enabled = self.library_state.preferences().reading_progress;
        Some(
            self.toolbar_pill("READING PROGRESS", enabled)
                .id("note-reading-progress")
                .tab_index(0)
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.update_preference(UpdateViewPreference::ToggleReadingProgress, cx);
                })),
        )
    }

    fn note_header(&self, note: &CatalogNote) -> impl IntoElement {
        div()
            .pb_7()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .text_size(px(9.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(ACCENT_HOVER))
                    .child(note.section_label.to_uppercase()),
            )
            .child(
                div()
                    .mt_3()
                    .text_size(px(48.0))
                    .line_height(px(52.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(TEXT))
                    .child(note.title.clone()),
            )
            .child(div().mt_4().text_xs().text_color(rgb(MUTED)).child(format!(
                "{} words  ·  {} min read  ·  {}",
                note.word_count, note.reading_minutes, note.relative_path
            )))
    }

    pub(super) fn render_markdown_block(
        &self,
        block: Block,
        index: usize,
        anchor: Option<ScrollAnchor>,
        source_id: &str,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match block {
            Block::Heading {
                level, text, id, ..
            } => div()
                .id(SharedString::from(format!("heading-{id}-{index}")))
                .anchor_scroll(anchor)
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
                .child(text)
                .into_any_element(),
            Block::Paragraph(parts) => self
                .inline_row(parts, source_id, cx)
                .mt_5()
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
                .children(self.render_markdown_children(blocks, source_id, library, cx))
                .into_any_element(),
            Block::List { start, items } => {
                self.render_markdown_list(items, start, source_id, library, cx)
            }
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
                        .font_family("SFMono-Regular")
                        .text_sm()
                        .line_height(px(22.0))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(code),
                )
                .into_any_element(),
            Block::Table { headers, rows } => {
                let mut table = div()
                    .mt_6()
                    .border_t_1()
                    .border_l_1()
                    .border_color(rgb(LINE));
                for (index, row) in std::iter::once(headers).chain(rows).enumerate() {
                    table = table.child(self.table_row(row, index, source_id, cx));
                }
                table.into_any_element()
            }
            Block::Image { alt, source } => {
                self.render_note_asset(library, source_id, &source, &alt, cx)
            }
            Block::Rule => div()
                .mt_8()
                .border_t_1()
                .border_color(rgb(LINE))
                .into_any_element(),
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
        match (asset, kind) {
            (Some(path), Some(NoteAssetKind::Image)) => div()
                .mt_7()
                .child(img(path).max_w_full())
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
            let played = matches!(kind, Some(NoteAssetKind::Video | NoteAssetKind::Audio))
                && matches!(&self.route, Route::Note(_))
                && url::Url::from_file_path(&path).is_ok_and(|url| {
                    let Route::Note(note) = &self.route else {
                        return false;
                    };
                    self.start_playback(
                        PlaybackOwner::Note {
                            note: note.clone(),
                            asset: route.to_owned(),
                            inline,
                        },
                        &url,
                        video,
                        cx,
                    )
                });
            if !played {
                cx.open_with_system(&path);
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
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut list = div().mt_5().flex().flex_col().gap_2();
        for (item_index, item) in items.into_iter().enumerate() {
            list = list.child(
                div()
                    .id(("list-item", item_index))
                    .flex()
                    .items_start()
                    .gap_3()
                    .text_base()
                    .line_height(px(26.0))
                    .child(
                        div()
                            .w(px(22.0))
                            .flex_none()
                            .text_color(rgb(ACCENT_HOVER))
                            .child(markdown::list_marker_label(start, item_index, item.checked)),
                    )
                    .child(div().min_w_0().flex_1().flex().flex_col().gap_1().children(
                        self.render_markdown_children(item.blocks, source_id, library, cx),
                    )),
            );
        }
        list.into_any_element()
    }

    fn render_markdown_children(
        &self,
        blocks: Vec<Block>,
        source_id: &str,
        library: &AppSnapshot,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        blocks
            .into_iter()
            .enumerate()
            .map(|(index, block)| {
                let child = match block {
                    Block::Paragraph(parts) => {
                        self.inline_row(parts, source_id, cx).into_any_element()
                    }
                    other => self.render_markdown_block(other, index, None, source_id, library, cx),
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
        index: usize,
        source_id: &str,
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
                    .child(self.inline_row(cell, source_id, cx)),
            );
        }
        row
    }

    fn inline_row(&self, parts: Vec<Inline>, source_id: &str, cx: &mut Context<Self>) -> gpui::Div {
        self.render_inline_row(parts, source_id, false, cx)
    }

    pub(super) fn canvas_inline_row(
        &self,
        parts: Vec<Inline>,
        source_id: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        self.render_inline_row(parts, source_id, true, cx)
    }

    fn render_inline_row(
        &self,
        parts: Vec<Inline>,
        source_id: &str,
        inside_canvas: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let line = || {
            div()
                .min_w_0()
                .flex()
                .flex_wrap()
                .text_color(rgb(TEXT_SECONDARY))
        };
        let mut lines = Vec::new();
        let mut row = line();
        for (index, part) in parts.into_iter().enumerate() {
            row = match part {
                Inline::Text(text) => row.child(text),
                Inline::Strong(text) => row.child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(TEXT))
                        .child(text),
                ),
                Inline::Emphasis(text) => row.child(div().italic().child(text)),
                Inline::Strike(text) => row.child(div().line_through().child(text)),
                Inline::Break => {
                    lines.push(row);
                    line()
                }
                Inline::Code(text) => row.child(
                    div()
                        .mx_1()
                        .px_1()
                        .bg(rgb(PANEL))
                        .font_family("SFMono-Regular")
                        .text_sm()
                        .text_color(rgb(TEXT))
                        .child(text),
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
                        .child(label);
                    row.child(with_note_link_preview(id, link, preview))
                }
                Inline::Link { label, target } => {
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
                    let source_id = source_id.to_owned();
                    let link = markdown_link(id.clone(), inside_canvas)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if inside_canvas {
                                cx.stop_propagation();
                            }
                            this.follow_reader_link(&source_id, &target, window, cx)
                        }))
                        .child(label);
                    row.child(with_note_link_preview(id, link, preview))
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
            self.focus_shell(window);
        }
    }

    fn follow_reader_link(
        &mut self,
        source_id: &str,
        target: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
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
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut aside = div()
            .w(px(280.0))
            .flex_none()
            .mt_12()
            .mr_8()
            .p_5()
            .border_l_1()
            .border_color(rgb(LINE));

        let show_outline = self.library_state.preferences().table_of_contents;
        aside = aside.when(show_outline, |aside| {
            aside.child(self.outline_label("ON THIS PAGE"))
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

        aside = aside.child(div().mt_7().child(self.outline_label("BACKLINKS")));
        if content.backlinks.is_empty() {
            aside = aside.child(
                div()
                    .mt_2()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child("No notes link here yet."),
            );
        }
        for backlink in &content.backlinks {
            if let Some(note) = library.note_by_id(&backlink.source_note_id) {
                let source_id = note.id.clone();
                let context = backlink
                    .occurrences
                    .first()
                    .map(|item| item.context.clone())
                    .unwrap_or_default();
                aside = aside.child(
                    div()
                        .id(SharedString::from(format!("backlink-{}", note.id)))
                        .mt_3()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.navigate(Route::Note(source_id.clone()), cx)
                        }))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(ACCENT_HOVER))
                                .child(note.title.clone()),
                        )
                        .when(!context.is_empty(), |item| {
                            item.child(
                                div()
                                    .mt_1()
                                    .line_clamp(2)
                                    .text_size(px(10.0))
                                    .text_color(rgb(MUTED))
                                    .child(context),
                            )
                        }),
                );
            }
        }
        aside
    }

    fn outline_label(&self, label: &'static str) -> impl IntoElement {
        div()
            .text_size(px(9.0))
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(MUTED))
            .child(label)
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
        let route = Route::from_path(target, |path| {
            library
                .note_by_route(path)
                .or_else(|| {
                    let decoded = percent_decode_str(path).decode_utf8().ok()?;
                    library.note_by_route(&decoded)
                })
                .map(|note| note.id.clone())
        });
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

fn reading_progress(offset: f32, scrollable_distance: f32) -> Option<f32> {
    (scrollable_distance > 1.).then(|| (offset / scrollable_distance).clamp(0., 1.))
}

fn asset_kind(path: &str) -> Option<NoteAssetKind> {
    NoteAssetKind::from_path(&percent_decode_str(path).decode_utf8().ok()?)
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

fn with_note_link_preview(
    id: String,
    link: Stateful<Div>,
    note: Option<&CatalogNote>,
) -> AnyElement {
    let Some(note) = note else {
        return link.into_any_element();
    };
    let excerpt = note
        .preview
        .as_deref()
        .filter(|text| !text.is_empty())
        .unwrap_or(&note.excerpt)
        .trim();
    NotePreviewLink {
        id: id.into(),
        link,
        preview: NoteLinkPreview {
            title: note.title.clone().into(),
            section_label: note.section_label.clone().into(),
            reading_minutes: note.reading_minutes,
            excerpt: if excerpt.is_empty() {
                "No preview available.".into()
            } else {
                excerpt.to_owned().into()
            },
        },
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct NotePreviewLink {
    id: SharedString,
    link: Stateful<Div>,
    preview: NoteLinkPreview,
}

impl RenderOnce for NotePreviewLink {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id, cx, |_, cx| {
            cx.focus_handle().tab_index(0).tab_stop(true)
        });
        let focus = state.read(cx);
        let focused = focus.is_focused(window);
        self.link
            .track_focus(focus)
            .when(focused, |link| {
                link.child(
                    div().absolute().top_0().left_0().child(deferred(
                        anchored()
                            .anchor(Corner::BottomLeft)
                            .offset(point(px(0.), px(-6.)))
                            .child(self.preview.card()),
                    )),
                )
            })
            .when(!focused, |link| {
                link.hoverable_tooltip(move |_, cx| cx.new(|_| self.preview.clone()).into())
            })
    }
}

#[derive(Clone)]
struct NoteLinkPreview {
    title: SharedString,
    section_label: SharedString,
    reading_minutes: usize,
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
                    .flex()
                    .justify_between()
                    .gap_2()
                    .text_xs()
                    .text_color(rgb(MUTED))
                    .child(self.section_label.clone())
                    .when(self.reading_minutes > 0, |row| {
                        row.child(format!("{} min read", self.reading_minutes))
                    }),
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

impl Render for NoteLinkPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.card()
    }
}

#[cfg(test)]
mod asset_tests {
    use super::*;

    #[test]
    fn resolves_note_preview_destinations_and_preserves_other_links() {
        use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
        use std::{fs, path::Path, time::Duration};

        let temporary = tempfile::tempdir().unwrap();
        let library = temporary.path().join("library");
        fs::create_dir_all(library.join("notes/Trips")).unwrap();
        fs::write(library.join("notes/Trips/brief.md"), "# Brief\n").unwrap();
        fs::write(
            library.join("notes/Read me.md"),
            "# Read me\n\n## Next steps\n\nWhat to do next.\n",
        )
        .unwrap();
        let (_session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            &library,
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
