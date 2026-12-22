//! On-demand GPUI presentation. Keep at most one frame in flight per visible viewer.
use anyhow::{Context as _, Result};
use castle_3d::{Model, Orbit, Renderer, Scene};
use gpui::{
    App, Div, ObjectFit, RenderImage, SharedString, StyledImage, Window, div, img, prelude::*,
};
use std::{
    io::Read,
    path::PathBuf,
    sync::{Arc, OnceLock},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Request {
    pub view: Orbit,
    pub width: u32,
    pub height: u32,
}

enum Loaded {
    Metal(&'static Renderer, Scene),
    Software(Model),
}

#[derive(Default)]
struct Preview {
    scene: Option<Arc<Loaded>>,
    frame: Option<Arc<RenderImage>>,
    rendered: Option<Request>,
    busy: bool,
    error: Option<String>,
}

fn draw(
    scene: Option<Arc<Loaded>>,
    source: impl FnOnce() -> Result<PathBuf>,
    request: Request,
) -> Result<(Arc<Loaded>, Arc<RenderImage>)> {
    static GPU: OnceLock<Result<Renderer, String>> = OnceLock::new();
    let gpu = GPU
        .get_or_init(|| Renderer::new().map_err(|e| e.to_string()))
        .as_ref();
    let scene = match scene {
        Some(scene) => scene,
        None => {
            let path = source()?;
            let mut bytes = Vec::new();
            std::fs::File::open(&path)?
                .take(50 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)?;
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .context("Missing model extension")?;
            let model = Model::decode(ext, &bytes)?;
            Arc::new(match gpu {
                Ok(renderer) => Loaded::Metal(renderer, renderer.upload(model)?),
                Err(_) => Loaded::Software(model),
            })
        }
    };
    let pixels = match scene.as_ref() {
        Loaded::Metal(renderer, scene) => {
            renderer.frame(scene, request.view, request.width, request.height)?
        }
        Loaded::Software(model) => {
            model.software_frame(request.view, request.width, request.height)?
        }
    };
    let image = image::RgbaImage::from_raw(request.width, request.height, pixels)
        .context("Invalid frame")?;
    Ok((
        scene,
        Arc::new(RenderImage::new([image::Frame::new(image)])),
    ))
}

pub(super) fn render(
    key: SharedString,
    source: impl FnOnce() -> Result<PathBuf> + Send + 'static,
    request: Request,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let state = window.use_keyed_state(key, cx, |_, cx| {
        cx.on_release(|state: &mut Preview, cx| {
            if let Some(frame) = state.frame.take() {
                cx.drop_image(frame, None);
            }
        })
        .detach();
        Preview::default()
    });
    let preview = state.read(cx);
    let container = div()
        .relative()
        .flex_1()
        .min_h_0()
        .flex()
        .items_center()
        .justify_center()
        .text_xs();
    if let Some(error) = &preview.error {
        return container.child(format!("3D preview unavailable · {error}"));
    }
    let frame = preview.frame.clone();
    if !preview.busy && preview.rendered != Some(request) {
        let scene = preview.scene.clone();
        state.update(cx, |preview, cx| {
            preview.busy = true;
            let pending = cx
                .background_executor()
                .spawn(async move { draw(scene, source, request) });
            cx.spawn(async move |state, cx| {
                let result = pending.await;
                let _ = state.update(cx, |preview, cx| {
                    preview.busy = false;
                    match result {
                        Ok((scene, frame)) => {
                            preview.scene = Some(scene);
                            preview.rendered = Some(request);
                            if let Some(old) = preview.frame.replace(frame) {
                                cx.drop_image(old, None);
                            }
                        }
                        Err(error) => preview.error = Some(error.to_string()),
                    }
                    cx.notify();
                });
            })
            .detach();
        });
    }
    if let Some(frame) = frame {
        container.child(
            img(frame)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .object_fit(ObjectFit::Contain),
        )
    } else {
        container.child("Loading 3D model…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_model_renders_and_reuses_geometry_after_camera_changes() {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/3d/Lounge Chair.glb");
        let mut request = Request {
            view: Orbit::default(),
            width: 360,
            height: 222,
        };
        let (scene, frame) = draw(None, || Ok(path), request).unwrap();
        assert!(frame.as_bytes(0).unwrap().iter().any(|&v| v != 0));
        request.view = request.view.adjusted(0.7, 0.2, 1.25);
        let (_, rotated) = draw(Some(scene), || panic!("model reopened"), request).unwrap();
        assert_ne!(frame.as_bytes(0), rotated.as_bytes(0));
    }
}
