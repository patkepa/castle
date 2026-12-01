use std::path::PathBuf;

use castle_runtime::CanvasDocument;
use gpui::{Context, PathPromptOptions};

use super::{CanvasLoad, CastleApp};

impl CastleApp {
    pub(super) fn pick_local_canvas(&mut self, cx: &mut Context<Self>) {
        if self.canvas.opening || !self.can_leave_canvas(cx) {
            return;
        }
        self.canvas.opening = true;
        self.canvas.error = None;
        let epoch = self.library_state.active_epoch();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open local Canvas".into()),
        });
        cx.spawn(async move |this, cx| {
            let selected = match selection.await {
                Ok(Ok(paths)) => Ok(paths.and_then(|paths| paths.into_iter().next())),
                Ok(Err(reason)) => Err(format!("Could not open the file picker: {reason:#}")),
                Err(_) => Ok(None),
            };
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != epoch {
                    return;
                }
                this.canvas.opening = false;
                match selected {
                    Ok(Some(path)) => this.load_canvas(CanvasLoad::Local(path), cx),
                    Ok(None) => {}
                    Err(error) => this.canvas.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn export_canvas(&mut self, cx: &mut Context<Self>) {
        if self.canvas.opening
            || self.canvas.importing
            || self.canvas.confirm_reload
            || self.canvas.creating
        {
            return;
        }
        if self
            .canvas
            .active
            .as_ref()
            .is_none_or(|active| active.saving)
            || !self.apply_canvas_value(cx)
        {
            return;
        }
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        active.autosave = None;
        active.saving = true;
        let data = active.document.data.clone();
        let local = active.local_path.clone();
        let managed = if local.is_none() {
            self.library_state.snapshot().map(|snapshot| {
                snapshot
                    .library_root()
                    .join("canvas")
                    .join(&active.document.file.relative_path)
            })
        } else {
            None
        };
        let revision = active.document.revision.clone();
        let saved = active.change;
        let suggested_name = if active
            .document
            .file
            .name
            .to_ascii_lowercase()
            .ends_with(".canvas")
        {
            active.document.file.name.clone()
        } else {
            let name = active
                .document
                .file
                .name
                .rsplit_once('.')
                .map_or(active.document.file.name.as_str(), |(name, _)| name);
            format!("{name}.canvas")
        };
        let directory = local
            .as_ref()
            .and_then(|path| path.parent())
            .map(PathBuf::from)
            .or_else(downloads_directory)
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        let selection = cx.prompt_for_new_path(&directory, Some(&suggested_name));
        let epoch = self.library_state.active_epoch();
        let background = cx.background_executor().clone();
        self.canvas.error = None;
        cx.spawn(async move |this, cx| {
            let result = match selection.await {
                Ok(Ok(Some(path))) => background
                    .spawn(async move {
                        anyhow::ensure!(
                            !managed
                                .as_ref()
                                .is_some_and(|original| same_file(original, &path)),
                            "Use Save for the managed canvas or choose a separate export path."
                        );
                        let same = local
                            .as_ref()
                            .is_some_and(|original| same_file(original, &path));
                        CanvasDocument::export_local(&path, same.then_some(revision.as_str()), data)
                            .map(|document| Some((path, document)))
                    })
                    .await
                    .map_err(|reason| format!("{reason:#}")),
                Ok(Ok(None)) | Err(_) => Ok(None),
                Ok(Err(error)) => Err(format!("Could not open the save dialog: {error:#}")),
            };
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != epoch {
                    return;
                }
                let Some(active) = &mut this.canvas.active else {
                    return;
                };
                active.saving = false;
                match result {
                    Ok(Some((path, output))) => {
                        if active.local_path.is_some() {
                            active.document.file = output.file;
                            active.document.revision = output.revision;
                            active.local_path = Some(path);
                            active.saved = saved;
                        }
                    }
                    Ok(None) => {}
                    Err(error) => this.canvas.error = Some(error),
                }
                if active.local_path.is_none() && active.change != active.saved {
                    this.schedule_canvas_save(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn reload_current_canvas(&mut self, cx: &mut Context<Self>) {
        if self.canvas.importing {
            return;
        }
        let Some(active) = self.canvas.active.as_mut().filter(|active| !active.saving) else {
            return;
        };
        active.autosave = None;
        let load = active.local_path.clone().map_or_else(
            || CanvasLoad::Open(active.document.file.relative_path.clone()),
            CanvasLoad::Local,
        );
        self.load_canvas(load, cx);
    }
}

fn same_file(left: &std::path::Path, right: &std::path::Path) -> bool {
    left == right
        || left
            .canonicalize()
            .ok()
            .zip(right.canonicalize().ok())
            .is_some_and(|(left, right)| left == right)
}

fn downloads_directory() -> Option<PathBuf> {
    std::env::home_dir()
        .map(|home| home.join("Downloads"))
        .filter(|path| path.is_dir())
}
