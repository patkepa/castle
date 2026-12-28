use castle_runtime::{DeleteFolderInput, is_custom_collection};
use gpui::{Context, PromptButton, PromptLevel, Window};
use gpui_kit::component::button::Button;

use super::{CastleApp, controls::choice_button, library::title_case};
use crate::route::Route;

impl CastleApp {
    pub(super) fn removable_folder(&self, route: &Route) -> Option<DeleteFolderInput> {
        let Route::Library {
            section: Some(section),
            directory,
        } = route
        else {
            return None;
        };
        let library = self.library_state.snapshot()?;
        let Some((_, parent)) = directory.split_last() else {
            library.section(section)?;
            // Collection summaries count notes only. Always confirm moving
            // everything, including any attachments or empty subfolders.
            return is_custom_collection(section).then(|| DeleteFolderInput {
                source_directory: section.clone(),
                recursive: true,
            });
        };
        let folder = library
            .folders_in_directory(section, parent)
            .into_iter()
            .map(|index| &library.folders[index])
            .find(|folder| folder.directory == *directory)?;
        Some(DeleteFolderInput {
            source_directory: format!("{section}/{}", directory.join("/")),
            recursive: folder.entry_count > 0,
        })
    }

    pub(super) fn remove_folder_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        self.removable_folder(&self.route)?;
        if self.removal_pending || self.library_creation.is_some() || self.library_chooser_visible {
            return None;
        }
        Some(
            choice_button("remove-library-folder", "Remove folder", false, cx).on_click(
                cx.listener(|this, _, window, cx| {
                    this.confirm_folder_removal(&this.route.clone(), window, cx)
                }),
            ),
        )
    }

    pub(super) fn confirm_folder_removal(
        &mut self,
        target: &Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.removal_pending {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(input) = self.removable_folder(target) else {
            return;
        };
        let Route::Library {
            section: Some(section),
            directory,
        } = target
        else {
            return;
        };
        let (name, parent) = match directory.split_last() {
            Some((name, parent)) => (name, Route::browse(section, parent.to_vec())),
            None => (section, Route::library_root()),
        };
        let route = self.route.clone();
        let remove_current = &route == target;
        let epoch = client.epoch();
        let prompt = window.prompt(
            PromptLevel::Warning,
            &format!("Remove “{}”?", title_case(name)),
            Some(if input.recursive {
                "The folder and all nested content will move to Castle Trash."
            } else {
                "This empty folder will move to Castle Trash."
            }),
            &[
                PromptButton::cancel("Cancel"),
                PromptButton::new("Move to Trash"),
            ],
            cx,
        );
        self.removal_pending = true;
        self.folder_removal_error = None;
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let confirmed = prompt.await.ok() == Some(1);
            let proceed = this
                .update_in(cx, |this, _, cx| {
                    if this.library_state.active_epoch() != Some(epoch) {
                        return false;
                    }
                    if !confirmed || this.route != route {
                        this.removal_pending = false;
                        cx.notify();
                        return false;
                    }
                    true
                })
                .unwrap_or(false);
            if !proceed {
                return;
            }
            let result = background
                .spawn(async move { client.delete_folder(input) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.removal_pending = false;
                if this.route == route {
                    match result {
                        Ok(_) if remove_current => {
                            this.navigate(parent, cx);
                            this.focus_shell(window, cx);
                        }
                        Ok(_) => {}
                        Err(error) => {
                            this.folder_removal_error =
                                Some(format!("Could not remove folder: {error:#}"))
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
