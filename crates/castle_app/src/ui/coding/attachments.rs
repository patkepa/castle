//! Composer chips and previews. Decode a diagram only when its chip is opened.
use super::{
    actions::attachment_label,
    view::{caption, column, row},
    *,
};
use crate::{
    theme::*,
    ui::{
        controls::{TINT, icon_button, toolbar_button, words},
        icons::icon,
    },
};
use gpui::{Div, Image, ImageFormat, SharedString, div, rgb, rgba};
use std::sync::Arc;

pub(super) struct Preview {
    index: usize,
    title: SharedString,
    text: SharedString,
    image: Option<Arc<Image>>,
}

impl Preview {
    fn new(index: usize, item: &Attachment) -> Self {
        let (text, image) = match item {
            Attachment::Castle(context) => (
                context.text.clone(),
                context
                    .diagram()
                    .map(|png| Arc::new(Image::from_bytes(ImageFormat::Png, png))),
            ),
            Attachment::Path(path) | Attachment::Skill { path, .. } | Attachment::Image(path) => {
                (path.display().to_string(), None)
            }
        };
        Self {
            index,
            title: attachment_label(item).into(),
            text: text.into(),
            image,
        }
    }
}

impl CastleApp {
    pub(super) fn code_attachments(&self, t: &Thread, cx: &mut Context<Self>) -> Vec<Div> {
        let mut views = Vec::new();
        let key = t.key();
        if t.loading_context != 0 {
            views.push(caption("Preparing canvas…"));
        }
        if !t.options.attachments.is_empty() || !t.review.comments.is_empty() {
            views.push(
                div().child(
                    div()
                        .id("code-attachments")
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .min_h_0()
                        .max_h(px(96.))
                        .overflow_y_scroll()
                        .children(self.code_comment_chips(t, cx))
                        .children(t.options.attachments.iter().enumerate().map(|(i, a)| {
                            let label = attachment_label(a);
                            let (glyph, detail) = match a {
                                Attachment::Skill { path, .. } => {
                                    ("input", path.display().to_string())
                                }
                                Attachment::Path(path) => ("document", path.display().to_string()),
                                Attachment::Image(path) => ("media", path.display().to_string()),
                                Attachment::Castle(item) => (
                                    suggestions::Category::Library(item.kind).icon(),
                                    format!("{:?} · {label}", item.kind),
                                ),
                            };
                            row()
                                .gap_0()
                                .max_w(px(230.))
                                .bg(rgba(TINT))
                                .rounded(px(5.))
                                .child(
                                    toolbar_button(("code-preview-attachment", i))
                                        .debug_selector(move || {
                                            format!("code-preview-attachment-{i}")
                                        })
                                        .min_w_0()
                                        .accessibility_label(format!("Preview {label}"))
                                        .tooltip(detail)
                                        .child(icon(glyph, 14, MUTED))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(12.5))
                                                .text_color(rgb(QUIET))
                                                .child(label.clone()),
                                        )
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            if app.coding.current().key() != key
                                                || app.preview_chat_attachment(i, window, cx)
                                            {
                                                return;
                                            }
                                            let t = app.coding.current_mut();
                                            t.preview = match &t.preview {
                                                Some(current) if current.index == i => None,
                                                _ => t
                                                    .options
                                                    .attachments
                                                    .get(i)
                                                    .map(|a| Preview::new(i, a)),
                                            };
                                            window.focus(&t.draft.focus_handle(cx), cx);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    toolbar_button(("code-remove-attachment", i))
                                        .debug_selector(move || {
                                            format!("code-remove-attachment-{i}")
                                        })
                                        .size(px(24.))
                                        .p_0()
                                        .flex_none()
                                        .accessibility_label(format!("Remove {label}"))
                                        .tooltip(format!("Remove {label}"))
                                        .child(icon("small-cross", 14, MUTED))
                                        .on_click(cx.listener(move |app, _, window, cx| {
                                            let t = app.coding.current_mut();
                                            if t.key() != key || i >= t.options.attachments.len() {
                                                return;
                                            }
                                            let removed = t.options.attachments.remove(i);
                                            t.preview = None;
                                            window.focus(&t.draft.focus_handle(cx), cx);
                                            if app.coding.media.as_ref().is_some_and(|preview| {
                                                preview.shows_attachment(&removed)
                                            }) {
                                                app.close_chat_preview(window, cx);
                                            }
                                            app.coding.dirty = true;
                                            cx.notify();
                                        })),
                                )
                        })),
                ),
            );
        }
        if let Some(preview) = &t.preview {
            views.push(
                div().child(
                    column()
                        .id("code-attachment-preview")
                        .debug_selector(|| "code-attachment-preview".into())
                        .max_h(px(210.))
                        .overflow_y_scroll()
                        .bg(rgb(CANVAS))
                        .rounded(px(5.))
                        .px(px(14.))
                        .py(px(10.))
                        .child(
                            row()
                                .justify_between()
                                .child(words(preview.title.clone()).truncate())
                                .child(
                                    icon_button(
                                        "code-preview-close",
                                        "small-cross",
                                        "Close preview",
                                        false,
                                    )
                                    .on_click(cx.listener(
                                        |app, _, _, cx| {
                                            app.coding.current_mut().preview = None;
                                            cx.notify();
                                        },
                                    )),
                                ),
                        )
                        .when_some(preview.image.clone(), |v, image| {
                            v.child(
                                gpui::img(image)
                                    .w_full()
                                    .h(px(155.))
                                    .flex_none()
                                    .object_fit(gpui::ObjectFit::Contain),
                            )
                        })
                        .child(
                            caption(preview.text.clone())
                                .flex_none()
                                .text_color(rgb(QUIET)),
                        ),
                ),
            );
        }
        views
    }
}
