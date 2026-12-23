use castle_runtime::{DeleteSourceInput, TrashItem};
use chrono::{DateTime, Local};
use gpui::{
    AnyElement, Context, FontWeight, PromptButton, PromptLevel, Window, div, prelude::*, px, rgb,
};
use gpui_kit::component::{Disableable, button::Button};

use super::{
    CastleApp,
    icons::icon,
    library::note_directory,
    note_editor::session::Leave,
    route_history::{Destination, Navigation},
};
use crate::{route::Route, theme::*};

#[derive(Default)]
pub(super) struct TrashPanel {
    items: Vec<TrashItem>,
    loading: bool,
    notice: Option<String>,
    error: Option<String>,
    job: Option<gpui::Task<()>>,
}

impl CastleApp {
    pub(super) fn show_trash(&mut self, cx: &mut Context<Self>) {
        if self.client.is_none() || self.switching_library || self.chooser_open {
            return;
        }
        self.cloud = None;
        self.library_context = None;
        self.library_chooser_visible = true;
        self.trash.get_or_insert_with(Default::default);
        self.update_trash(None, cx);
    }

    fn update_trash(&mut self, restore: Option<TrashItem>, cx: &mut Context<Self>) {
        let (Some(client), Some(panel)) = (self.client.clone(), &mut self.trash) else {
            return;
        };
        if panel.loading {
            return;
        }
        panel.loading = true;
        panel.notice = None;
        panel.error = None;
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        let job = cx.spawn(async move |this, cx| {
            let result = background
                .spawn(async move {
                    if let Some(item) = &restore {
                        client.restore_trash_item(item.id.clone())?;
                    }
                    Ok::<_, anyhow::Error>((restore, client.trash_items()?))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                let Some(panel) = &mut this.trash else {
                    return;
                };
                panel.loading = false;
                match result {
                    Ok((restored, items)) => {
                        panel.items = items;
                        if let Some(item) = restored {
                            panel.notice = Some(format!("Restored {}", item.original_path));
                            this.clear_restored_task(&item.id);
                            this.clear_restored_event(&item.id);
                        }
                    }
                    Err(reason) => panel.error = Some(format!("{reason:#}")),
                }
                cx.notify();
            });
        });
        panel.job = Some(job);
        cx.notify();
    }

