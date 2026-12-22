use anyhow::Result;
use castle_runtime::{
    AppSnapshot, CastleCreation, LibraryClient, UpdateViewPreference, locale_compare,
};
use gpui::{Context, Div, Focusable, Window, div, prelude::*, px, rgb};
use gpui_kit::component::input::{AnyInputState, Enter, InputState, Textarea, TextareaState};

use super::results::{PaletteTarget, ResultRow};
use crate::{
    route::Route,
    theme::*,
    ui::{
        CastleApp,
        actions::{OpenSearchResult, ToggleSearchPalette},
        controls::{button, form_input},
        library::{note_directory, title_case},
        phone::PhoneTab,
    },
};

#[derive(Clone, PartialEq, Eq)]
pub(super) enum PaletteAction {
    CaptureStash,
    CreateTask,
    CreateEvent,
    CreatePerson,
    NewFolderNote { parent: String, label: String },
    TodayJournal,
    ToggleSidebar,
    ToggleOutline,
}

impl PaletteAction {
    fn label(&self, app: &CastleApp) -> &'static str {
        match self {
            Self::CaptureStash => "Capture to Stash",
            Self::CreateTask => "Create task",
            Self::CreateEvent => "Create event",
            Self::CreatePerson => "Create person",
            Self::NewFolderNote { .. } => "New note in current folder",
            Self::TodayJournal => "Open today’s journal",
            Self::ToggleSidebar if !app.sidebar_visible() => "Show sidebar",
            Self::ToggleSidebar => "Hide sidebar",
            Self::ToggleOutline if app.library_state.preferences().table_of_contents => {
                "Hide On this page panel"
            }
            Self::ToggleOutline => "Show On this page panel",
        }
    }

    fn description(&self) -> String {
        match self {
            Self::CaptureStash => "Save a thought or link without leaving your current view.",
            Self::CreateTask => "Create a personal task and open Tasks.",
            Self::CreateEvent => "Create a one-hour event today and open Calendar.",
            Self::CreatePerson => "Create a minimal person record in People.",
            Self::NewFolderNote { label, .. } => return format!("Create Markdown in {label}."),
            Self::TodayJournal => "Open or create the journal entry for today.",
            Self::ToggleSidebar => "Toggle the sidebar in this app.",
            Self::ToggleOutline => "Toggle the note outline panel.",
        }
        .into()
    }

    fn keywords(&self) -> &'static str {
        match self {
            Self::CaptureStash => "quick capture stash inbox thought link",
            Self::CreateTask => "new task todo work",
            Self::CreateEvent => "new event calendar meeting appointment",
            Self::CreatePerson => "new person people contact relationship",
            Self::NewFolderNote { .. } => "create note markdown current folder library",
            Self::TodayJournal => "today journal diary daily note",
            Self::ToggleSidebar => "toggle panel sidebar interface",
            Self::ToggleOutline => "toggle panel outline contents interface",
        }
    }

    fn input(&self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::CaptureStash => Some(("Text to capture", "Add to Stash")),
            Self::CreateTask => Some(("Task title", "Create task")),
            Self::CreateEvent => Some(("Event title", "Create event")),
            Self::CreatePerson => Some(("Person name", "Create person")),
            Self::NewFolderNote { .. } => Some(("Note title", "Create note")),
            Self::TodayJournal | Self::ToggleSidebar | Self::ToggleOutline => None,
        }
    }

    fn run(self, value: String, client: &LibraryClient) -> Result<Outcome> {
        let destination = match self {
            Self::CaptureStash => (CastleCreation::CaptureStash(value), None),
            Self::CreateTask => (CastleCreation::CreateTask(value), Some(Route::Tasks)),
            Self::CreateEvent => {
                let result = client.run_creation_action(CastleCreation::CreateEvent(value))?;
                return Ok(Outcome::Open(Route::Calendar {
                    date: result.event_date,
                    event: None,
                }));
            }
            Self::CreatePerson => {
                let result =
                    client.run_creation_action(CastleCreation::CreatePerson(value.clone()))?;
                return Ok(Outcome::Person {
                    id: result.note_id,
                    name: value,
                });
            }
            Self::NewFolderNote { parent, .. } => {
                client.create_titled_note(parent, value)?;
                return Ok(Outcome::Stay);
            }
            Self::TodayJournal => {
                let result = client.run_creation_action(CastleCreation::OpenTodayJournal)?;
                return Ok(Outcome::Open(Route::Note(result.note_id)));
            }
            Self::ToggleSidebar | Self::ToggleOutline => {
                unreachable!("view settings run on the UI thread")
            }
        };
        client.run_creation_action(destination.0)?;
        Ok(destination.1.map_or(Outcome::Stay, Outcome::Open))
    }
}

