use gpui::{
    AnyElement, Context, ObjectFit, Role, StyledImage, deferred, div, img, prelude::*, px,
    relative, rgb, rgba,
};

use super::{CastleApp, Content, NoteAssetKind, Preview};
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
                match preview.kind {
                    NoteAssetKind::Video => "video",
                    NoteAssetKind::Audio => "play",
                    _ => "media",
                },
                16,
                QUIET,
            ))
            .child(words(preview.title.clone()).truncate());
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
            .when_some(preview.web.clone(), |header, url| {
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
            })
            .child(
                self.on_stone(
                    glyph_button("chat-media-close", "cross", "Close preview", false, cx)
                        .on_click(close),
                ),
            );
        let audio = preview.kind == NoteAssetKind::Audio;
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
        let panel = div()
            .id("chat-media")
            .debug_selector(|| "chat-media".into())
            .role(Role::Dialog)
            .aria_label(format!("Preview of {}", preview.title))
            .track_focus(&preview.focus)
            .tab_group()
            .occlude()
            .flex()
            .flex_col()
            .gap(px(brick::GAP))
            .p(px(brick::GAP))
            .bg(rgb(brick::GROUND))
            .w(relative(0.94))
            .when(audio, |panel| panel.max_w(px(480.)))
            .when(!audio, |panel| panel.h(relative(0.92)))
            .child(header)
            .child(surface);
        deferred(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("chat-media-backdrop")
                        .absolute()
                        .inset_0()
                        .bg(rgba(DIMMED_PAGE))
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.close_chat_preview(window, cx);
                        })),
                )
                .child(panel),
        )
        .with_priority(1)
        .into_any_element()
    }
}
