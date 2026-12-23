use gpui::{Context, Div, Entity, Focusable, FontWeight, Window, div, prelude::*, px, rgb};

use gpui_kit::component::{
    Disableable, Icon,
    button::Button,
    input::{InputEvent, InputState},
};

use super::{
    CastleApp,
    actions::SubmitLibraryEntry,
    controls::{button, form_input, primary_action},
    library::note_directory,
};
use crate::{route::Route, theme::*};

#[derive(Clone, Copy)]
pub(super) enum EntryKind {
    Note,
    Folder,
}

impl EntryKind {
    fn new_label(self) -> &'static str {
        match self {
            Self::Note => "New note",
            Self::Folder => "New folder",
        }
    }

    fn create_label(self) -> &'static str {
        match self {
            Self::Note => "Create note",
            Self::Folder => "Create folder",
        }
    }
}

pub(super) struct LibraryCreation {
    kind: EntryKind,
    directory: String,
    input: Entity<InputState>,
    busy: bool,
    error: Option<String>,
}

impl CastleApp {
    /// The same actions are available from a list row and an open note.
    pub(super) fn library_entry_form(&self, cx: &mut Context<Self>) -> Option<Div> {
        if let Some(form) = &self.library_creation {
            return Some(self.render_library_creation(form, cx));
        }
        self.note_placement
            .as_ref()
            .map(|form| self.render_note_placement(form, cx))
    }

    pub(super) fn library_entry_input(
        &self,
        input: &Entity<InputState>,
        label: &'static str,
    ) -> Div {
        form_input(input, "library-entry-name-input", label, SubmitLibraryEntry)
            .debug_selector(|| "library-entry-name-input".into())
            .when(self.metrics().controls_fill_width, |field| field.flex_1())
            .when(!self.metrics().controls_fill_width, |field| {
                field.w(px(260.))
            })
    }

