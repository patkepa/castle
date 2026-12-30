use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use castle_runtime::LibraryClient;
use gpui::{App, Context, PathPromptOptions, Task};

use super::CastleApp;

pub(super) fn same_file(left: &Path, right: &Path) -> bool {
    left == right
        || left
            .canonicalize()
            .ok()
            .zip(right.canonicalize().ok())
            .is_some_and(|(left, right)| left == right)
}

pub(super) fn downloads_directory() -> Option<PathBuf> {
    std::env::home_dir()
        .map(|home| home.join("Downloads"))
        .filter(|path| path.is_dir())
}

pub(super) enum ProjectSave {
    Create,
    Copy,
    Recover(PathBuf),
    ExportPending,
}

enum Saved {
    Open(PathBuf),
    Exported,
    Partial(usize),
}

impl ProjectSave {
    fn suggested_name(&self) -> &'static str {
        match self {
            Self::Create => "Untitled.castle",
            Self::Copy => "Project copy.castle",
            Self::Recover(_) => "Recovered project.castle",
            Self::ExportPending => "Pending edits.castle",
        }
    }

    fn write(self, path: PathBuf, client: Option<LibraryClient>) -> Result<Saved> {
        match self {
            Self::Copy => client
                .context("Open a library first")?
                .save_project_copy(path)?,
            Self::ExportPending => {
                let missing = client
                    .context("Open a library first")?
                    .export_pending(path)?;
                if missing > 0 {
                    return Ok(Saved::Partial(missing));
                }
            }
            Self::Create | Self::Recover(_) => {
                // Turso schema compilation needs more stack than a dispatch worker provides.
                std::thread::scope(|scope| {
                    let destination = &path;
                    std::thread::Builder::new()
                        .stack_size(8 * 1024 * 1024)
                        .spawn_scoped(scope, move || {
                            if let Self::Recover(archive) = self {
                                castle_runtime::import_recovery(&archive, destination).map(|_| ())
                            } else {
                                castle_runtime::create_project_file(destination)
                            }
                        })?
                        .join()
                        .map_err(|_| anyhow::anyhow!("Project creation stopped"))?
                })?;
                return Ok(Saved::Open(path));
            }
        }
        Ok(Saved::Exported)
    }

    fn start(self, client: Option<LibraryClient>, cx: &mut App) -> Task<Result<Option<Saved>>> {
        let name = self.suggested_name();
        let executor = cx.background_executor().clone();
        // Files exports a completed document. Do not write to a provider's
        // URL after the picker closes, or report a cancelled export as saved.
        #[cfg(target_os = "ios")]
        if matches!(self, Self::Copy | Self::ExportPending) {
            return cx.spawn(async move |_| {
                let staging = tempfile::tempdir()?;
                let file = staging.path().join(name);
                let path = file.clone();
                let saved = executor
                    .spawn(async move { self.write(path, client) })
                    .await?;
                let exported = gpui_ios::ios::export_file(&file).await??;
                Ok(exported.then_some(saved))
            });
        }
        let selection =
            cx.prompt_for_new_path(&std::env::home_dir().unwrap_or_default(), Some(name));
        cx.spawn(async move |_| {
            let Some(mut path) = selection.await?? else {
                return Ok(None);
            };
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("castle"))
            {
                path.set_extension("castle");
            }
            executor
                .spawn(async move { self.write(path, client).map(Some) })
                .await
        })
    }
}

impl CastleApp {
    /// Shows a message on the project page, or over the current page when the
    /// file dialog was opened from the palette or a menu.
    fn show_project_notice(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        let message = message.into();
        if self.library_chooser_visible || self.library_state.error().is_some() {
            self.library_notice = Some(message);
            cx.notify();
        } else {
            self.show_context_feedback(message, cx);
        }
    }

