use anyhow::{Result, ensure};
use castle_runtime::MoveSourceInput;
use gpui::{Context, Div, Entity, Focusable, Window, div, prelude::*, px, rgb};

use gpui_kit::component::{button::Button, input::InputState};

use super::{
    CastleApp,
    actions::SubmitLibraryEntry,
    controls::{button, form_input},
    note_editor::session::Leave,
};
use crate::{route::Route, theme::*};

#[derive(Clone, Copy)]
pub(super) enum PlacementKind {
    Move,
    Rename,
}

impl PlacementKind {
    fn label(self) -> &'static str {
        match self {
            Self::Move => "Move to…",
            Self::Rename => "Rename",
        }
    }

    fn field_label(self) -> &'static str {
        match self {
            Self::Move => "Markdown path inside the library",
            Self::Rename => "Markdown filename",
        }
    }

    fn initial_value(self, source_file: &str) -> &str {
        match self {
            Self::Move => source_file,
            Self::Rename => source_file.rsplit('/').next().unwrap_or(source_file),
        }
    }

    fn destination(self, source_file: &str, requested: &str) -> Result<String> {
        let requested = requested.trim();
        ensure!(!requested.is_empty(), "Enter a destination for this note.");
        match self {
            Self::Move => Ok(requested.to_owned()),
            Self::Rename => {
                ensure!(
                    !requested.contains(['/', '\\']),
                    "A filename cannot contain a path separator."
                );
                let directory = source_file
                    .rsplit_once('/')
                    .map_or(String::new(), |(parent, _)| format!("{parent}/"));
                let lowercase = requested.to_ascii_lowercase();
                let suffix = if lowercase.ends_with(".md") || lowercase.ends_with(".mdx") {
                    ""
                } else {
                    ".md"
                };
                Ok(format!("{directory}{requested}{suffix}"))
            }
        }
    }
}

pub(super) struct NotePlacement {
    kind: PlacementKind,
    input: Entity<InputState>,
    note_id: String,
    source_file: String,
    revision: Option<String>,
    busy: bool,
    error: Option<String>,
}

