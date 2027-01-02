use gpui::{Context, Div, Entity, Focusable, FontWeight, Window, div, prelude::*, px, rgb};

use gpui_kit::component::{
    Disableable,
    input::{InputEvent, InputState},
    menu::DropdownMenu,
};

use super::{
    CastleApp,
    actions::SubmitLibraryEntry,
    controls::{button, choice_button, form_input, primary_action},
    library::note_directory,
};
use crate::{route::Route, theme::*};

#[derive(Clone, Copy)]
pub(super) enum EntryKind {
    Note,
    Folder,
}

impl EntryKind {
    pub(super) const ALL: [Self; 2] = [Self::Note, Self::Folder];

    pub(super) fn new_label(self) -> &'static str {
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
    pub(super) fn library_entry_form(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.on_phone()
            && let Some(form) = &self.library_creation
        {
            return Some(self.render_library_creation(form, window, cx));
        }
        self.note_placement
            .as_ref()
            .map(|form| self.render_note_placement(form, window, cx))
    }

    pub(super) fn library_dialog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::base::Dialog> {
        let form = self.library_creation.as_ref()?;
        if self.on_phone() || !self.can_navigate_from_shell() {
            return None;
        }
        let panel = super::panel::creation_panel("library-create-dialog", 480., window)
            .on_action(cx.listener(Self::submit_library_entry))
            .on_action(cx.listener(|this, _: &super::actions::Cancel, window, cx| {
                this.cancel_library_creation(window, cx)
            }))
            .child(self.render_library_creation(form, window, cx));
        let app = cx.weak_entity();
        Some(
            self.modal(form.kind.new_label(), panel, cx)
                .close_on_backdrop_press(!form.busy && form.input.read(cx).value().is_empty())
                .on_open_change(move |open, reason, window, cx| {
                    if !open {
                        let _ = app.update(cx, |this, cx| match reason {
                            gpui_kit::base::DialogChangeReason::Confirm => {
                                this.submit_library_entry(&SubmitLibraryEntry, window, cx)
                            }
                            _ => this.cancel_library_creation(window, cx),
                        });
                    }
                }),
        )
    }

