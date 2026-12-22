use super::{CastleApp, OpenCanvas, canvas_button};
use crate::{
    theme::*,
    ui::model_preview::{self, Request},
};
use castle_3d::Orbit;
use castle_runtime::{
    AppSnapshot, CanvasMediaKind, CanvasNode, CanvasNodeKind, resolve_canvas_media,
};
use gpui::{
    Context, Div, MouseButton, Pixels, Point, SharedString, Window, div, prelude::*, px, rgb,
};
use std::path::Path;

const CAMERA: &str = "castle3d";
const FOOTER: f32 = 38.;

fn view(node: &CanvasNode) -> Orbit {
    let Some(value) = node.properties.get(CAMERA) else {
        return Orbit::default();
    };
    let read = |key: &str, fallback: f32| {
        value[key]
            .as_f64()
            .map(|n| n as f32)
            .filter(|n| n.is_finite())
            .unwrap_or(fallback)
    };
    let default = Orbit::default();
    Orbit {
        yaw: read("yaw", default.yaw),
        pitch: read("pitch", default.pitch).clamp(-1.57, 1.57),
        zoom: read("zoom", 1.).clamp(0.2, 8.),
    }
}

pub(super) fn orbit_start(
    active: &OpenCanvas,
    node: &CanvasNode,
    start: Point<Pixels>,
) -> Option<Orbit> {
    if node.kind != CanvasNodeKind::File
        || CanvasMediaKind::from_path(Path::new(node.text("file")?)) != Some(CanvasMediaKind::Model)
        || active.selected.len() != 1
    {
        return None;
    }
    let (_, y) = active.canvas_world_point(Some(start));
    let bottom = (node.y as f64 + node.height as f64 - y) * active.viewport.zoom;
    let footer = f64::from(FOOTER).min(node.height as f64 * active.viewport.zoom * 0.4);
    (bottom > footer).then(|| view(node))
}

impl CastleApp {
    pub(super) fn reset_model_view(&mut self, id: &str, cx: &mut Context<Self>) {
        self.save_model_view(id, Orbit::default(), cx);
    }

    pub(super) fn save_model_view(&mut self, id: &str, camera: Orbit, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(index) = active
            .document
            .data
            .nodes
            .iter()
            .position(|node| node.id == id)
        else {
            return;
        };
        if view(&active.document.data.nodes[index]) == camera {
            return;
        }
        active.remember();
        let data = &mut active.document.data.nodes[index].properties;
        if camera == Orbit::default() {
            data.remove(CAMERA);
        } else {
            data.insert(
                CAMERA.into(),
                serde_json::json!({"yaw":camera.yaw,"pitch":camera.pitch,"zoom":camera.zoom}),
            );
        }
        self.change_canvas(cx);
    }
}

pub(super) fn card(
    library: &AppSnapshot,
    active: &OpenCanvas,
    node: &CanvasNode,
    path: &str,
    window: &mut Window,
    cx: &mut Context<CastleApp>,
) -> Div {
    let rect = active.rect_for(node);
    let width = rect.width as f32 * active.viewport.zoom as f32;
    let height = rect.height as f32 * active.viewport.zoom as f32;
    let camera = active
        .drag
        .as_ref()
        .and_then(|drag| drag.orbit_for(&node.id))
        .unwrap_or_else(|| view(node));
    let footer = FOOTER.min(height * 0.4);
    let scale = window.scale_factor().min(1024. / width.max(height));
    let request = Request {
        view: camera,
        width: (width * scale).round().max(1.) as u32,
        height: ((height - footer) * scale).round().max(1.) as u32,
    };
    let root = library.library_root().to_owned();
    let relative = path.to_owned();
    let key = SharedString::from(format!("model-{}-{}-{path}", root.display(), node.id));
    let preview = model_preview::render(
        key,
        move || resolve_canvas_media(&root, &relative),
        request,
        window,
        cx,
    );
    let controls = active.tool.is_none()
        && !active.connection.picking()
        && active.selected.contains(&node.id)
        && width >= 146.
        && footer >= 32.;
    let stem = Path::new(path)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("Model");
    let name = stem
        .split_once('_')
        .filter(|(prefix, _)| prefix.len() == 24)
        .map_or(stem, |(_, name)| name);
    let label = if controls {
        "Drag here to move".to_owned()
    } else {
        format!("3D  ·  {}  ·  Drag to rotate", name.replace('_', " "))
    };
    let bar = div()
        .h(px(footer))
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .bg(rgb(NAV))
        .overflow_hidden()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(rgb(MUTED))
                .child(label),
        )
        .when(controls, |bar| {
            bar.children(
                [("−", 0.8), ("Reset", 0.), ("+", 1.25)].map(|(label, factor)| {
                    let id = node.id.clone();
                    canvas_button(
                        SharedString::from(format!("model-{id}-{label}")),
                        label,
                        false,
                    )
                    .flex_none()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if factor == 0. {
                            this.reset_model_view(&id, cx);
                        } else {
                            this.save_model_view(&id, camera.adjusted(0., 0., factor), cx);
                        }
                    }))
                }),
            )
        });
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(preview.cursor(gpui::CursorStyle::OpenHand))
        .child(bar.cursor(gpui::CursorStyle::OpenHand))
}