impl CastleApp {
    pub(super) fn note_placement_buttons(&self, cx: &mut Context<Self>) -> Vec<Button> {
        let Route::Note(note_id) = &self.route else {
            return Vec::new();
        };
        if self.editor.is_some()
            || self.note_placement.is_some()
            || self.library_chooser_visible
            || self.client.is_none()
            || self
                .library_state
                .snapshot()
                .and_then(|library| library.note_by_id(note_id))
                .is_none()
        {
            return Vec::new();
        }
        [PlacementKind::Move, PlacementKind::Rename]
            .into_iter()
            .map(|kind| {
                button(kind.label(), kind.label()).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.open_note_placement(kind, window, cx);
                    },
                ))
            })
            .collect()
    }

    fn open_note_placement(
        &mut self,
        kind: PlacementKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Route::Note(note_id) = &self.route else {
            return;
        };
        self.begin_note_placement(kind, note_id.clone(), window, cx);
    }

    pub(super) fn begin_note_placement(
        &mut self,
        kind: PlacementKind,
        note_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.note_placement.is_some() || self.library_creation.is_some() {
            return;
        }
        if !self.save_then(Leave::Place(kind, note_id.clone()), cx) {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(kind.field_label()));
        let input_id = input.entity_id();
        let epoch = client.epoch();
        self.note_placement = Some(NotePlacement {
            kind,
            input,
            note_id: note_id.clone(),
            source_file: String::new(),
            revision: None,
            busy: false,
            error: None,
        });
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = background
                .spawn(async move { client.read_source(note_id) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                let Some(form) = this
                    .note_placement
                    .as_mut()
                    .filter(|form| form.input.entity_id() == input_id)
                else {
                    return;
                };
                match result {
                    Ok(document) => {
                        form.source_file = document.source_file;
                        form.revision = Some(document.revision);
                        let initial = form.kind.initial_value(&form.source_file).to_owned();
                        form.input
                            .update(cx, |input, cx| input.set_value(initial, window, cx));
                        if !this.library_chooser_visible {
                            window.focus(&form.input.focus_handle(cx), cx);
                        }
                    }
                    Err(error) => form.error = Some(format!("Could not open source: {error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_note_placement(
        &self,
        form: &NotePlacement,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .bg(rgb(NAV))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(div().text_sm().child(form.kind.field_label()))
            .when(form.busy, |panel| {
                panel.child(div().text_sm().child("Saving…"))
            })
            .when(!form.busy, |panel| {
                let ready = form.revision.is_some();
                panel.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .when(ready, |row| {
                            row.child(
                                form_input(
                                    &form.input,
                                    "library-entry-name-input",
                                    form.kind.field_label(),
                                    SubmitLibraryEntry,
                                )
                                .w(px(260.)),
                            )
                        })
                        .when(!ready && form.error.is_none(), |row| {
                            row.child(div().text_sm().child("Reading source…"))
                        })
                        .child(
                            button("cancel-note-placement", "Cancel").on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.close_note_placement(window, cx);
                                },
                            )),
                        )
                        .when(ready, |row| {
                            row.child(button("submit-note-placement", form.kind.label()).on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.submit_note_placement(window, cx);
                                }),
                            ))
                        }),
                )
            })
            .when_some(form.error.as_ref(), |panel, error| {
                panel.child(div().text_color(rgb(MUTED)).text_sm().child(error.clone()))
            })
    }

    pub(super) fn close_note_placement(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.note_placement.as_ref().is_some_and(|form| !form.busy) {
            self.note_placement = None;
            if !self.library_chooser_visible {
                self.focus_shell(window, cx);
            }
            cx.notify();
        }
    }

    /// The open note was saved while its form is open.
    pub(super) fn update_note_placement(&mut self, note_id: &str, revision: &str) {
        if let Some(form) = &mut self.note_placement
            && form.note_id == note_id
            && form.revision.is_some()
        {
            form.revision = Some(revision.to_owned());
        }
    }

    #[cfg(test)]
    pub(super) fn name_note_placement(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = self.note_placement.as_ref().expect("an open form");
        form.input
            .update(cx, |input, cx| input.set_value(name.to_owned(), window, cx));
    }

    pub(super) fn submit_note_placement(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.save_then(Leave::SubmitPlacement, cx) {
            return;
        }
        let Some(form) = &mut self.note_placement else {
            return;
        };
        if form.busy || self.library_chooser_visible {
            return;
        }
        let Some(revision) = form.revision.clone() else {
            return;
        };
        let Some(client) = self.client.clone() else {
            return;
        };
        let destination = match form
            .kind
            .destination(&form.source_file, &form.input.read(cx).value())
        {
            Ok(destination) => destination,
            Err(error) => {
                form.error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        if destination == form.source_file {
            self.close_note_placement(window, cx);
            return;
        }
        let input = MoveSourceInput {
            note_id: form.note_id.clone(),
            source_file: form.source_file.clone(),
            destination_source_file: destination,
            expected_revision: revision,
        };
        form.busy = true;
        form.error = None;
        let input_id = form.input.entity_id();
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = background
                .spawn(async move { client.move_source(input) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                let Some(form) = this
                    .note_placement
                    .as_mut()
                    .filter(|form| form.input.entity_id() == input_id)
                else {
                    return;
                };
                form.busy = false;
                match result {
                    Ok(moved) => {
                        let viewing_moved_note =
                            matches!(&this.route, Route::Note(id) if id == &form.note_id);
                        this.close_note_placement(window, cx);
                        if viewing_moved_note {
                            this.navigate_with_history(
                                super::Navigation::Replace(super::route_history::Destination {
                                    route: Route::Note(moved.note_id),
                                    heading: None,
                                }),
                                cx,
                            );
                        }
                    }
                    Err(error) => {
                        form.error = Some(format!("{error:#}"));
                        if !this.library_chooser_visible {
                            window.focus(&form.input.focus_handle(cx), cx);
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_stays_in_the_current_directory() {
        assert_eq!(
            PlacementKind::Rename
                .destination("notes/work/old.md", "  New name  ")
                .unwrap(),
            "notes/work/New name.md"
        );
        assert_eq!(
            PlacementKind::Move
                .destination("notes/old.md", " wiki/new.md ")
                .unwrap(),
            "wiki/new.md"
        );
        assert!(
            PlacementKind::Rename
                .destination("notes/old.md", "../new")
                .is_err()
        );
        assert!(
            PlacementKind::Rename
                .destination("notes/old.md", "elsewhere\\new")
                .is_err()
        );
    }
}
