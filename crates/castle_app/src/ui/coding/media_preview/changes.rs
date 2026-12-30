//! Decode a still only while its file is visible in Changes.
use super::{NoteAssetKind, Workspace, decode_image, git, read_preview};
use crate::{
    theme::*,
    ui::{
        coding::{CastleApp, view::caption},
        controls::toolbar_button,
    },
};
use gpui::{
    AnyElement, Context, ObjectFit, RenderImage, SharedString, StyledImage, Window, div, img,
    prelude::*, px,
};
use std::{path::Path, sync::Arc};

/// The Git text of an untracked image can stay the same as the image changes.
/// Check metadata on the Git worker and key the visible thumbnail by revision.
pub(in crate::ui::coding) fn image_key(folder: &Workspace, path: &str) -> Option<SharedString> {
    if NoteAssetKind::from_path(path) != Some(NoteAssetKind::Image) {
        return None;
    }
    let file = git::project_file(folder, Path::new(path)).ok()?;
    let metadata = file.metadata().ok()?;
    let modified = metadata.modified().ok();
    Some(
        format!(
            "review-image:{}:{}:{modified:?}",
            file.display(),
            metadata.len()
        )
        .into(),
    )
}

type Thumbnail = Option<anyhow::Result<Arc<RenderImage>>>;

impl CastleApp {
    pub(in crate::ui::coding) fn change_image(
        &self,
        key: SharedString,
        folder: Workspace,
        path: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = window.use_keyed_state(key, cx, |_, cx: &mut Context<Thumbnail>| {
            let path = path.clone();
            let pending = cx.background_executor().spawn(async move {
                // Recheck the checkout boundary when opening the file, even
                // if a symlink has changed since the status was read.
                let file = git::project_file(&folder, Path::new(path.as_str()))?;
                let image = decode_image(read_preview(&file)?, Some((1400, 640)))?;
                anyhow::Ok(image.first().clone())
            });
            cx.spawn(async move |this, cx| {
                let result = pending.await;
                let _ = this.update(cx, |state, cx| {
                    *state = Some(result);
                    cx.notify();
                });
            })
            .detach();
            cx.on_release(|state, cx| {
                if let Some(Ok(image)) = state.take() {
                    cx.drop_image(image, None);
                }
            })
            .detach();
            None
        });
        let body = div().w_full().px_3().py_2().font_family(UI_FONT);
        match state.read(cx) {
            None => body.child(caption("Loading image…")),
            Some(Err(_)) => body
                .debug_selector(|| "code-image-error".into())
                .child(caption("Couldn’t preview this image.")),
            Some(Ok(image)) => {
                let height = (usize::from(image.size(0).height) as f32).clamp(64., 320.);
                body.child(
                    toolbar_button("review-image")
                        .debug_selector(|| "code-change-image".into())
                        .accessibility_label(format!("Open image {path}"))
                        .p_0()
                        .w_full()
                        .h(px(height))
                        .overflow_hidden()
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.open_chat_file(path.to_string(), None, "", window, cx);
                        }))
                        .child(
                            img(image.clone())
                                .w_full()
                                .h(px(height))
                                .object_fit(ObjectFit::Contain),
                        ),
                )
            }
        }
        .into_any_element()
    }
}
