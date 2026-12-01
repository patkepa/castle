use castle_runtime::{DeleteFolderInput, LibraryFolder};
use gpui::{Context, Div, PromptButton, PromptLevel, Stateful, Window, div, prelude::*, rgb};

use super::{CastleApp, library::title_case};
use crate::{route::Route, theme::*};

impl CastleApp {
    pub(super) fn nested_folder(&self, route: &Route) -> Option<&LibraryFolder> {
        let Route::Library {
            section: Some(section),
            directory,
        } = route
        else {
            return None;
        };
        let (_, parent) = directory.split_last()?;
        let library = self.library_state.snapshot()?;
        library
            .folders_in_directory(section, parent)
            .into_iter()
            .map(|index| &library.folders[index])
            .find(|folder| folder.directory == *directory)
    }

    pub(super) fn remove_folder_button(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        self.nested_folder(&self.route)?;
        if self.folder_removal_pending
            || self.library_creation.is_some()
            || self.library_chooser_visible
        {
            return None;
        }
        Some(
            div()
                .id("remove-library-folder")
                .tab_index(0)
                .cursor_pointer()
                .rounded_sm()
                .px_2()
                .py_1()
                .text_sm()
                .text_color(rgb(TEXT_SECONDARY))
                .hover(|style| style.bg(rgb(HOVER)).text_color(rgb(TEXT)))
                .focus(|style| style.bg(rgb(HOVER)).text_color(rgb(TEXT)))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.confirm_folder_removal(&this.route.clone(), window, cx)
                }))
                .child("Remove folder"),
        )
    }

    pub(super) fn confirm_folder_removal(
        &mut self,
        target: &Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.folder_removal_pending {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(folder) = self.nested_folder(target) else {
            return;
        };
        let Some((name, parent)) = folder.directory.split_last() else {
            return;
        };
        let recursive = folder.entry_count > 0;
        let input = DeleteFolderInput {
            source_directory: format!("{}/{}", folder.section_id, folder.directory.join("/")),
            recursive,
        };
        let parent = Route::Library {
            section: Some(folder.section_id.clone()),
            directory: parent.to_vec(),
        };
        let route = self.route.clone();
        let remove_current = &route == target;
        let epoch = client.epoch();
        let prompt = window.prompt(
            PromptLevel::Warning,
            &format!("Remove “{}”?", title_case(name)),
            Some(if recursive {
                "The folder and all nested content will move to Castle Trash."
            } else {
                "This empty folder will be removed."
            }),
            &[
                PromptButton::cancel("Cancel"),
                PromptButton::new(if recursive {
                    "Move to Trash"
                } else {
                    "Remove folder"
                }),
            ],
            cx,
        );
        self.folder_removal_pending = true;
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
                        this.folder_removal_pending = false;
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
                this.folder_removal_pending = false;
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
