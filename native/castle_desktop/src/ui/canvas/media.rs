use std::path::PathBuf;

use castle_runtime::{CanvasNode, CanvasNodeKind, resolve_canvas_media};
use gpui::{
    Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathPromptOptions, Window,
};

use super::{
    CastleApp,
    view::{Rect, canvas_coordinate},
};

const MEDIA_WIDTH: i64 = 360;
const MEDIA_HEIGHT: i64 = 260;
const SNAP_GRID: f64 = 10.;

type WorldPoint = (f64, f64);

#[derive(Clone, Copy)]
pub(super) enum MediaPlacement {
    Ready,
    Drawing { start: WorldPoint, bounds: Rect },
}

fn snap(value: f64) -> i64 {
    canvas_coordinate((value / SNAP_GRID + 0.5).floor() * SNAP_GRID)
}

fn placement_bounds(start: WorldPoint, end: WorldPoint) -> Rect {
    let width = (end.0 - start.0).abs();
    let height = (end.1 - start.1).abs();
    if width < 4. && height < 4. {
        return Rect {
            x: snap(start.0 - MEDIA_WIDTH as f64 / 2.),
            y: snap(start.1 - MEDIA_HEIGHT as f64 / 2.),
            width: MEDIA_WIDTH,
            height: MEDIA_HEIGHT,
        };
    }
    Rect {
        x: snap(start.0.min(end.0)),
        y: snap(start.1.min(end.1)),
        width: snap(width).max(140),
        height: snap(height).max(80),
    }
}

impl CastleApp {
    fn can_import_canvas_media(&mut self, cx: &mut Context<Self>) -> bool {
        if self.canvas.opening || self.canvas.importing || self.canvas.confirm_reload {
            return false;
        }
        let Some(active) = &self.canvas.active else {
            return false;
        };
        if active.local_path.is_some() {
            return false;
        }
        if active.has_draft(cx) {
            self.canvas.error =
                Some("Apply or revert the current card edit before importing.".into());
            cx.notify();
            return false;
        }
        true
    }

    pub(in crate::ui) fn stop_canvas_media_placement(&mut self) -> bool {
        self.canvas
            .active
            .as_mut()
            .and_then(|active| active.media_placement.take())
            .is_some()
    }

    pub(super) fn toggle_canvas_media_placement(&mut self, cx: &mut Context<Self>) {
        if self.stop_canvas_media_placement() {
            cx.notify();
            return;
        }
        if self.can_import_canvas_media(cx)
            && let Some(active) = &mut self.canvas.active
        {
            active.connecting = None;
            active.drag = None;
            active.media_placement = Some(MediaPlacement::Ready);
            self.canvas.error = None;
            cx.notify();
        }
    }