    pub(super) fn save_project_as(&mut self, action: ProjectSave, cx: &mut Context<Self>) {
        if self.chooser_open || self.switching_library {
            return;
        }
        if matches!(action, ProjectSave::Create | ProjectSave::Recover(_)) && !self.may_close(cx) {
            self.show_project_notice(
                "Save or discard your pending changes before creating a project.",
                cx,
            );
            return;
        }
        self.chooser_open = true;
        let epoch = self.library_state.active_epoch();
        let cloud_export = matches!(action, ProjectSave::ExportPending);
        let from_sync =
            self.cloud.is_some() && (cloud_export || matches!(action, ProjectSave::Copy));
        let save = action.start(self.client.clone(), cx);
        cx.spawn(async move |this, cx| {
            let result = save.await;
            let _ = this.update(cx, |this, cx| {
                this.chooser_open = false;
                cx.notify();
                if this.library_state.active_epoch() != epoch {
                    return;
                }
                let message = match result {
                    Ok(Some(Saved::Open(path))) => {
                        this.begin_library_switch(path, cx);
                        return;
                    }
                    Ok(Some(Saved::Partial(1))) =>
                        "Recovery archive saved. One attachment was only available online and could not be included.".into(),
                    Ok(Some(Saved::Partial(count))) =>
                        format!("Recovery archive saved. {count} attachments were only available online and could not be included."),
                    Ok(Some(Saved::Exported)) if cloud_export => "Recovery archive saved.".into(),
                    Ok(Some(Saved::Exported)) => "Project copy saved.".into(),
                    Ok(None) => {
                        this.library_notice = None;
                        return;
                    }
                    Err(reason) => format!("{reason:#}"),
                };
                if from_sync && let Some(panel) = &mut this.cloud {
                    panel.message = message;
                } else {
                    this.show_project_notice(message, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn choose_library(&mut self, recovery: bool, cx: &mut Context<Self>) {
        if self.chooser_open || self.switching_library {
            return;
        }
        self.chooser_open = true;
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                if recovery {
                    "Import recovery archive"
                } else {
                    "Open project"
                }
                .into(),
            ),
        });
        cx.spawn(async move |this, cx| {
            let selected = selection.await;
            let _ = this.update(cx, |this, cx| {
                this.chooser_open = false;
                cx.notify();
                match selected {
                    Ok(Ok(Some(paths))) => {
                        let Some(path) = paths.into_iter().next() else {
                            return;
                        };
                        if !castle_runtime::is_project(&path) {
                            this.show_project_notice(if recovery {
                                "Choose a .castle recovery archive."
                            } else {
                                "Choose an existing .castle file."
                            }, cx);
                        } else if recovery {
                            this.library_notice = Some(
                                "Choose a new project for pending edits. Recovery skips unchanged items and deletions.".into(),
                            );
                            this.save_project_as(ProjectSave::Recover(path), cx);
                        } else {
                            this.open_selected_project(path, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(reason)) => {
                        this.show_project_notice(format!("Could not open the file picker. {reason:#}"), cx);
                    }
                    Err(_) => {
                        this.show_project_notice("The file picker closed before replying.", cx);
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(target_os = "ios")]
impl CastleApp {
    // UIDocumentPicker's imported URL is temporary. Only the durable local
    // copy may enter recents or be opened for editing.
    pub(super) fn keep_picked_project(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        self.chooser_open = true;
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = executor
                .spawn(async move {
                    let documents = std::env::home_dir()
                        .context("Missing app container")?
                        .join("Documents");
                    keep_import(&file, &documents)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.chooser_open = false;
                match result {
                    Ok(path) => this.begin_library_switch(path, cx),
                    Err(error) => {
                        this.library_notice =
                            Some(format!("Could not import the project. {error:#}"))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(any(test, target_os = "ios"))]
fn keep_import(file: &Path, documents: &Path) -> Result<PathBuf> {
    use std::{fs, io};
    fs::create_dir_all(documents)?;
    let stem = file
        .file_stem()
        .and_then(|s| s.to_str())
        .context("Invalid project name")?;
    let mut copy = tempfile::NamedTempFile::new_in(documents)?;
    io::copy(&mut fs::File::open(file)?, &mut copy)?;
    copy.as_file().sync_all()?;
    for index in 1.. {
        let path = documents.join(if index == 1 {
            format!("{stem}.castle")
        } else {
            format!("{stem} {index}.castle")
        });
        match copy.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => copy = error.file,
            Err(error) => return Err(error.into()),
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    async fn saving_a_new_project_returns_an_openable_file_without_overwriting(
        cx: &mut gpui::TestAppContext,
    ) {
        use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
        let documents = tempfile::tempdir().unwrap();
        let name = documents.path().join("Trip");
        let create = cx.update(|cx| ProjectSave::Create.start(None, cx));
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(name.clone()));
        let Some(Saved::Open(path)) = create.await.unwrap() else {
            panic!("Expected a project to open");
        };
        assert_eq!(path, name.with_extension("castle"));
        let before = std::fs::read(&path).unwrap();
        assert!(ProjectSave::Create.write(path.clone(), None).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let (session, events) = LibrarySession::spawn(LibrarySessionOptions::new(
            &path,
            documents.path(),
            documents.path().join("cache"),
        ));
        loop {
            if let RuntimeEvent::LibraryReady { snapshot, .. } = events
                .recv_timeout(std::time::Duration::from_secs(30))
                .unwrap()
            {
                assert!(same_file(&snapshot.project_path, &path));
                break;
            }
        }
        session.shutdown();
    }

    #[test]
    fn imported_project_outlives_the_picker_without_replacing_an_existing_file() -> Result<()> {
        let documents = tempfile::tempdir()?;
        let original = documents.path().join("Trip.castle");
        std::fs::write(&original, b"existing")?;
        let picked = tempfile::tempdir()?;
        let source = picked.path().join("Trip.castle");
        std::fs::write(&source, b"new copy")?;
        let path = keep_import(&source, documents.path())?;
        drop(picked);
        assert_eq!(std::fs::read(path)?, b"new copy");
        assert_eq!(std::fs::read(original)?, b"existing");
        Ok(())
    }
}