/// Where a finished action leaves the user.
enum Outcome {
    Stay,
    Open(Route),
    /// A new person record, whose id is also its note's.
    Person {
        id: String,
        name: String,
    },
}

pub(super) struct ActiveAction {
    action: PaletteAction,
    input: Option<AnyInputState>,
    busy: bool,
    error: Option<String>,
}

impl ActiveAction {
    pub(super) fn is_busy(&self) -> bool {
        self.busy
    }

    pub(super) fn input_entity(&self) -> Option<&AnyInputState> {
        self.input.as_ref()
    }
}

impl CastleApp {
    pub(super) fn palette_action_rows(&self, library: &AppSnapshot, query: &str) -> Vec<ResultRow> {
        let mut actions = vec![
            PaletteAction::CaptureStash,
            PaletteAction::CreateTask,
            PaletteAction::CreateEvent,
            PaletteAction::CreatePerson,
        ];
        if let Some(action) = self.current_folder_action(library) {
            actions.push(action);
        }
        actions.push(PaletteAction::TodayJournal);
        if self.sidebar_app().is_some() {
            actions.push(PaletteAction::ToggleSidebar);
        }
        actions.push(PaletteAction::ToggleOutline);
        let normalized = query.to_lowercase();
        let mut rows = actions
            .into_iter()
            .filter_map(|action| {
                let label = action.label(self);
                let detail = action.description();
                let lower = label.to_lowercase();
                let searchable = format!("{lower} {} {}", detail.to_lowercase(), action.keywords());
                let score = action_score(&lower, &searchable, &normalized)?;
                Some((
                    score,
                    ResultRow {
                        label: label.to_owned(),
                        detail,
                        target: PaletteTarget::Action(action),
                    },
                ))
            })
            .collect::<Vec<_>>();
        if !normalized.is_empty() {
            rows.sort_by(|(left_score, left), (right_score, right)| {
                right_score
                    .cmp(left_score)
                    .then_with(|| locale_compare(&left.label, &right.label))
            });
        }
        rows.into_iter().map(|(_, row)| row).collect()
    }

    fn current_folder_action(&self, library: &AppSnapshot) -> Option<PaletteAction> {
        let (section, directory) = match &self.route {
            Route::Library {
                section: Some(section),
                directory,
            } => (section, directory.clone()),
            Route::Note(id) => {
                let note = library.note_by_id(id)?;
                (&note.section, note_directory(note))
            }
            _ => return None,
        };
        let section_label = &library.section(section)?.label;
        let parent = std::iter::once(section.as_str())
            .chain(directory.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join("/");
        let label = std::iter::once(section_label.clone())
            .chain(directory.iter().map(|name| title_case(name)))
            .collect::<Vec<_>>()
            .join(" / ");
        Some(PaletteAction::NewFolderNote { parent, label })
    }

    /// Opens the palette straight to "Create person", as the iPhone People
    /// tab's orb does.
    pub(in crate::ui) fn start_creating_person(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.search_palette.is_none() {
            self.toggle_search_palette(&ToggleSearchPalette, window, cx);
        }
        self.select_palette_action(PaletteAction::CreatePerson, window, cx);
    }

    pub(super) fn select_palette_action(
        &mut self,
        action: PaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            PaletteAction::ToggleSidebar => self.toggle_sidebar(cx),
            PaletteAction::ToggleOutline => {
                self.update_preference(UpdateViewPreference::ToggleTableOfContents, cx);
            }
            _ => return self.begin_palette_action(action, window, cx),
        }
        self.close_search_palette(window, cx);
    }

    fn begin_palette_action(
        &mut self,
        action: PaletteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(palette) = self.search_palette.as_mut() else {
            return;
        };
        let input = action.input().map(|(label, _)| {
            let input: AnyInputState = if matches!(action, PaletteAction::CaptureStash) {
                cx.new(|cx| TextareaState::new(window, cx).placeholder(label))
                    .into()
            } else {
                cx.new(|cx| InputState::new(window, cx).placeholder(label))
                    .into()
            };
            window.focus(&input.focus_handle(cx), cx);
            input
        });
        let requires_input = input.is_some();
        palette.revision += 1;
        palette.active_action = Some(ActiveAction {
            action,
            input,
            busy: false,
            error: None,
        });
        if !requires_input {
            self.execute_palette_action(window, cx);
        }
        cx.notify();
    }

