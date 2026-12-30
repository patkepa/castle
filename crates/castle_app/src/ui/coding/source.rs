//! A project file opened from a conversation. Both views use the same snapshot.
use std::{cell::Cell, path::Path, rc::Rc};

use gpui::{Div, SharedString, div, rgb};
use gpui_kit::{
    base::{ElementExt, SelectableText, TextView, TextViewState},
    component::input::{Editor, EditorState, GutterStyle, RopeExt, TextDecoration},
};

use super::{
    media_preview::answer_links,
    review::Target,
    transcript::highlight_code,
    view::{column, row},
    *,
};
use crate::{
    theme::*,
    ui::{
        controls::{compact_button, icon_button},
        reading,
    },
};

pub(super) fn is_markdown(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        ["md", "markdown", "mdx", "mdown", "mkd"]
            .iter()
            .any(|name| ext.eq_ignore_ascii_case(name))
    })
}

/// Prepare highlighting and safe preview links on the file reader's worker.
pub(super) struct SourceText {
    raw: SharedString,
    markdown: Option<SharedString>,
    highlights: Vec<TextDecoration>,
}

impl SourceText {
    pub(super) fn new(path: &Path, text: String) -> Self {
        let raw: SharedString = text.into();
        let markdown = is_markdown(path).then(|| answer_links(raw.clone()));
        // The code highlighter treats Markdown headings as comments.
        let highlights = if markdown.is_some() {
            Vec::new()
        } else {
            let language = path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default();
            highlight_code(&raw, language)
                .into_iter()
                .map(|(range, style)| TextDecoration::new(range, style))
                .collect()
        };
        Self {
            raw,
            markdown,
            highlights,
        }
    }
}

pub(super) struct Source {
    pub path: SharedString,
    pub editor: Entity<EditorState>,
    markdown: Option<Entity<TextViewState>>,
    preview: bool,
    reveal_line: Rc<Cell<Option<usize>>>,
}

impl Source {
    pub(super) fn new(
        path: String,
        text: SourceText,
        line: Option<usize>,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) -> Self {
        let markdown = text
            .markdown
            .map(|text| cx.new(|cx| TextViewState::markdown(&text, cx)));
        let editor = cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .soft_wrap(true)
                .indent_guides(false)
                .folding(false)
                .active_line_only_when_focused(line.is_none());
            editor.set_value(text.raw, window, cx);
            editor.set_readonly(true, cx);
            editor.create_decorations_collection(text.highlights, cx);
            editor
        });
        Self {
            path: path.into(),
            editor,
            preview: markdown.is_some() && line.is_none(),
            markdown,
            reveal_line: Rc::new(Cell::new(line)),
        }
    }
}

impl CastleApp {
    pub(super) fn source_modes(&self, source: &Source, cx: &Context<Self>) -> Option<Div> {
        source.markdown.as_ref()?;
        let mut modes = row().flex_none().gap_1();
        for (id, label, preview) in [
            ("code-show-preview", "Preview", true),
            ("code-show-source", "Source", false),
        ] {
            modes = modes.child(
                compact_button(id, label, preview == source.preview)
                    .debug_selector(move || id.into())
                    .h(self.metrics().review_action)
                    .on_click(cx.listener(move |app, _, window, cx| {
                        let Some(source) = &mut app.coding.current_mut().repo.source else {
                            return;
                        };
                        let Some(markdown) = &source.markdown else {
                            return;
                        };
                        source.preview = preview;
                        if preview {
                            markdown.read(cx).focus_handle().clone().focus(window, cx);
                        } else {
                            window.focus(&source.editor.focus_handle(cx), cx);
                        }
                        cx.notify();
                    })),
            );
        }
        Some(modes)
    }

    pub(super) fn code_source(
        &self,
        t: &Thread,
        source: &Source,
        inset: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let target = Target::file(source.path.to_string());
        let body = div()
            .debug_selector(|| "code-source".into())
            .flex_1()
            .min_h_0()
            .overflow_hidden();
        let body = if let Some(markdown) = source.markdown.as_ref().filter(|_| source.preview) {
            let directory = Path::new(source.path.as_str()).parent().map(Path::to_owned);
            let preview = self.chat_markdown(TextView::new(markdown), Some(t.key()), directory, cx);
            body.debug_selector(|| "code-markdown".into())
                .px(px(inset))
                .py_2()
                .text_size(px(reading::BODY.0))
                .line_height(px(reading::BODY.1))
                .child(preview.scrollable(true).size_full())
        } else {
            // The editor can resolve wrapped rows after the first layout.
            let reveal = source.reveal_line.clone();
            let editor = source.editor.clone();
            body.on_children_prepainted(move |_, window, cx| {
                let Some(line) = reveal.take() else { return };
                let editor = editor.clone();
                window.defer(cx, move |_, cx| {
                    editor.update(cx, |editor, cx| {
                        let row = line
                            .saturating_sub(1)
                            .min(editor.text().lines_len().saturating_sub(1));
                        let offset = editor.text().line_start_offset(row);
                        editor.set_selected_range(offset..offset, cx);
                    });
                });
            })
            .child(
                Editor::new(&source.editor)
                    .readonly(true)
                    .aria_label(format!("Source of {}", source.path))
                    .accessibility_id("code-source-text")
                    .appearance(false)
                    .bordered(false)
                    .gutter_style(
                        GutterStyle::default()
                            .with_gap(px(12.))
                            .with_line_number_color(rgb(MUTED).into())
                            .with_active_line_number_color(rgb(TEXT).into()),
                    )
                    .font_family(CODE_FONT)
                    .text_size(px(11.5))
                    .line_height(patch::LINE_HEIGHT)
                    .text_color(rgb(if source.markdown.is_some() {
                        TEXT
                    } else {
                        QUIET
                    }))
                    .size_full(),
            )
        };
        column()
            .flex_1()
            .min_h_0()
            .gap(px(4.))
            .child(
                row()
                    .flex_none()
                    .px(px((inset - 7.).max(0.)))
                    .pt(px(8.))
                    .child(
                        icon_button("code-back-files", "arrow-left", "Back to changes", false)
                            .on_click(cx.listener(|app, _, window, cx| {
                                let t = app.coding.current_mut();
                                t.repo.source = None;
                                window.focus(&t.page_focus, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .cursor_text()
                            .child(SelectableText::new("source-path", source.path.clone())),
                    )
                    .child(
                        icon_button("code-comment-source", "chat", "Comment on file", false)
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.comment_on(target.clone(), window, cx);
                            })),
                    ),
            )
            .children(
                self.source_comments(t, &source.path, cx)
                    .into_iter()
                    .map(|comment| div().px(px(inset)).child(comment)),
            )
            .child(body.contain_text_selection("source-body"))
    }
}