    pub(super) fn begin_canvas_media_placement(
        &mut self,
        event: &MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left || !self.can_import_canvas_media(cx) {
            return;
        }
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if active.media_placement.is_none() {
            return;
        }
        let start = active.canvas_world_point(Some(event.position));
        active.media_placement = Some(MediaPlacement::Drawing {
            start,
            bounds: placement_bounds(start, start),
        });
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn move_canvas_media_placement(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let Some(MediaPlacement::Drawing { start, bounds }) = active.media_placement else {
            return;
        };
        if event.pressed_button == Some(MouseButton::Left) {
            let next = placement_bounds(start, active.canvas_world_point(Some(event.position)));
            if bounds == next {
                return;
            }
            active.media_placement = Some(MediaPlacement::Drawing {
                start,
                bounds: next,
            });
        } else {
            active.media_placement = Some(MediaPlacement::Ready);
        }
        cx.notify();
    }

    pub(super) fn finish_canvas_media_placement(
        &mut self,
        event: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if event.button != MouseButton::Left {
            return;
        }
        let Some(MediaPlacement::Drawing { start, .. }) = active.media_placement else {
            return;
        };
        active.media_placement = None;
        let bounds = placement_bounds(start, active.canvas_world_point(Some(event.position)));
        cx.stop_propagation();
        self.pick_canvas_media(Some(bounds), cx);
        cx.notify();
    }

    pub(super) fn pick_canvas_media(&mut self, bounds: Option<Rect>, cx: &mut Context<Self>) {
        if !self.can_import_canvas_media(cx) {
            return;
        }
        let bounds = bounds.or_else(|| {
            self.canvas.active.as_ref().map(|active| {
                let center = active.canvas_world_point(None);
                placement_bounds(center, center)
            })
        });
        let Some(bounds) = bounds else { return };
        self.stop_canvas_media_placement();
        self.canvas.importing = true;
        self.canvas.error = None;
        let epoch = self.library_state.active_epoch();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Import Canvas media".into()),
        });
        cx.spawn(async move |this, cx| {
            let selected = match selection.await {
                Ok(Ok(paths)) => Ok(paths),
                Ok(Err(reason)) => Err(format!("Could not open the media picker: {reason:#}")),
                Err(_) => Ok(None),
            };
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != epoch {
                    return;
                }
                this.canvas.importing = false;
                match selected {
                    Ok(Some(paths)) => this.import_canvas_media(paths, bounds, cx),
                    Ok(None) => {}
                    Err(error) => this.canvas.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn drop_canvas_media(
        &mut self,
        paths: Vec<PathBuf>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &self.canvas.active else {
            return;
        };
        let center = active.canvas_world_point(Some(window.mouse_position()));
        self.import_canvas_media(paths, placement_bounds(center, center), cx);
    }

    fn import_canvas_media(&mut self, paths: Vec<PathBuf>, bounds: Rect, cx: &mut Context<Self>) {
        if paths.is_empty() || !self.can_import_canvas_media(cx) {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        self.stop_canvas_media_placement();
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        self.canvas.importing = true;
        self.canvas.error = None;
        cx.spawn(async move |this, cx| {
            let results = background
                .spawn(async move {
                    paths
                        .into_iter()
                        .map(|path| {
                            let name = path
                                .file_name()
                                .unwrap_or(path.as_os_str())
                                .to_string_lossy()
                                .into_owned();
                            client
                                .import_canvas_media(path)
                                .map_err(|error| format!("{name}: {error:#}"))
                        })
                        .collect::<Vec<_>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.canvas.importing = false;
                let Some(active) = &mut this.canvas.active else {
                    return;
                };
                let mut files = Vec::new();
                let mut errors = Vec::new();
                for (index, result) in results.into_iter().enumerate() {
                    match result {
                        Ok(file) => files.push((index, file)),
                        Err(error) => errors.push(error),
                    }
                }
                if !files.is_empty() {
                    active.remember();
                    let mut first = None;
                    for (index, file) in files {
                        let id = active.unique_id("node");
                        first.get_or_insert_with(|| id.clone());
                        let offset = index as f64 * 32.;
                        let mut node = CanvasNode {
                            id,
                            kind: CanvasNodeKind::File,
                            x: snap(bounds.x as f64 + offset),
                            y: snap(bounds.y as f64 + offset),
                            width: bounds.width,
                            height: bounds.height,
                            properties: Default::default(),
                        };
                        node.set_text("file", file);
                        active.document.data.nodes.push(node);
                    }
                    let selection = first.filter(|_| !active.has_draft(cx));
                    this.change_canvas(cx);
                    if let Some(id) = selection {
                        this.select_canvas_node(&id, cx);
                    }
                }
                if let Some(first) = errors.first() {
                    this.canvas.error = Some(if errors.len() == 1 {
                        first.clone()
                    } else {
                        format!("{} imports failed. {first}", errors.len())
                    });
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn open_canvas_asset(&mut self, file: &str, cx: &mut Context<Self>) {
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        if !file.starts_with("assets/") {
            self.canvas.error =
                Some("Move the media file into the library assets folder to open it.".into());
        } else {
            match resolve_canvas_media(library.library_root(), file) {
                Ok(path) => {
                    self.canvas.error = None;
                    cx.open_with_system(&path);
                }
                Err(error) => self.canvas.error = Some(format!("Could not open media: {error:#}")),
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_centers_the_default_media_card_on_the_grid() {
        let rect = placement_bounds((103., -25.), (106., -23.));
        assert_eq!(
            (rect.x, rect.y, rect.width, rect.height),
            (-80, -150, 360, 260)
        );
    }

    #[test]
    fn drag_sizes_the_media_card_in_either_direction() {
        let from = (423., 380.);
        let to = (210., 250.);
        let rect = placement_bounds(from, to);
        assert!(rect == placement_bounds(to, from));
        assert_eq!(
            (rect.x, rect.y, rect.width, rect.height),
            (210, 250, 210, 130)
        );

        let thin = placement_bounds((0., 0.), (5., -41.));
        assert_eq!((thin.x, thin.y, thin.width, thin.height), (0, -40, 140, 80));
    }
}