    pub(super) fn execute_palette_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let Some(palette) = &mut self.search_palette else {
            return;
        };
        let Some(active) = &mut palette.active_action else {
            return;
        };
        if active.busy {
            return;
        }
        let value = active
            .input
            .as_ref()
            .map(|input| input.value(cx).trim().to_owned());
        if value.as_ref().is_some_and(String::is_empty) {
            return;
        }
        active.busy = true;
        active.error = None;
        let action = active.action.clone();
        let epoch = client.epoch();
        let input_id = palette.input.entity_id();
        let revision = palette.revision;
        let background = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = background
                .spawn(async move { action.run(value.unwrap_or_default(), &client) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                let Some(active) = this
                    .search_palette
                    .as_mut()
                    .filter(|palette| {
                        palette.input.entity_id() == input_id && palette.revision == revision
                    })
                    .and_then(|palette| palette.active_action.as_mut())
                else {
                    return;
                };
                active.busy = false;
                match result {
                    Ok(outcome) => {
                        this.close_search_palette(window, cx);
                        let route = match outcome {
                            Outcome::Stay => None,
                            Outcome::Open(route) => Some(route),
                            // The iPhone stays in People, filling in the
                            // new profile.
                            Outcome::Person { id, name } if this.on_phone() => {
                                this.select_phone_tab(PhoneTab::People, cx);
                                this.open_person_editor(id, name, window, cx);
                                None
                            }
                            Outcome::Person { .. } => Some(Route::RelationshipGraph),
                        };
                        if let Some(route) = route {
                            let previous = this.route.clone();
                            this.navigate(route, cx);
                            if this.route != previous {
                                this.focus_shell(window, cx);
                            }
                        }
                    }
                    Err(error) => {
                        active.error = Some(format!("{error:#}"));
                        if let Some(input) = &active.input {
                            window.focus(&input.focus_handle(cx), cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_active_palette_action(
        &self,
        active: &ActiveAction,
        cx: &mut Context<Self>,
    ) -> Div {
        let label = active.action.label(self);
        let submit_label = active.action.input().map_or(label, |(_, submit)| submit);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .child(div().text_sm().child(label))
            .when(active.busy, |form| {
                form.child(div().text_sm().text_color(rgb(MUTED)).child("Working…"))
            })
            .when(!active.busy, |form| {
                form.when_some(active.input.as_ref(), |form, input| {
                    let prompt = active.action.input().map_or(label, |(prompt, _)| prompt);
                    match input {
                        AnyInputState::Textarea(input) => form.child(
                            div()
                                .key_context("CastleTextInput")
                                .on_action(cx.listener(|this, _: &Enter, window, cx| {
                                    this.execute_palette_action(window, cx)
                                }))
                                .child(
                                    Textarea::new(input)
                                        .aria_label(prompt)
                                        .h(px(160.))
                                        .bg(rgb(PANEL)),
                                ),
                        ),
                        AnyInputState::Input(input) => form.child(form_input(
                            input,
                            "palette-action-input",
                            prompt,
                            OpenSearchResult,
                        )),
                        _ => form,
                    }
                })
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(button("back-to-palette", "Back").on_click(cx.listener(
                            |this, _, window, cx| {
                                if let Some(palette) = &mut this.search_palette {
                                    palette.active_action = None;
                                    window.focus(&palette.input.focus_handle(cx), cx);
                                    this.refresh_palette_search(cx);
                                }
                            },
                        )))
                        .child(
                            button("run-castle-action", submit_label).on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.execute_palette_action(window, cx);
                                },
                            )),
                        ),
                )
            })
            .when_some(active.error.as_ref(), |form, error| {
                form.child(div().text_sm().text_color(rgb(MUTED)).child(error.clone()))
            })
    }
}

fn action_score(label: &str, searchable: &str, query: &str) -> Option<usize> {
    if query.is_empty() {
        return Some(0);
    }
    let tokens = query.split_whitespace().collect::<Vec<_>>();
    if !tokens.iter().all(|token| searchable.contains(token)) {
        return None;
    }
    Some(if label == query {
        300
    } else if label.starts_with(query) {
        200
    } else if label.contains(query) {
        100
    } else {
        tokens
            .iter()
            .map(|token| if label.contains(token) { 20 } else { 5 })
            .sum()
    })
}
