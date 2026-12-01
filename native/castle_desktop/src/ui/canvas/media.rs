use std::path::PathBuf;

use castle_runtime::{CanvasNode, CanvasNodeKind, resolve_canvas_media};
use gpui::{Context, PathPromptOptions, Pixels, Point};

use super::CastleApp;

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

    pub(super) fn pick_canvas_media(&mut self, cx: &mut Context<Self>) {
        if !self.can_import_canvas_media(cx) {
            return;
        }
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
                    Ok(Some(paths)) => this.import_canvas_media(paths, None, cx),
                    Ok(None) => {}
                    Err(error) => this.canvas.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn import_canvas_media(
        &mut self,
        paths: Vec<PathBuf>,
        pointer: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() || !self.can_import_canvas_media(cx) {
            return;
        }
        let (Some(client), Some(active)) = (self.client.clone(), &self.canvas.active) else {
            return;
        };
        let position = active.media_insertion_point(pointer);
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
                let (files, errors) = results.into_iter().fold(
                    (Vec::new(), Vec::new()),
                    |(mut files, mut errors), result| {
                        match result {
                            Ok(file) => files.push(file),
                            Err(error) => errors.push(error),
                        }
                        (files, errors)
                    },
                );
                if !files.is_empty() {
                    active.remember();
                    let mut first = None;
                    for (index, file) in files.into_iter().enumerate() {
                        let id = active.unique_id("node");
                        first.get_or_insert_with(|| id.clone());
                        let offset = index as f64 * 32.;
                        let mut node = CanvasNode {
                            id,
                            kind: CanvasNodeKind::File,
                            x: super::view::canvas_coordinate(position.0 - 180. + offset),
                            y: super::view::canvas_coordinate(position.1 - 130. + offset),
                            width: 360,
                            height: 260,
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
