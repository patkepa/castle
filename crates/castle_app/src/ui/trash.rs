use castle_runtime::{DeleteSourceInput, TrashItem};
use chrono::{DateTime, Local};
use gpui::{
    AnyElement, Context, FontWeight, PromptButton, PromptLevel, Window, div, prelude::*, px, rgb,
};
use gpui_kit::component::Disableable;

use super::{
    CastleApp,
    controls::{choice_button, compact_button},
    icons::icon,
    library::note_directory,
    note_editor::session::Leave,
    route_history::{Destination, Navigation},
    sentence::day,
};
use crate::{route::Route, theme::*};

/// What something in the trash is called.
fn name(item: &TrashItem) -> String {
    let file = || item.original_path.rsplit('/').next().unwrap_or_default();
    item.title.clone().unwrap_or_else(|| file().to_owned())
}

/// Where something was and when it went into the trash.
fn whereabouts(item: &TrashItem, now: DateTime<Local>) -> String {
    let path = &item.original_path;
    let Some(time) = DateTime::from_timestamp_millis(item.deleted_ms) else {
        return format!("Was at {path}");
    };
    let time = time.with_timezone(&Local);
    let day = day(time.date_naive(), now.date_naive());
    format!("Was at {path}, deleted {day} at {}", time.format("%-H:%M"))
}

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
        let empty = panel.items.is_empty();
        let about = match (&panel.error, &panel.notice) {
            (Some(error), _) => div().text_color(rgb(DANGER)).child(error.clone()),
            (_, Some(notice)) => div().text_color(rgb(TEXT)).child(notice.clone()),
            _ if busy => div().child("Looking through the Trash…"),
            _ if empty => div().child("Nothing is in the Trash."),
            _ => div().child("Things you restore go back to where they were."),
        };
        let tools = [
            choice_button("trash-refresh", "Refresh", false, cx)
                .disabled(busy)
                .on_click(cx.listener(|app, _, _, cx| app.update_trash(None, cx))),
            choice_button("trash-close", "Done", true, cx).on_click(cx.listener(
                |app, _, window, cx| {
                    app.hide_library_chooser(cx);
                    app.focus_shell(window, cx);
                },
            )),
        ];
        let now = Local::now();
        let rows = panel.items.iter().enumerate().map(|(index, item)| {
            let glyph = if item.folder {
                "folder-open"
            } else {
                "document"
            };
            let item = item.clone();
            self.detail_row(format!("trash-item-{index}"))
                .min_h(px(54.))
                .child(icon(glyph, 16, MUTED))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(TEXT))
                                .child(name(&item)),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.5))
                                .line_height(px(18.))
                                .text_color(rgb(MUTED))
                                .child(whereabouts(&item, now)),
                        ),
                )
                .child(
                    compact_button(("restore-trash", index), "Restore", false)
                        .h(px(28.))
                        .disabled(busy)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.update_trash(Some(item.clone()), cx)
                        })),
                )
        });
        self.room("trash-items", "Trash", about, tools, div().children(rows))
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
        let person = note.section == "people";
        if person && self.people_has_editor() {
            return;
        }
        // The snapshot may already have dropped this node when the write finishes.
        let person_id = if person {
            self.person_node_id(&id)
        } else {
            None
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
                    Some(if person {
                        "This removes the person from People. You can restore their profile from Trash."
                    } else {
                        "You can restore this note from Trash."
                    }),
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
                        if let Some(person_id) = &person_id {
                            this.person_removed(person_id);
                            this.document_tabs.remove(&super::document_tabs::Document::Person(id.clone()));
                        }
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
                        this.show_context_feedback(if person {
                            "Person moved to Trash."
                        } else {
                            "Note moved to Trash."
                        }, cx);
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

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeDelta;

    #[test]
    fn things_in_the_trash_say_where_they_were_and_when_they_went() {
        let now = Local::now();
        let mut item = TrashItem {
            id: "1".into(),
            title: None,
            original_path: "projects/old idea.md".into(),
            deleted_ms: (now - TimeDelta::days(1)).timestamp_millis(),
            folder: false,
        };
        let time = (now - TimeDelta::days(1)).format("%-H:%M");
        assert_eq!(name(&item), "old idea.md");
        assert_eq!(
            whereabouts(&item, now),
            format!("Was at projects/old idea.md, deleted yesterday at {time}")
        );
        item.title = Some("Old idea".into());
        assert_eq!(name(&item), "Old idea");
    }
}
