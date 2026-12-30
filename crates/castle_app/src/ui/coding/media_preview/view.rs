use gpui::{AnyElement, Context, ObjectFit, Role, StyledImage, div, img, prelude::*, px, rgb};

use super::{CastleApp, Content, NoteAssetKind, Preview, Target};
use crate::{
    theme::*,
    ui::{
        brick,
        controls::{glyph_button, words},
        icons::icon,
    },
};

impl CastleApp {
    pub(in crate::ui::coding) fn chat_preview(
        &self,
        preview: &Preview,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let close = cx.listener(|app, _: &gpui::ClickEvent, window, cx| {
            app.close_chat_preview(window, cx);
        });
        let title = self
            .brick
            .slab()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .px(px(15.))
            .gap(px(10.))
            .child(icon(
                match preview.target.media_kind() {
                    Some(NoteAssetKind::Video) => "video",
                    Some(NoteAssetKind::Audio) => "play",
                    None => "globe-network",
                    _ => "media",
                },
                16,
                QUIET,
            ))
            .child(words(preview.title.clone()).min_w_0().truncate());
        let header = div()
            .flex()
            .flex_none()
            .h(self.metrics().course)
            .gap(px(brick::GAP))
            .child(title)
            .when(matches!(preview.content, Content::Image(_)), |header| {
                let (glyph, label) = if preview.zoomed {
                    ("zoom-out", "Fit image")
                } else {
                    ("zoom-in", "Actual size")
                };
                header.child(self.on_stone(
                    glyph_button("chat-media-zoom", glyph, label, false, cx).on_click(cx.listener(
                        |app, _, _, cx| {
                            if let Some(preview) = &mut app.coding.media {
                                preview.zoomed = !preview.zoomed;
                                cx.notify();
                            }
                        },
                    )),
                ))
            })
            .map(|header| match &preview.target {
                Target::Html(path, _) => {
                    let target = preview.target.clone();
                    let source = path.display().to_string();
                    header
                        .child(
                            self.on_stone(
                                glyph_button(
                                    "chat-html-reload",
                                    "refresh",
                                    "Reload preview",
                                    false,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    move |app, _, window, cx| {
                                        app.preview_media(target.clone(), window, cx);
                                    },
                                )),
                            ),
                        )
                        .child(
                            self.on_stone(
                                glyph_button(
                                    "chat-html-source",
                                    "document",
                                    "View source",
                                    false,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    move |app, _, window, cx| {
                                        app.close_chat_preview(window, cx);
                                        app.open_code_source(source.clone(), None, window, cx);
                                    },
                                )),
                            ),
                        )
                }
                Target::Web(url, _) => {
                    let url = url.clone();
                    header.child(
                        self.on_stone(
                            glyph_button(
                                "chat-media-browser",
                                "arrow-top-right",
                                "Open in browser",
                                false,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |app, _, window, cx| {
                                    app.close_chat_preview(window, cx);
                                    cx.open_url(url.as_str());
                                },
                            )),
                        ),
                    )
                }
                _ => header,
            })
            .child(
                self.on_stone(
                    glyph_button("chat-media-close", "cross", "Close preview", false, cx)
                        .on_click(close),
                ),
            );
        let audio = preview.target.media_kind() == Some(NoteAssetKind::Audio);
        let surface = self
            .brick
            .slab()
            .id("chat-media-body")
            .when(audio, |body| body.flex_none().min_h(self.metrics().course))
            .when(!audio, |body| body.flex_1().min_h_0())
            .flex()
            .flex_col()
            .overflow_hidden();
        let surface = match &preview.content {
            Content::Loading => surface
                .items_center()
                .justify_center()
                .child(words("Loading preview…")),
            Content::Error(message) => surface
                .debug_selector(|| "chat-media-error".into())
                .p_3()
                .items_center()
                .justify_center()
                .child(words(message.clone()).text_color(rgb(DANGER))),
            Content::Player => surface
                .debug_selector(|| "chat-media-player".into())
                .children(self.render_chat_playback(cx)),
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            Content::Html(page) => surface
                .debug_selector(|| "chat-media-html".into())
                .child(page.surface(self)),
            Content::Image(image) => {
                let size = image.first().size(0);
                let picture = img(image.source())
                    .id(("chat-image", image.first().id.0))
                    .debug_selector(|| "chat-media-image".into())
                    .object_fit(ObjectFit::Contain);
                surface
                    .when(preview.zoomed, |body| body.overflow_scroll())
                    .child(if preview.zoomed {
                        picture
                            .flex_none()
                            .w(px(usize::from(size.width) as f32))
                            .h(px(usize::from(size.height) as f32))
                    } else {
                        picture.size_full()
                    })
            }
        };
        div()
            .id("chat-media")
            .debug_selector(|| "chat-media".into())
            .role(Role::Group)
            .aria_label(format!("Preview of {}", preview.title))
            .track_focus(&preview.focus)
            .tab_group()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(brick::GAP))
            .bg(rgb(brick::GROUND))
            .child(header)
            .child(surface)
            .into_any_element()
    }
}