    pub(super) fn render_trash(&self, panel: &TrashPanel, cx: &mut Context<Self>) -> AnyElement {
        let busy = panel.loading;
        let mut list = div()
            .id("trash-items")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        for (index, item) in panel.items.iter().enumerate() {
            let item = item.clone();
            let date = DateTime::from_timestamp_millis(item.deleted_ms)
                .map(|date| {
                    date.with_timezone(&Local)
                        .format("%b %-d, %Y · %H:%M")
                        .to_string()
                })
                .unwrap_or_default();
            let name = item.title.clone().unwrap_or_else(|| {
                item.original_path
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            });
            let glyph = if item.folder {
                "folder-open"
            } else {
                "document"
            };
            list = list.child(
                div()
                    .flex()
                    .gap_3()
                    .items_center()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(LINE_SOFT))
                    .child(icon(glyph, 18, TEXT_SECONDARY))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_sm()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(name),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(TEXT_SECONDARY))
                                    .child(item.original_path.clone()),
                            )
                            .child(div().text_xs().text_color(rgb(MUTED)).child(date)),
                    )
                    .child(
                        Button::new(("restore-trash", index))
                            .label("Restore")
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.update_trash(Some(item.clone()), cx)
                            })),
                    ),
            );
        }
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(CANVAS))
            .text_color(rgb(TEXT))
            .flex()
            .justify_center()
            .px_4()
            .pt(px(48.))
            .pb_4()
            .child(
                div()
                    .max_w(px(720.))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .flex_1()
                                    .text_2xl()
                                    .font_weight(FontWeight::BOLD)
                                    .child("Trash"),
                            )
                            .child(
                                Button::new("trash-refresh")
                                    .label("Refresh")
                                    .disabled(busy)
                                    .on_click(
                                        cx.listener(|app, _, _, cx| app.update_trash(None, cx)),
                                    ),
                            )
                            .child(
                                Button::new("trash-close")
                                    .label("Done")
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.hide_library_chooser(cx);
                                        app.focus_shell(window, cx);
                                    })),
                            ),
                    )
                    .child(div().text_sm().text_color(rgb(MUTED)).child(
                        "Restored items return to their original locations in this project.",
                    ))
                    .when_some(panel.error.clone(), |view, error| {
                        view.child(div().text_sm().text_color(rgb(DANGER)).child(error))
                    })
                    .when_some(panel.notice.clone(), |view, notice| {
                        view.child(div().text_sm().text_color(rgb(ACCENT_HOVER)).child(notice))
                    })
                    .when(busy, |view| view.child("Updating Trash…"))
                    .when(
                        !busy && panel.items.is_empty() && panel.error.is_none(),
                        |view| view.child(div().py_10().child("Trash is empty.")),
                    )
                    .child(list),
            )
            .into_any_element()
    }

    pub(super) fn confirm_note_removal(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.removal_pending || self.editor.is_some() {
            return;
        }
        if !self.save_then(Leave::Remove(id.clone()), cx) {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(note) = self
            .library_state
            .snapshot()
            .and_then(|lib| lib.note_by_id(&id))
        else {
            return;
        };
        let parent = if castle_runtime::is_library_section(&note.section) {
            Route::browse(&note.section, note_directory(note))
        } else {
            Route::library_root()
        };
        let title = note.title.clone();
        let path = note.source_file.clone();
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        self.removal_pending = true;
        cx.spawn_in(window, async move |this, cx| {
            // Capture the revision before asking, so a change during confirmation is never lost.
            let reader = client.clone();
            let target = id.clone();
            let source = background
                .spawn(async move { reader.read_source(target) })
                .await;
            let prompt = this.update_in(cx, |this, window, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return None;
                }
                let source = match source {
                    Ok(source) if source.source_file == path && this.editor.is_none() => source,
                    _ => {
                        this.removal_pending = false;
                        this.show_context_feedback(
                            "The note changed. Reopen it and try again.",
                            cx,
                        );
                        return None;
                    }
                };
                let answer = window.prompt(
                    PromptLevel::Warning,
                    &format!("Move “{title}” to Trash?"),
                    Some("You can restore this note from Trash."),
                    &[
                        PromptButton::cancel("Cancel"),
                        PromptButton::new("Move to Trash"),
                    ],
                    cx,
                );
                Some((
                    answer,
                    DeleteSourceInput {
                        note_id: source.note_id,
                        source_file: source.source_file,
                        expected_revision: source.revision,
                    },
                ))
            });
            let Ok(Some((answer, input))) = prompt else {
                return;
            };
            let confirmed = answer.await.ok() == Some(1);
            let proceed = this.update_in(cx, |this, _, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return false;
                }
                if !confirmed || this.editor.is_some() {
                    this.removal_pending = false;
                    cx.notify();
                    return false;
                }
                true
            });
            if !matches!(proceed, Ok(true)) {
                return;
            }
            let result = background
                .spawn(async move { client.delete_source(input) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.removal_pending = false;
                match result {
                    Ok(_) => {
                        this.document_tabs
                            .remove(&super::document_tabs::Document::Note(id.clone()));
                        if this.route == Route::Note(id) {
                            this.navigate_with_history(
                                Navigation::Replace(Destination {
                                    route: parent,
                                    heading: None,
                                }),
                                cx,
                            );
                            this.focus_shell(window, cx);
                        }
                        this.show_context_feedback("Note moved to Trash.", cx);
                    }
                    Err(error) => this.show_context_feedback(
                        format!("Could not move note to Trash. {error:#}"),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