    pub(super) fn library_creation_directory(&self, route: &Route) -> Option<String> {
        let Route::Library {
            section: Some(section),
            directory,
        } = route
        else {
            return None;
        };
        let library = self.library_state.snapshot()?;
        library.section(section)?;
        if let Some((_, parent)) = directory.split_last()
            && !library
                .folders_in_directory(section, parent)
                .into_iter()
                .any(|index| library.folders[index].directory == *directory)
        {
            return None;
        }
        Some(
            std::iter::once(section.as_str())
                .chain(directory.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join("/"),
        )
    }

    /// Use the current folder when possible, including the parent of an open
    /// note. Elsewhere, prefer Notes over a project-specific collection.
    pub(super) fn new_note_directory(&self) -> Option<String> {
        if let Route::Library {
            section: Some(_), ..
        } = self.route
        {
            return self.library_creation_directory(&self.route);
        }
        let library = self.library_state.snapshot()?;
        if let Route::Note(id) = &self.route
            && let Some(note) = library.note_by_id(id)
            && let Some(parent) =
                self.library_creation_directory(&Route::browse(&note.section, note_directory(note)))
        {
            return Some(parent);
        }
        library
            .sections
            .iter()
            .filter(|section| castle_runtime::is_library_section(&section.id))
            .min_by_key(|section| section.id != "notes")
            .map(|section| section.id.clone())
    }

    /// Whether a note can be created from the current page.
    pub(super) fn can_create_library_entry(&self) -> bool {
        !self.library_chooser_visible
            && self.library_creation.is_none()
            && self.note_placement.is_none()
            && self.client.is_some()
            && !self.switching_library
            && self.new_note_directory().is_some()
    }

    pub(super) fn library_creation_buttons(&self, cx: &mut Context<Self>) -> Vec<Button> {
        if !self.policy().library_creation_buttons || !self.can_create_library_entry() {
            return Vec::new();
        }
        [EntryKind::Note, EntryKind::Folder]
            .into_iter()
            .filter(|kind| {
                matches!(kind, EntryKind::Note)
                    || self.library_creation_directory(&self.route).is_some()
            })
            .map(|kind| {
                let label = kind.new_label();
                let action = match kind {
                    EntryKind::Note => {
                        primary_action(label, label, cx).icon(Icon::default().path("16/small-plus"))
                    }
                    EntryKind::Folder => button(label, label),
                };
                action.on_click(cx.listener(move |this, _, window, cx| {
                    this.open_library_creation(kind, window, cx);
                }))
            })
            .collect()
    }

    pub(super) fn open_library_creation(
        &mut self,
        kind: EntryKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_library_creation_at(kind, &self.route.clone(), window, cx);
    }

    pub(super) fn open_library_creation_at(
        &mut self,
        kind: EntryKind,
        route: &Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.library_creation.is_some() || self.note_placement.is_some() || self.client.is_none()
        {
            return;
        }
        let directory = if matches!(kind, EntryKind::Note) && route == &self.route {
            self.new_note_directory()
        } else {
            self.library_creation_directory(route)
        };
        let Some(directory) = directory else {
            return;
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(match kind {
                EntryKind::Note => "Note title",
                EntryKind::Folder => "project_notes",
            })
        });
        cx.subscribe(&input, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        window.focus(&input.focus_handle(cx), cx);
        self.library_creation = Some(LibraryCreation {
            kind,
            directory,
            input,
            busy: false,
            error: None,
        });
        cx.notify();
    }

    pub(super) fn render_library_creation(
        &self,
        form: &LibraryCreation,
        cx: &mut Context<Self>,
    ) -> Div {
        let enabled = !form.input.read(cx).value().trim().is_empty();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .bg(rgb(NAV))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex()
                    .items_center()
                    .child(form.kind.new_label())
                    .child(
                        div()
                            .ml_2()
                            .text_xs()
                            .font_weight(FontWeight::NORMAL)
                            .text_color(rgb(MUTED))
                            .child(format!("in {}", form.directory)),
                    ),
            )
            .when(form.busy, |form| {
                form.child(div().text_sm().child("Creating…"))
            })
            .when(!form.busy, |panel| {
                panel.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(self.library_entry_input(&form.input, form.kind.new_label()))
                        .child(
                            button("cancel-library-creation", "Cancel").on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.cancel_library_creation(window, cx);
                                },
                            )),
                        )
                        .child(
                            primary_action("submit-library-creation", form.kind.create_label(), cx)
                                .disabled(!enabled)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit_library_entry(&SubmitLibraryEntry, window, cx);
                                })),
                        ),
                )
            })
            .when_some(form.error.as_ref(), |panel, error| {
                panel.child(div().text_sm().text_color(rgb(MUTED)).child(error.clone()))
            })
    }

    pub(super) fn cancel_library_creation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .library_creation
            .as_ref()
            .is_some_and(|form| !form.busy)
        {
            self.library_creation = None;
            self.focus_shell(window, cx);
            cx.notify();
        }
    }

    pub(super) fn submit_library_entry(
        &mut self,
        _: &SubmitLibraryEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.note_placement.is_some() {
            self.submit_note_placement(window, cx);
            return;
        }
        let Some(form) = &mut self.library_creation else {
            return;
        };
        if form.busy || self.library_chooser_visible {
            return;
        }
        let Some(client) = self.client.clone() else {
            return;
        };
        let name = form.input.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return;
        }
        form.busy = true;
        form.error = None;
        let kind = form.kind;
        let directory = form.directory.clone();
        let input_id = form.input.entity_id();
        let epoch = client.epoch();
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = background
                .spawn(async move {
                    match kind {
                        EntryKind::Note => client
                            .create_titled_note(directory, name)
                            .map(|note| Some(note.note_id)),
                        EntryKind::Folder => {
                            client.create_named_folder(directory, name).map(|_| None)
                        }
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                let Some(form) = this
                    .library_creation
                    .as_mut()
                    .filter(|form| form.input.entity_id() == input_id)
                else {
                    return;
                };
                match result {
                    Ok(note) => {
                        this.library_creation = None;
                        if !this.library_chooser_visible {
                            this.focus_shell(window, cx);
                            if let Some(id) = note {
                                this.open_created_note(id, cx);
                            }
                        }
                    }
                    Err(error) => {
                        form.busy = false;
                        form.error = Some(format!("{error:#}"));
                        if !this.library_chooser_visible {
                            window.focus(&form.input.focus_handle(cx), cx);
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
