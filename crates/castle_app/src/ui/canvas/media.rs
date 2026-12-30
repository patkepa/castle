use std::path::PathBuf;

use castle_runtime::{CanvasNode, CanvasNodeKind, resolve_canvas_media};
use gpui::{App, Context, PathPromptOptions, SharedString, Window};

use super::{
    CastleApp,
    geometry::{Rect, snap},
    gestures::PlacementTool,
};
use crate::ui::media::clipboard::{self, Source};

#[derive(Clone)]
pub(super) enum CanvasImage {
    Loading,
    Ready(PathBuf),
    Unavailable,
}

pub(super) fn canvas_image(
    library: &castle_runtime::AppSnapshot,
    relative: &str,
    window: &mut Window,
    cx: &mut App,
) -> CanvasImage {
    let key = (
        SharedString::from(relative.to_owned()),
        library.sequence() as usize,
    );
    let state = window.use_keyed_state(key, cx, |_, cx| {
        let root = library.library_root().to_owned();
        let images = library.images.clone();
        let relative = relative.to_owned();
        let pending = cx
            .background_executor()
            .spawn(async move { images.resolve(resolve_canvas_media(&root, &relative)?) });
        cx.spawn(async move |state, cx| {
            let image = match pending.await {
                Ok(path) => CanvasImage::Ready(path),
                Err(_) => CanvasImage::Unavailable,
            };
            let _ = state.update(cx, |result, cx| {
                *result = image;
                cx.notify();
            });
        })
        .detach();
        CanvasImage::Loading
    });
    state.read(cx).clone()
}

fn placement_bounds(start: (f64, f64), end: (f64, f64)) -> Rect {
    PlacementTool::Media.bounds(start, end)
}

impl CastleApp {
    fn can_import_canvas_media(&mut self, cx: &mut Context<Self>) -> bool {
        if self.canvas.opening || self.canvas.importing || self.canvas.confirm_reload {
            return false;
        }
        let Some(active) = &self.canvas.active else {
            return false;
        };
        if active.has_draft(cx) {
            self.canvas.error =
                Some("Apply or revert the current card edit before importing.".into());
            cx.notify();
            return false;
        }
        true
    }

    pub(super) fn toggle_canvas_media_placement(&mut self, cx: &mut Context<Self>) {
        if self
            .canvas
            .active
            .as_ref()
            .is_some_and(|a| a.tool == Some(PlacementTool::Media))
        {
            self.choose_canvas_tool(None, cx);
        } else if self.can_import_canvas_media(cx) {
            self.choose_canvas_tool(Some(PlacementTool::Media), cx);
        }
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
        self.choose_canvas_tool(None, cx);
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
                    Ok(Some(paths)) => this.import_canvas_files(paths, bounds, cx),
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
        self.import_canvas_files(paths, placement_bounds(center, center), cx);
    }

    pub(super) fn paste_canvas_image(
        &mut self,
        point: Option<(f64, f64)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.canvas.creating.is_some() || !self.can_import_canvas_media(cx) {
            return;
        }
        let Some(active) = &self.canvas.active else {
            return;
        };
        if active.card_dialog.is_some()
            || active.menu_open()
            || active.drag.is_some()
            || active.gesture.is_some()
        {
            return;
        }
        let Some(clipboard::Paste::Images(sources)) = clipboard::read(cx, true) else {
            self.show_context_feedback("No image on the clipboard.", cx);
            return;
        };
        let center = point.unwrap_or_else(|| active.canvas_world_point(None));
        active.focus.focus(window, cx);
        self.import_canvas_media(sources, placement_bounds(center, center), cx);
    }

    fn import_canvas_files(&mut self, paths: Vec<PathBuf>, bounds: Rect, cx: &mut Context<Self>) {
        if paths.is_empty() || !self.can_import_canvas_media(cx) {
            return;
        }
        self.import_canvas_media(paths.into_iter().map(Source::File).collect(), bounds, cx);
    }

    fn import_canvas_media(&mut self, sources: Vec<Source>, bounds: Rect, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.choose_canvas_tool(None, cx);
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        self.canvas.importing = true;
        self.canvas.error = None;
        cx.spawn(async move |this, cx| {
            let results = background
                .spawn(async move {
                    sources
                        .into_iter()
                        .map(|source| {
                            let name = match &source {
                                Source::File(path) => path
                                    .file_name()
                                    .unwrap_or(path.as_os_str())
                                    .to_string_lossy()
                                    .into_owned(),
                                Source::Clipboard(_) => "Clipboard image".to_owned(),
                            };
                            source
                                .import(|path| client.import_canvas_media(path))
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
                    let previous = active.document.data.clone();
                    let mut ids = std::collections::HashSet::new();
                    for (index, file) in files {
                        let id = active.unique_id("node");
                        ids.insert(id.clone());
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
                    if let Err(error) = active.validate_edit(previous) {
                        errors.push(error.to_string());
                    } else {
                        let select = !active.has_draft(cx);
                        this.change_canvas(cx);
                        if select {
                            this.set_canvas_selection(ids, cx);
                        }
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
            self.canvas.error = Some("Import this media into the project to open it.".into());
        } else {
            match resolve_canvas_media(library.library_root(), file)
                .and_then(|path| library.images.resolve(path))
            {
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