    pub(super) fn library_entry_panel(&self) -> Div {
        if self.on_phone() {
            return div()
                .flex()
                .flex_col()
                .gap_2()
                .px_4()
                .py_3()
                .bg(rgb(NAV))
                .border_b_1()
                .border_color(rgb(LINE));
        }
        self.brick
            .slab()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(14.))
            .text_size(px(UI_SIZE))
            .line_height(px(UI_LINE))
    }

    pub(super) fn library_entry_action(
        &self,
        id: &'static str,
        label: &'static str,
        submit: bool,
        cx: &gpui::App,
    ) -> gpui_kit::component::button::Button {
        if !self.on_phone() {
            self.page_button(id, label, submit, cx)
        } else if submit {
            primary_action(id, label, cx)
        } else {
            button(id, label)
        }
    }

    pub(super) fn library_entry_input(
        &self,
        input: &Entity<InputState>,
        label: &'static str,
        window: &Window,
        cx: &gpui::App,
    ) -> Div {
        form_input(input, "library-entry-name-input", label, SubmitLibraryEntry)
            .debug_selector(|| "library-entry-name-input".into())
            .when(!self.on_phone(), |field| {
                field.children(self.brick.cursor(input, 19., window, cx))
            })
            .map(|field| {
                if self.on_phone() && !self.metrics().controls_fill_width {
                    field.w(px(260.))
                } else {
                    field.flex_1()
                }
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

    /// Folders made on Home or in Collections start a collection. Notes still
    /// need a parent, so prefer Notes when no collection is open.
    pub(super) fn new_entry_directory(&self, route: &Route, kind: EntryKind) -> Option<String> {
        let library = self.library_state.snapshot()?;
        if matches!(kind, EntryKind::Folder)
            && (route == &Route::library_root() || *route == Route::Collections)
        {
            return Some(String::new());
        }
        if let Route::Library {
            section: Some(_), ..
        } = route
        {
            return self.library_creation_directory(route);
        }
        if let Route::Note(id) = route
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

    /// Whether an entry can be created from the current page.
    pub(super) fn can_create_library_entry(&self, kind: EntryKind) -> bool {
        !self.library_chooser_visible
            && self.library_creation.is_none()
            && self.note_placement.is_none()
            && self.client.is_some()
            && !self.switching_library
            && self.new_entry_directory(&self.route, kind).is_some()
    }

    pub(super) fn library_add_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.policy().library_creation_buttons
            || !self.can_create_library_entry(EntryKind::Folder)
        {
            return None;
        }
        let dropdown = self.dropdown();
        let can_create_note = self.can_create_library_entry(EntryKind::Note);
        let app = cx.weak_entity();
        Some(
            choice_button("library-add", "Add", true, cx)
                .debug_selector(|| "library-add".into())
                .dropdown_menu(move |menu, window, _| {
                    let mut menu = dropdown.menu(menu, window);
                    for kind in EntryKind::ALL {
                        if matches!(kind, EntryKind::Note) && !can_create_note {
                            continue;
                        }
                        let app = app.clone();
                        menu = menu.item(dropdown.item(kind.new_label()).on_click(
                            move |_, window, cx| {
                                let _ = app.update(cx, |view, cx| {
                                    view.open_library_creation(kind, window, cx)
                                });
                            },
                        ));
                    }
                    menu
                }),
        )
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
        let Some(directory) = self.new_entry_directory(route, kind) else {
            return;
        };
        self.close_sidebar_overlay(cx);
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
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let enabled = !form.input.read(cx).value().trim().is_empty();
        let panel = if self.on_phone() {
            self.library_entry_panel()
        } else {
            div().flex().flex_col().gap(px(14.)).min_h_0()
        };
        panel
            .child(
                div()
                    .font_family(HEAD_FONT)
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex()
                    .items_center()
                    .child(form.kind.new_label())
                    .child(
                        div()
                            .ml_2()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_weight(FontWeight::NORMAL)
                            .text_color(rgb(MUTED))
                            .child(if form.directory.is_empty() {
                                "in Library".to_owned()
                            } else {
                                format!("in {}", form.directory)
                            }),
                    ),
            )
            .when(form.busy, |form| {
                form.child(div().text_sm().child("Creating…"))
            })
            .when(!form.busy, |panel| {
                panel.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .justify_end()
                        .items_center()
                        .gap_2()
                        .child(
                            self.library_entry_input(
                                &form.input,
                                form.kind.new_label(),
                                window,
                                cx,
                            )
                            .flex_none()
                            .w_full()
                            .mb(px(6.)),
                        )
                        .child(
                            self.library_entry_action(
                                "cancel-library-creation",
                                "Cancel",
                                false,
                                cx,
                            )
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.cancel_library_creation(window, cx);
                                },
                            )),
                        )
                        .child(
                            self.library_entry_action(
                                "submit-library-creation",
                                form.kind.create_label(),
                                true,
                                cx,
                            )
                            .disabled(!enabled)
                            .when(!enabled && !self.on_phone(), |button| button.opacity(0.55))
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.submit_library_entry(&SubmitLibraryEntry, window, cx);
                                },
                            )),
                        ),
                )
            })
            .when_some(form.error.as_ref(), |panel, error| {
                panel.child(div().text_sm().text_color(rgb(DANGER)).child(error.clone()))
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
                            .map(|note| note.note_id),
                        EntryKind::Folder => client
                            .create_named_folder(directory, name)
                            .map(|folder| folder.source_directory),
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
                    Ok(created) => {
                        this.library_creation = None;
                        if !this.library_chooser_visible {
                            this.focus_shell(window, cx);
                            match kind {
                                EntryKind::Note => this.open_created_note(created, cx),
                                EntryKind::Folder => this.reveal_created_folder(&created, cx),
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

    fn reveal_created_folder(&mut self, path: &str, cx: &mut Context<Self>) {
        let mut parts = path.split('/');
        let Some(section) = parts.next() else { return };
        let directory = parts.map(str::to_owned).collect::<Vec<_>>();
        let parent = match directory.split_last() {
            Some((_, parent)) => Route::browse(section, parent.to_vec()),
            None if self.route == Route::Collections => Route::Collections,
            None => Route::library_root(),
        };
        if self.route != parent {
            self.navigate(parent.clone(), cx);
            if self.route != parent {
                return;
            }
        }
        self.exit_library_playlist(cx);
        self.library_filter.clear();
        self.search_input.update(cx, |input, cx| input.clear(cx));
        self.pending_library_folder = Some(Route::browse(section, directory));
        self.select_created_folder(cx);
    }

    /// The command reply and the new snapshot reach the window independently.
    pub(super) fn select_created_folder(&mut self, cx: &mut Context<Self>) {
        let Some(target) = &self.pending_library_folder else {
            return;
        };
        if self.shows_home() {
            // A new collection may be beyond the preview on Home.
            if self.library_creation_directory(target).is_some() {
                let target = target.clone();
                self.pending_library_folder = None;
                self.navigate(target, cx);
            }
            return;
        }
        if let Some(index) = self
            .selectable_library_routes(cx)
            .iter()
            .position(|route| route == target)
        {
            self.pending_library_folder = None;
            self.select_library_item(index, cx);
        }
    }
}
