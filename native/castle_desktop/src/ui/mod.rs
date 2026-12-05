mod actions;
mod ai_chat;
pub(crate) mod app_menu;
mod calendar;
mod canvas;
pub(crate) use canvas::CanvasTextRaster;
mod cloud;
mod editor;
mod file_dialog;
mod focus_regions;
mod folder_removal;
mod haptics;
mod home;
pub(crate) mod icons;
mod knowledge_insights;
mod library;
mod library_context;
mod library_creation;
mod markdown;
mod markdown_help;
mod media;
mod note_navigation;
mod note_placement;
mod notes;
pub(crate) mod open_request;
mod people;
mod phone;
mod playback;
mod playlists;
mod preferences;
mod route_history;
mod search_palette;
mod sheets;
mod shell;
mod stash;
mod surface_touch;
mod tasks;
mod text_input;
mod view_settings;

use std::{
    ops::Range,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc::Receiver},
};

use castle_desktop::{RunningLibrary, SessionLauncher};
use castle_runtime::{
    AppSnapshot, CatalogNote, LibraryClient, LibraryFolder, LibrarySession, RecentLibrary,
    RuntimeEvent, SectionSummary,
};
use gpui::{
    AnyElement, Context, Entity, FocusHandle, Focusable, FontWeight, IntoElement,
    PathPromptOptions, ScrollHandle, ScrollStrategy, SharedString, Task, UniformListScrollHandle,
    Window, div, prelude::*, px, rgb, uniform_list,
};

use crate::{library_state::LibraryState, route::Route, theme::*};
use actions::FocusSearch;
use icons::icon;
use library::*;
use route_history::{Navigation, RouteHistory};
use text_input::{TextInput, TextInputKind};

pub(crate) fn bind_keys(cx: &mut gpui::App) {
    actions::bind_keys(cx);
    text_input::bind_keys(cx);
    ai_chat::bind_composer_keys(cx);
}

#[cfg(test)]
fn import_test_project(folder: &std::path::Path) -> std::path::PathBuf {
    let project = folder.with_extension("castle");
    castle_runtime::import_project(folder, &project).unwrap();
    project
}

pub struct CastleApp {
    launcher: SessionLauncher,
    session: Option<LibrarySession>,
    client: Option<LibraryClient>,
    library_state: LibraryState,
    recent_libraries: Vec<RecentLibrary>,
    library_notice: Option<String>,
    library_chooser_visible: bool,
    cloud: Option<cloud::CloudPanel>,
    cloud_label: String,
    cloud_tasks: Vec<String>,
    cloud_reviews: Vec<castle_runtime::CloudConflict>,
    cloud_endpoint: Option<String>,
    cloud_project: Option<String>,
    chooser_open: bool,
    switching_library: bool,
    route: Route,
    desktop_history: RouteHistory,
    phone: Option<phone::PhoneNavigation>,
    shortcut_collection: Option<String>,
    note_history: note_navigation::NoteHistory,
    note_history_open: bool,
    note_placement: Option<note_placement::NotePlacement>,
    note_scroll: ScrollHandle,
    pending_heading: Option<String>,
    pending_open: Option<open_request::OpenRequest>,
    library_creation: Option<library_creation::LibraryCreation>,
    library_context: Option<library_context::LibraryContextMenu>,
    library_context_focus: FocusHandle,
    library_context_feedback: Option<&'static str>,
    library_context_timer: Option<Task<()>>,
    folder_removal_pending: bool,
    folder_removal_error: Option<String>,
    search_input: Entity<TextInput>,
    search_palette: Option<search_palette::SearchPalette>,
    /// The iPhone Search tab's field and results.
    phone_search: Option<phone::PhoneSearch>,
    search_diagnostics: search_palette::diagnostics::SearchDiagnostics,
    view_settings: view_settings::ViewSettings,
    ai_chat: ai_chat::AiChat,
    knowledge_insights: knowledge_insights::InsightsState,
    search_index_update: Option<Task<()>>,
    editor: Option<editor::NoteEditor>,
    allow_close: bool,
    close_prompt_open: bool,
    shell_focus: FocusHandle,
    focus_regions: focus_regions::FocusRegions,
    library_selection: usize,
    library_scroll: UniformListScrollHandle,
    task_search_input: Entity<TextInput>,
    task_list_focus: FocusHandle,
    tasks: tasks::TasksState,
    calendar: calendar::CalendarState,
    canvas: canvas::CanvasState,
    sheets: sheets::SheetsState,
    playlists: playlists::PlaylistsState,
    playback: playback::PlaybackState,
    note_media_error: Option<String>,
    people: people::PeopleState,
    stash: stash::StashState,
}

impl CastleApp {
    pub fn new(
        launcher: SessionLauncher,
        recent_libraries: anyhow::Result<Vec<RecentLibrary>>,
        runtime: Result<Option<RunningLibrary>, SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_layout(launcher, recent_libraries, runtime, phone::is_phone(), cx)
    }

    fn with_layout(
        launcher: SessionLauncher,
        recent_libraries: anyhow::Result<Vec<RecentLibrary>>,
        runtime: Result<Option<RunningLibrary>, SharedString>,
        on_phone: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg(target_os = "ios")]
        Self::open_provisioned_project(cx);
        Self::observe_cloud(cx);
        let show_chooser = matches!(runtime, Ok(None));
        let (session, events, library_error) = match runtime {
            Ok(Some((session, events))) => (Some(session), Some(events), None),
            Ok(None) => (None, None, None),
            Err(reason) => (None, None, Some(reason.to_string())),
        };
        let active_epoch = session.as_ref().map(LibrarySession::epoch);
        let (recent_libraries, library_notice) = match recent_libraries {
            Ok(libraries) => (libraries, None),
            Err(reason) => (Vec::new(), Some(format!("{reason:#}"))),
        };
        if let Some(events) = events {
            Self::subscribe_to_runtime(events, cx);
        }
        let client = session.as_ref().map(LibrarySession::client);
        let search_input =
            cx.new(|cx| TextInput::new(cx, TextInputKind::Search, "Filter collections"));
        cx.observe(&search_input, |this, input, cx| {
            this.library_selection = 0;
            this.stash.set_filter(input.read(cx).text());
            cx.notify();
        })
        .detach();
        let task_search_input =
            cx.new(|cx| TextInput::new(cx, TextInputKind::TaskSearch, "Filter tasks…"));
        cx.observe(&task_search_input, |this, _, cx| {
            this.reconcile_task_selection(cx);
            cx.notify();
        })
        .detach();

        cx.on_app_quit(|this, cx| {
            this.stop_playback(cx);
            async {}
        })
        .detach();

        let phone = on_phone.then(|| phone::load_phone_navigation(launcher.cache_root()));
        let mut calendar = calendar::CalendarState::for_layout(on_phone);
        if phone
            .as_ref()
            .is_some_and(|phone| phone.active == phone::PhoneTab::Calendar)
        {
            calendar.start_clock(cx);
        }
        let route_history = RouteHistory::default();
        Self {
            launcher,
            session,
            client,
            library_state: LibraryState::new(active_epoch, library_error),
            recent_libraries,
            library_notice,
            library_chooser_visible: show_chooser,
            cloud: None,
            cloud_label: String::new(),
            cloud_tasks: Vec::new(),
            cloud_reviews: Vec::new(),
            cloud_endpoint: None,
            cloud_project: None,
            chooser_open: false,
            switching_library: false,
            route: phone.as_ref().map_or(Route::Home, |phone| {
                phone.history(phone.active).current().route.clone()
            }),
            desktop_history: route_history,
            phone,
            shortcut_collection: None,
            note_history: note_navigation::NoteHistory::default(),
            note_history_open: false,
            note_placement: None,
            note_scroll: ScrollHandle::new(),
            pending_heading: None,
            pending_open: None,
            library_creation: None,
            library_context: None,
            library_context_focus: cx.focus_handle(),
            library_context_feedback: None,
            library_context_timer: None,
            folder_removal_pending: false,
            folder_removal_error: None,
            search_input,
            search_palette: None,
            phone_search: on_phone.then(|| phone::PhoneSearch::new(cx)),
            search_diagnostics: search_palette::diagnostics::SearchDiagnostics::default(),
            view_settings: view_settings::ViewSettings::new(cx),
            ai_chat: ai_chat::AiChat::new(on_phone, cx),
            knowledge_insights: knowledge_insights::InsightsState::default(),
            search_index_update: None,
            editor: None,
            allow_close: false,
            close_prompt_open: false,
            shell_focus: cx.focus_handle(),
            focus_regions: focus_regions::FocusRegions::new(cx),
            library_selection: 0,
            library_scroll: UniformListScrollHandle::new(),
            task_search_input,
            task_list_focus: cx.focus_handle(),
            tasks: tasks::TasksState::new(on_phone),
            calendar,
            canvas: canvas::CanvasState::new(cx),
            sheets: sheets::SheetsState::default(),
            playlists: playlists::PlaylistsState::default(),
            playback: playback::PlaybackState::default(),
            note_media_error: None,
            people: people::PeopleState::new(on_phone, cx),
            stash: stash::StashState::new(cx),
        }
    }

    fn apply_runtime_event(&mut self, event: RuntimeEvent, cx: &mut Context<Self>) {
        let opened_library = match &event {
            RuntimeEvent::LibraryReady { snapshot, .. } => Some(
                snapshot
                    .project_path
                    .clone()
                    .unwrap_or_else(|| snapshot.library_root().to_owned()),
            ),
            _ => None,
        };
        let previous_view_mode = self.view_mode();
        let content_changed = matches!(event, RuntimeEvent::ContentChanged { .. });
        if self.library_state.apply(event) {
            if opened_library.is_some() || content_changed {
                self.update_search_index(cx);
            }
            if content_changed {
                self.reconcile_playlist_playback(cx);
            }
            if self.view_mode() != previous_view_mode {
                self.library_scroll = UniformListScrollHandle::new();
                let columns = if self.view_mode() == ViewMode::Grid {
                    3
                } else {
                    1
                };
                self.library_scroll
                    .scroll_to_item(self.library_selection / columns, ScrollStrategy::Center);
            }
            if let Some(library_root) = opened_library {
                self.restore_playlist_state(&library_root);
                self.remember_library(library_root, cx);
            }
            if content_changed {
                self.refresh_palette_search(cx);
                self.reconcile_task_selection(cx);
            }
            cx.notify();
        }
    }

    fn update_search_index(&mut self, cx: &mut Context<Self>) {
        if self.search_index_update.is_some() {
            return;
        }
        let (Some(client), Some(snapshot)) = (&self.client, self.library_state.snapshot()) else {
            return;
        };
        let client = client.clone();
        let snapshot = Arc::clone(snapshot);
        let epoch = snapshot.epoch();
        let sequence = snapshot.sequence();
        let update = cx
            .background_executor()
            .spawn(async move { client.prepare_search_index(&snapshot) });
        self.search_index_update = Some(cx.spawn(async move |this, cx| {
            let _ = update.await;
            let _ = this.update(cx, |this, cx| {
                if this.library_state.active_epoch() != Some(epoch) {
                    return;
                }
                this.search_index_update = None;
                if this
                    .library_state
                    .snapshot()
                    .is_some_and(|snapshot| snapshot.sequence() != sequence)
                {
                    this.update_search_index(cx);
                }
            });
        }));
    }

    fn remember_library(&self, library_root: PathBuf, cx: &mut Context<Self>) {
        let launcher = self.launcher.clone();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let recents = background
                .spawn(async move { launcher.remember_library(&library_root) })
                .await;
            let _ = this.update(&mut *cx, |this, cx| {
                match recents {
                    Ok(recents) => {
                        this.recent_libraries = recents;
                        this.library_notice = None;
                    }
                    Err(reason) => this.library_notice = Some(format!("{reason:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn show_library_chooser(&mut self, cx: &mut Context<Self>) {
        if self.switching_library {
            return;
        }
        self.library_chooser_visible = true;
        cx.notify();
    }

    fn hide_library_chooser(&mut self, cx: &mut Context<Self>) {
        self.library_chooser_visible = false;
        cx.notify();
    }

    fn subscribe_to_runtime(events: Receiver<RuntimeEvent>, cx: &mut Context<Self>) {
        let events = Arc::new(Mutex::new(events));
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            loop {
                let events = Arc::clone(&events);
                let received = background
                    .spawn(async move {
                        events
                            .lock()
                            .expect("Castle runtime event receiver lock was poisoned")
                            .recv()
                    })
                    .await;
                let Ok(event) = received else {
                    break;
                };
                if this
                    .update(&mut *cx, |this, cx| this.apply_runtime_event(event, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn add_project_media(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        if self.chooser_open {
            return;
        }
        self.chooser_open = true;
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Add media".into()),
        });
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = match selection.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => {
                        executor
                            .spawn(async move { client.add_media(path).map(Some) })
                            .await
                    }
                    None => Ok(None),
                },
                Ok(Err(reason)) => Err(reason),
                _ => Ok(None),
            };
            let _ = this.update(cx, |this, cx| {
                this.chooser_open = false;
                match result {
                    Ok(Some(path)) => this.library_notice = Some(format!("Added {path}")),
                    Err(reason) => this.library_notice = Some(format!("{reason:#}")),
                    Ok(None) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_project_as(&mut self, create: bool, cx: &mut Context<Self>) {
        if self.chooser_open {
            return;
        }
        self.chooser_open = true;
        let client = self.client.clone();
        let selection = cx.prompt_for_new_path(
            &std::env::home_dir().unwrap_or_default(),
            Some("Untitled.castle"),
        );
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let result = match selection.await {
                Ok(Ok(Some(mut path))) => {
                    executor
                        .spawn(async move {
                            if !path
                                .extension()
                                .is_some_and(|e| e.eq_ignore_ascii_case("castle"))
                            {
                                path.set_extension("castle");
                            }
                            if create {
                                castle_runtime::create_project_file(&path)?;
                            } else {
                                client
                                    .ok_or_else(|| anyhow::anyhow!("Open a library first"))?
                                    .save_project_copy(path.clone())?;
                            }
                            Ok::<_, anyhow::Error>(Some(path))
                        })
                        .await
                }
                Ok(Err(reason)) => Err(reason),
                _ => Ok(None),
            };
            let _ = this.update(cx, |this, cx| {
                this.chooser_open = false;
                match result {
                    Ok(Some(path)) if create => this.begin_library_switch(path, cx),
                    Ok(Some(path)) => {
                        this.library_notice = Some(format!("Saved {}", path.display()))
                    }
                    Ok(None) => {}
                    Err(reason) => this.library_notice = Some(format!("{reason:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_library(&mut self, cx: &mut Context<Self>) {
        if self.chooser_open || self.switching_library {
            return;
        }
        self.chooser_open = true;
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: false,
            prompt: Some("Open Library".into()),
        });
        cx.spawn(async move |this, cx| {
            let selected = selection.await;
            let _ = this.update(&mut *cx, |this, cx| {
                this.chooser_open = false;
                match selected {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.begin_library_switch(path, cx);
                        }
                    }
                    Ok(Ok(None)) => cx.notify(),
                    Ok(Err(reason)) => {
                        this.library_notice = Some(format!(
                            "Castle could not open the library picker: {reason:#}"
                        ));
                        cx.notify();
                    }
                    Err(reason) => {
                        this.library_notice = Some(format!(
                            "Castle's library picker closed before replying: {reason}"
                        ));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn begin_library_switch(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !self.can_leave_canvas(cx) || !self.can_leave_sheet(cx) || !self.can_leave_task_form(cx)
        {
            self.library_chooser_visible = false;
            return;
        }
        if self.people_has_editor()
            && !self.leave_person_editor(people::LeavePersonEditor::Library(path.clone()), cx)
        {
            self.library_chooser_visible = false;
            cx.notify();
            return;
        }
        if self.has_dirty_editor(cx) {
            if let Some(editor) = self.editor.as_mut() {
                editor.confirm_discard = true;
                editor.pending_navigation = None;
                editor.message =
                    Some("Discard or save this draft before switching libraries.".into());
            }
            cx.notify();
            return;
        }
        self.editor = None;
        self.switching_library = true;
        self.library_chooser_visible = false;
        self.library_notice = None;
        self.library_state.begin_switch(&path.to_string_lossy());
        self.desktop_history = RouteHistory::default();
        // A new library starts afresh, but keeps the tabs where they were.
        self.phone = self
            .phone
            .as_ref()
            .map(|phone| phone::PhoneNavigation::with_order(phone.order));
        self.route = self.history().current().route.clone();
        self.calendar = calendar::CalendarState::for_layout(self.phone.is_some());
        self.canvas.reset(cx);
        self.sheets = sheets::SheetsState::default();
        self.stop_playback(cx);
        self.drop_playlist_posters(cx);
        self.playlists = playlists::PlaylistsState::default();
        self.note_media_error = None;
        self.people.reset(cx);
        self.stash.reset(cx);
        self.ai_chat.reset(cx);
        self.knowledge_insights = knowledge_insights::InsightsState::default();
        self.search_index_update = None;
        self.shortcut_collection = None;
        self.note_history = note_navigation::NoteHistory::default();
        self.note_history_open = false;
        self.note_placement = None;
        self.note_scroll = ScrollHandle::new();
        self.pending_heading = None;
        self.library_creation = None;
        self.library_context = None;
        self.library_context_feedback = None;
        self.library_context_timer = None;
        self.search_palette = None;
        self.folder_removal_pending = false;
        self.folder_removal_error = None;
        self.search_input.update(cx, |input, cx| input.clear(cx));

        let previous_session = self.session.take();
        self.client = None;
        let launcher = self.launcher.clone();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let runtime = background
                .spawn(async move {
                    if let Some(session) = previous_session {
                        session.shutdown();
                    }
                    launcher.launch(Some(&path))
                })
                .await;
            let _ = this.update(&mut *cx, |this, cx| {
                this.finish_library_switch(runtime, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_library_switch(
        &mut self,
        runtime: anyhow::Result<(LibrarySession, Receiver<RuntimeEvent>)>,
        cx: &mut Context<Self>,
    ) {
        self.switching_library = false;
        match runtime {
            Ok((session, events)) => {
                self.library_state.activate(session.epoch());
                self.client = Some(session.client());
                self.session = Some(session);
                self.tasks = tasks::TasksState::new(self.phone.is_some());
                self.task_search_input
                    .update(cx, |input, cx| input.clear(cx));
                Self::subscribe_to_runtime(events, cx);
            }
            Err(reason) => self.library_state.fail_switch(format!("{reason:#}")),
        }
        cx.notify();
    }

    fn navigate(&mut self, route: Route, cx: &mut Context<Self>) {
        self.navigate_with_history(Navigation::push(route, None), cx);
    }

    fn navigate_with_history(&mut self, navigation: Navigation, cx: &mut Context<Self>) -> bool {
        match navigation {
            Navigation::Push(destination) if self.phone.is_some() => {
                self.open_phone_destination(destination, cx)
            }
            Navigation::Push(destination) if destination.route == Route::AgentsChat => {
                self.open_chat_overlay(cx);
                true
            }
            navigation => self.navigate_workspace(navigation, cx),
        }
    }

    fn navigate_workspace(&mut self, navigation: Navigation, cx: &mut Context<Self>) -> bool {
        if matches!(self.route, Route::Calendar { .. }) && self.calendar.busy {
            return false;
        }
        let Some(destination) = self.history().destination(&navigation).cloned() else {
            return false;
        };
        let route = destination.route;
        let heading = destination.heading;
        if self.route == route && self.history().current().heading == heading {
            if let Route::Calendar { date, event } = &route
                && (date.is_some() || event.is_some())
            {
                self.calendar = calendar::CalendarState::live(*date, event.clone(), cx);
            }
            if self.editor.is_none() {
                self.pending_heading = heading;
            }
            self.history_mut().commit(navigation);
            cx.notify();
            return true;
        }
        if !self.can_leave_canvas(cx)
            || !self.can_leave_sheet(cx)
            || ((self.phone.is_none() || self.route.is_tasks()) && !self.can_leave_task_form(cx))
        {
            return false;
        }
        if let Some(editor) = self.editor.as_mut()
            && editor.phase == editor::EditorPhase::Saving
        {
            editor.message = Some("Wait for the note save to finish.".into());
            cx.notify();
            return false;
        }
        if self.people_has_editor()
            && !self
                .leave_person_editor(people::LeavePersonEditor::Navigate(navigation.clone()), cx)
        {
            return false;
        }
        if self.has_dirty_editor(cx) {
            if let Some(editor) = self.editor.as_mut() {
                editor.confirm_discard = true;
                editor.pending_navigation = Some(navigation);
                editor.message = Some("Save or discard this draft before leaving the note.".into());
            }
            cx.notify();
            return false;
        }
        self.history_mut().commit(navigation);
        self.editor = None;
        self.library_context = None;
        if self.route == route {
            if heading.is_none() {
                self.note_scroll.set_offset(gpui::point(px(0.), px(0.)));
            }
            self.pending_heading = heading;
            cx.notify();
            return true;
        }
        if let Some(phone) = self.phone.as_mut() {
            if self.route.is_library() {
                phone
                    .folders
                    .insert(self.route.clone(), std::mem::take(&mut self.library_scroll));
            }
            if route.is_library() {
                self.library_scroll = phone.folders.remove(&route).unwrap_or_default();
            }
        }
        self.note_media_error = None;
        if self.route == Route::Home {
            self.shortcut_collection = None;
        }
        self.note_history_open = false;
        self.note_placement = None;
        self.note_scroll = ScrollHandle::new();
        self.pending_heading = heading;
        self.library_creation = None;
        self.folder_removal_error = None;
        if let Route::Note(note_id) = &route {
            self.note_history.record(note_id);
        }
        if let Route::Calendar { date, event } = &route {
            self.calendar = calendar::CalendarState::live(*date, event.clone(), cx);
        } else {
            self.calendar.stop_clock();
        }
        if self.route == Route::RelationshipGraph {
            self.people.reset(cx);
        }
        if self.route == Route::Tasks {
            self.close_task_overlays(cx);
        }
        if matches!(self.route, Route::Sheet(_) | Route::SheetLibrary(_))
            || matches!(route, Route::Sheet(_) | Route::SheetLibrary(_))
        {
            self.sheets.change_route();
        }
        let was_canvas = self.route == Route::Canvas;
        if was_canvas {
            self.leave_canvas_surface();
        }
        self.stop_playback(cx);
        self.clear_playlist_poster_queue();
        self.route = route;
        if self.route == Route::Tasks {
            self.reset_task_selection(cx);
        }
        if was_canvas || self.route == Route::Canvas {
            self.refresh_canvas_web_previews(cx);
        }
        self.stash.reset_list();
        self.library_selection = 0;
        self.search_input.update(cx, |input, cx| input.clear(cx));
        cx.notify();
        true
    }

    fn focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_palette_input(window, cx) {
            return;
        }
        if let Some(find_input) = self
            .editor
            .as_ref()
            .and_then(|editor| editor.find_input.as_ref())
        {
            window.focus(&find_input.focus_handle(cx), cx);
        } else if self.route == Route::RelationshipGraph {
            window.focus(&self.people.search.focus_handle(cx), cx);
        } else if self.route.is_tasks() {
            window.focus(&self.task_search_input.focus_handle(cx), cx);
        } else {
            window.focus(&self.search_input.focus_handle(cx), cx);
        }
    }

    pub(crate) fn focus_shell(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.shell_focus, cx);
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let width = if self.sidebar_collapsed() {
            60.0
        } else {
            view_settings::SIDEBAR_WIDTH
        };
        let mut sidebar = div()
            .id("castle-sidebar")
            .track_focus(&self.focus_regions.sidebar)
            .on_action(cx.listener(|_, _: &actions::OpenSelected, _, cx| cx.stop_propagation()))
            .w(px(width))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(NAV))
            .border_r_1()
            .border_color(rgb(LINE));

        sidebar = sidebar.child(
            div()
                .id("castle-brand")
                .tab_index(0)
                .h(px(48.0))
                .w_full()
                .flex_none()
                .flex()
                .items_center()
                .px_4()
                .gap(px(10.0))
                .border_b_1()
                .border_color(rgb(LINE))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(RAISED)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_sidebar(cx);
                }))
                .child(if self.sidebar_collapsed() {
                    div()
                        .size_7()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_sm()
                        .border_1()
                        .border_color(rgb(LINE))
                        .bg(rgb(NAV))
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(TEXT_SECONDARY))
                        .child("TC")
                } else {
                    div()
                        .text_base()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(TEXT))
                        .child("The Castle")
                }),
        );

        let mut navigation = div()
            .id("castle-navigation")
            .track_scroll(&self.focus_regions.sidebar_scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .py_2();

        navigation = navigation.child(self.sidebar_group_label("The Castle"));
        navigation = navigation
            .child(self.sidebar_item("home", "home", "Home", Route::Home, cx))
            .child(self.sidebar_item(
                "library",
                "folder-open",
                "Library",
                Route::Library {
                    section: None,
                    directory: Vec::new(),
                },
                cx,
            ))
            .child(self.sidebar_item("people", "graph", "People", Route::RelationshipGraph, cx));

        navigation = navigation.child(self.sidebar_group_label("Workspace"));
        if self.sidebar_tab_visible("tasks") {
            navigation = navigation.child(self.sidebar_item(
                "tasks",
                "tick-circle",
                "Tasks",
                Route::Tasks,
                cx,
            ));
        }
        for (id, icon_name, label, route) in [
            (
                "calendar",
                "calendar",
                "Calendar",
                Route::Calendar {
                    date: None,
                    event: None,
                },
            ),
            ("canvas", "grid-view", "Canvas", Route::Canvas),
        ] {
            if self.sidebar_tab_visible(id) {
                navigation = navigation.child(self.sidebar_item(id, icon_name, label, route, cx));
            }
        }

        if !self.sidebar_collapsed()
            && let Some(library) = self.library_state.snapshot()
        {
            navigation = navigation
                .child(self.render_pinned_folders(library, cx))
                .child(self.render_sidebar_notes(library, cx));
        }

        sidebar.child(navigation).child(
            div()
                .id("switch-library")
                .h(px(42.0))
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .px_5()
                .border_t_1()
                .border_color(rgb(LINE_SOFT))
                .text_xs()
                .text_color(rgb(MUTED))
                .cursor_pointer()
                .hover(|style| style.bg(rgb(HOVER)).text_color(rgb(TEXT)))
                .on_click(cx.listener(|this, _, _, cx| this.show_library_chooser(cx)))
                .child(icon("exchange", 16, MUTED))
                .when(!self.sidebar_collapsed(), |button| {
                    button.child(if self.switching_library {
                        "OPENING LIBRARY…"
                    } else if self.chooser_open {
                        "CHOOSING LIBRARY…"
                    } else if self.library_chooser_visible {
                        "LIBRARY CHOOSER"
                    } else {
                        "SWITCH LIBRARY"
                    })
                }),
        )
    }

    fn sidebar_group_label(&self, label: &str) -> impl IntoElement {
        div()
            .h(px(28.0))
            .flex()
            .items_end()
            .px_5()
            .pb_1()
            .text_size(px(10.0))
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(0x858d99))
            .when(self.sidebar_collapsed(), |item| item.hidden())
            .child(label.to_uppercase())
    }

    fn sidebar_item(
        &self,
        id: &'static str,
        icon_name: &'static str,
        label: &'static str,
        destination: Route,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.route.nav_key() == id;
        div()
            .id(SharedString::from(format!("nav-{id}")))
            .tab_index(0)
            .when(id == self.sidebar_focus_page(), |item| {
                item.track_focus(&self.focus_regions.sidebar_page)
                    .anchor_scroll(Some(self.focus_regions.sidebar_page_anchor.clone()))
            })
            .mx_2()
            .h(px(34.0))
            .mb(px(1.0))
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .group("sidebar-row")
            .when(self.sidebar_collapsed(), |item| {
                item.justify_center().px_0()
            })
            .bg(rgb(if active { ACTIVE } else { NAV }))
            .cursor_pointer()
            .text_size(px(13.0))
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::MEDIUM
            })
            .text_color(rgb(if active { 0xf5f7fa } else { 0xa6adb8 }))
            .hover(|style| {
                style
                    .bg(rgb(if active { ACTIVE } else { RAISED }))
                    .text_color(rgb(0xf5f7fa))
            })
            .active(|style| style.bg(rgb(ACTIVE)))
            .focus(|style| {
                style
                    .border_1()
                    .border_color(rgb(MUTED))
                    .text_color(rgb(0xf5f7fa))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.navigate(destination.clone(), cx);
            }))
            .child(
                div().w(px(18.0)).flex_none().flex().justify_center().child(
                    icon(icon_name, 16, if active { 0xf5f7fa } else { 0xa6adb8 })
                        .group_hover("sidebar-row", |style| style.text_color(rgb(0xf5f7fa))),
                ),
            )
            .when(!self.sidebar_collapsed(), |item| {
                item.child(div().truncate().child(label))
            })
    }

    fn render_main(
        &self,
        heading: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        div()
            .track_focus(&self.focus_regions.main)
            .tab_index(0)
            .tab_stop(false)
            .min_w_0()
            .h_full()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(CANVAS))
            .child(self.render_navbar(cx))
            .when(self.route.is_library(), |main| {
                main.child(self.render_library_toolbar(cx))
                    .when_some(
                        self.library_creation
                            .as_ref()
                            .filter(|_| !self.library_chooser_visible),
                        |main, form| main.child(self.render_library_creation(form, cx)),
                    )
                    .when_some(
                        self.note_placement
                            .as_ref()
                            .filter(|_| self.route.is_stash() && !self.library_chooser_visible),
                        |main, form| main.child(self.render_note_placement(form, cx)),
                    )
                    .when_some(self.folder_removal_error.as_ref(), |main, error| {
                        main.child(
                            div()
                                .px_4()
                                .py_2()
                                .text_sm()
                                .text_color(rgb(MUTED))
                                .child(error.clone()),
                        )
                    })
            })
            .when(self.route.is_note(), |main| {
                main.child(self.render_note_toolbar(cx))
                    .when_some(
                        self.note_placement
                            .as_ref()
                            .filter(|_| !self.library_chooser_visible),
                        |main, form| main.child(self.render_note_placement(form, cx)),
                    )
                    .when(self.note_history_open && self.editor.is_none(), |main| {
                        main.child(self.render_note_history(cx))
                    })
            })
            .when(self.route.is_tasks(), |main| {
                main.child(self.render_tasks_toolbar(cx))
            })
            .when_some(self.library_state.preferences_error(), |main, error| {
                main.child(
                    div()
                        .px_4()
                        .py_2()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child(format!("Castle settings: {error}")),
                )
            })
            .child(self.render_content(heading, window, cx))
    }

    fn render_navbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .h(px(48.0))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .px_6()
            .gap_2()
            .border_b_1()
            .border_color(rgb(LINE))
            .bg(rgb(NAV))
            .child(
                div()
                    .id("toggle-sidebar")
                    .group("icon-button")
                    .tab_index(0)
                    .size_7()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(RAISED)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_sidebar(cx);
                    }))
                    .child(
                        icon("panel-stats", 16, MUTED)
                            .group_hover("icon-button", |style| style.text_color(rgb(TEXT))),
                    ),
            )
            .child(self.render_route_history_buttons(cx))
            .child(self.render_breadcrumb(cx))
            .child(div().flex_1())
            .child(self.search_button(cx))
            .child(self.render_ai_chat_trigger(cx))
            .child(self.cloud_trigger(cx))
            .child(self.render_view_settings_trigger(cx))
    }

    fn chrome_button(
        &self,
        icon_name: &'static str,
        label: &'static str,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(SharedString::from(format!("chrome-{label}")))
            .group("icon-button")
            .size_7()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(RAISED)))
            .child(
                icon(icon_name, 16, MUTED)
                    .group_hover("icon-button", |style| style.text_color(rgb(TEXT))),
            )
    }

    fn render_breadcrumb(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut breadcrumb = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(TEXT));

        match &self.route {
            Route::Library { section, directory } => {
                if section.is_some() {
                    breadcrumb = breadcrumb.child(self.breadcrumb_link(
                        "Library",
                        Route::Library {
                            section: None,
                            directory: Vec::new(),
                        },
                        cx,
                    ));
                } else {
                    breadcrumb = breadcrumb.child("Library");
                }
                if let Some(section_id) = section {
                    let section_label = self
                        .library_state
                        .snapshot()
                        .and_then(|library| library.section(section_id))
                        .map(|section| section.label.clone())
                        .unwrap_or_else(|| title_case(section_id));
                    breadcrumb = breadcrumb.child(self.breadcrumb_separator());
                    if directory.is_empty() {
                        breadcrumb = breadcrumb.child(section_label);
                    } else {
                        breadcrumb = breadcrumb.child(self.breadcrumb_link(
                            section_label,
                            Route::Library {
                                section: Some(section_id.clone()),
                                directory: Vec::new(),
                            },
                            cx,
                        ));
                    }
                    for (index, part) in directory.iter().enumerate() {
                        breadcrumb = breadcrumb.child(self.breadcrumb_separator());
                        if index + 1 == directory.len() {
                            breadcrumb = breadcrumb.child(title_case(part));
                        } else {
                            breadcrumb = breadcrumb.child(self.breadcrumb_link(
                                title_case(part),
                                Route::Library {
                                    section: Some(section_id.clone()),
                                    directory: directory[..=index].to_vec(),
                                },
                                cx,
                            ));
                        }
                    }
                }
            }
            Route::Note(note_id) => {
                if let Some(library) = self.library_state.snapshot()
                    && let Some(note) = notes::reader_note(library, note_id)
                {
                    breadcrumb = breadcrumb
                        .child(self.breadcrumb_link(
                            "Library",
                            Route::Library {
                                section: None,
                                directory: Vec::new(),
                            },
                            cx,
                        ))
                        .child(self.breadcrumb_separator())
                        .child(self.breadcrumb_link(
                            note.section_label.clone(),
                            Route::Library {
                                section: Some(note.section.clone()),
                                directory: note_directory(note),
                            },
                            cx,
                        ))
                        .child(self.breadcrumb_separator())
                        .child(div().truncate().child(note.title.clone()));
                }
            }
            route => {
                breadcrumb = breadcrumb.child(route.label());
            }
        }
        breadcrumb
    }

    fn breadcrumb_link(
        &self,
        label: impl Into<SharedString>,
        route: Route,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(SharedString::from(format!("breadcrumb-{route:?}")))
            .tab_index(0)
            .h(px(26.0))
            .px(px(5.0))
            .flex()
            .items_center()
            .border_1()
            .border_color(rgb(NAV))
            .cursor_pointer()
            .text_color(rgb(MUTED))
            .hover(|style| {
                style
                    .border_color(rgb(LINE))
                    .bg(rgb(HOVER))
                    .text_color(rgb(TEXT))
            })
            .focus(|style| {
                style
                    .border_color(rgb(LINE))
                    .bg(rgb(HOVER))
                    .text_color(rgb(TEXT))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.navigate(route.clone(), cx);
            }))
            .child(label.into())
    }

    fn breadcrumb_separator(&self) -> impl IntoElement {
        div().text_color(rgb(LINE)).child("/")
    }

    fn render_library_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (section, directory) = match &self.route {
            Route::Library { section, directory } => (section.as_deref(), directory.as_slice()),
            _ => (None, &[] as &[String]),
        };
        let title = section
            .and_then(|id| self.library_state.snapshot()?.section(id))
            .map(|section| section.label.clone())
            .unwrap_or_else(|| "All collections".into());
        let eyebrow = if directory.is_empty() {
            "Index"
        } else {
            "Folder"
        };

        div()
            .h(px(44.0))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .border_b_1()
            .border_color(rgb(LINE))
            .bg(rgb(NAV))
            .when(section.is_some(), |toolbar| {
                toolbar.child(
                    div()
                        .id("library-back")
                        .group("icon-button")
                        .size_7()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(RAISED)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let next = match &this.route {
                                Route::Library { section, directory } if !directory.is_empty() => {
                                    Route::Library {
                                        section: section.clone(),
                                        directory: directory[..directory.len() - 1].to_vec(),
                                    }
                                }
                                _ => Route::Library {
                                    section: None,
                                    directory: Vec::new(),
                                },
                            };
                            this.navigate(next, cx);
                        }))
                        .child(
                            icon("arrow-left", 16, MUTED)
                                .group_hover("icon-button", |style| style.text_color(rgb(TEXT))),
                        ),
                )
            })
            .child(
                div()
                    .min_w(px(132.0))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(8.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(ACCENT_HOVER))
                            .child(eyebrow.to_uppercase()),
                    )
                    .child(
                        div()
                            .mt_0p5()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child(title),
                    ),
            )
            .child(div().flex_1())
            .children(self.library_creation_buttons(cx))
            .children(self.remove_folder_button(cx))
            .children(self.pin_folder_button(cx))
            .child(self.search_input.clone())
            .when(!self.route.is_stash(), |toolbar| {
                toolbar.child(
                    div()
                        .h(px(28.0))
                        .flex()
                        .border_1()
                        .border_color(rgb(LINE))
                        .child(self.view_toggle("list-view", "list", ViewMode::List, cx))
                        .child(self.view_toggle("grid-view", "grid-view", ViewMode::Grid, cx)),
                )
            })
    }

    fn view_toggle(
        &self,
        id: &'static str,
        icon_name: &'static str,
        mode: ViewMode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected = self.view_mode() == mode;
        div()
            .id(id)
            .group("icon-button")
            .w(px(30.0))
            .tab_index(0)
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .bg(rgb(if selected { ACTIVE } else { NAV }))
            .hover(|style| style.bg(rgb(HOVER)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.exit_library_playlist(cx);
                this.update_preference(castle_runtime::UpdateViewPreference::LibraryMode(mode), cx);
                cx.notify();
            }))
            .child(
                icon(icon_name, 16, if selected { ACCENT_HOVER } else { MUTED })
                    .group_hover("icon-button", |style| style.text_color(rgb(TEXT))),
            )
    }

    fn render_note_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let editing = self.editor.is_some();
        let dirty = self.has_dirty_editor(cx);
        div()
            .h(px(44.0))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .border_b_1()
            .border_color(rgb(LINE))
            .bg(rgb(NAV))
            .child(self.render_note_navigation(cx))
            .child(
                self.toolbar_pill("READ", !editing)
                    .id("note-read-mode")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.request_close_editor(cx))),
            )
            .child(
                self.toolbar_pill("SOURCE", editing)
                    .id("note-source-mode")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| this.start_editing(window, cx))),
            )
            .child(div().flex_1())
            .when(editing, |toolbar| {
                toolbar.child(
                    div()
                        .id("save-note")
                        .h(px(26.0))
                        .flex()
                        .items_center()
                        .px_3()
                        .border_1()
                        .border_color(rgb(LINE))
                        .cursor_pointer()
                        .text_size(px(9.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(if dirty { TEXT } else { MUTED }))
                        .hover(|style| style.bg(rgb(HOVER)))
                        .on_click(cx.listener(|this, _, _, cx| this.save_editor(cx)))
                        .child(if dirty { "SAVE" } else { "SAVED" }),
                )
            })
            .when(!editing, |toolbar| {
                toolbar.children(self.note_reading_progress_button(cx))
            })
            .children(self.pin_note_button(cx))
            .children(self.note_placement_buttons(cx))
            .child(
                div()
                    .id("edit-note")
                    .group("icon-button")
                    .size_7()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(RAISED)))
                    .on_click(cx.listener(|this, _, window, cx| this.start_editing(window, cx)))
                    .child(
                        icon("edit", 16, MUTED)
                            .group_hover("icon-button", |style| style.text_color(rgb(TEXT))),
                    ),
            )
            .child(self.chrome_button("panel-stats", "Note details"))
    }

    fn toolbar_pill(&self, label: &'static str, selected: bool) -> gpui::Div {
        div()
            .h(px(26.0))
            .flex()
            .items_center()
            .px_3()
            .border_b_2()
            .border_color(rgb(if selected { ACCENT } else { NAV }))
            .text_size(px(9.0))
            .font_weight(FontWeight::BOLD)
            .text_color(rgb(if selected { TEXT } else { MUTED }))
            .child(label)
    }

    fn render_library_chooser(&self, message: Option<&str>, cx: &mut Context<Self>) -> AnyElement {
        if self.cloud.is_some() {
            return div()
                .id("cloud-projects")
                .h_full()
                .overflow_y_scroll()
                .p_4()
                .child(self.cloud_panel(cx))
                .into_any_element();
        }
        let has_open_library = self.library_state.snapshot().is_some();
        let message = message.map(str::to_owned).unwrap_or_else(|| {
            "Castle keeps your Markdown and media together in one project file.".into()
        });
        let mut recent_list = div().mt(px(30.)).gap_1().flex().flex_col().child(
            div()
                .mb_1()
                .text_size(px(9.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(MUTED))
                .child("RECENT LIBRARIES"),
        );
        for (index, library) in self.recent_libraries.iter().enumerate() {
            let path = library.path.clone();
            let available = library.available;
            let mut row = div()
                .id(SharedString::from(format!("recent-library-{index}")))
                .min_h(px(58.0))
                .flex()
                .items_center()
                .gap(px(11.))
                .px(px(11.))
                .border_1()
                .border_color(rgb(LINE))
                .text_color(rgb(TEXT))
                .child(
                    div()
                        .size_4()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(
                            if available { "database" } else { "offline" },
                            16,
                            if available { ACCENT_HOVER } else { MUTED },
                        )),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(library.name.clone()),
                        )
                        .child(
                            div()
                                .mt_1()
                                .truncate()
                                .text_size(px(9.0))
                                .text_color(rgb(MUTED))
                                .child(library.path.display().to_string()),
                        ),
                )
                .child(
                    div()
                        .text_size(px(9.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(if available { MUTED } else { DANGER }))
                        .child(if available { "Open" } else { "Missing" }),
                );
            if available {
                row = row
                    .cursor_pointer()
                    .tab_index(0)
                    .hover(|style| style.border_color(rgb(ACCENT)).bg(rgb(0x121820)))
                    .focus(|style| style.border_color(rgb(ACCENT_HOVER)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.begin_library_switch(path.clone(), cx);
                    }));
            }
            recent_list = recent_list.child(row);
        }

        use gpui_kit::component::button::{Button, ButtonVariants};
        let mut actions = div()
            .mt_6()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(
                Button::new("browse-library")
                    .primary()
                    .label("Open project…")
                    .on_click(cx.listener(|this, _, _, cx| this.choose_library(cx))),
            );
        actions = actions.child(
            Button::new("new-project")
                .label("New project…")
                .on_click(cx.listener(|this, _, _, cx| this.save_project_as(true, cx))),
        );
        actions = actions.child(Button::new("open-cloud").label("Cloud projects…").on_click(
            cx.listener(|app, _, _, cx| {
                app.show_cloud(cx);
                cx.notify();
            }),
        ));
        if self
            .library_state
            .snapshot()
            .is_some_and(|s| s.project_path.is_some())
        {
            actions = actions.child(
                Button::new("add-project-media")
                    .label("Add media…")
                    .on_click(cx.listener(|this, _, _, cx| this.add_project_media(cx))),
            );
        }
        if has_open_library {
            actions = actions.child(
                Button::new("save-project-copy")
                    .label("Save a copy…")
                    .on_click(cx.listener(|this, _, _, cx| this.save_project_as(false, cx))),
            );
            actions = actions.child(
                div()
                    .id("cancel-library-chooser")
                    .h(px(38.0))
                    .flex()
                    .items_center()
                    .px_5()
                    .border_1()
                    .border_color(rgb(LINE))
                    .cursor_pointer()
                    .text_sm()
                    .text_color(rgb(TEXT_SECONDARY))
                    .hover(|style| style.bg(rgb(HOVER)).text_color(rgb(TEXT)))
                    .on_click(cx.listener(|this, _, _, cx| this.hide_library_chooser(cx)))
                    .child("Cancel"),
            );
        }

        div()
            .id("library-chooser-page")
            .h_full()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .p_6()
            .overflow_y_scroll()
            .bg(rgb(CANVAS))
            .text_color(rgb(TEXT))
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .max_w(px(560.))
                    .my_auto()
                    .border_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(PANEL))
                    .mx_auto()
                    .px_10()
                    .py_10()
                    .child(
                        div()
                            .size(px(58.))
                            .mb(px(26.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .border_1()
                            .border_color(rgb(0x263e59))
                            .bg(rgb(0x151d27))
                            .child(icon("folder-open", 34, ACCENT_HOVER)),
                    )
                    .child(
                        div()
                            .text_size(px(9.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(MUTED))
                            .child("CASTLE"),
                    )
                    .child(
                        div()
                            .mt_1()
                            .text_size(px(34.0))
                            .line_height(px(46.0))
                            .font_weight(FontWeight::BOLD)
                            .child("Open a project"),
                    )
                    .child(
                        div()
                            .mt_3()
                            .text_sm()
                            .line_height(px(22.0))
                            .text_color(rgb(MUTED))
                            .child(message),
                    )
                    .when(!self.recent_libraries.is_empty(), |chooser| {
                        chooser.child(recent_list)
                    })
                    .child(actions)
                    .child(
                        div()
                            .mt_3()
                            .text_size(px(9.))
                            .text_color(rgb(MUTED))
                            .child("Open a .castle project file."),
                    ),
            )
            .into_any_element()
    }

    fn render_content(
        &self,
        heading: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.library_chooser_visible || self.library_state.error().is_some() {
            return self.render_library_chooser(
                self.library_state
                    .error()
                    .or(self.library_notice.as_deref()),
                cx,
            );
        }
        let Some(library) = self.library_state.snapshot() else {
            return div()
                .h_full()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .bg(rgb(CANVAS))
                .text_color(rgb(TEXT))
                .child(div().text_2xl().child("Opening the Castle…"))
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child(self.library_state.status().to_owned()),
                )
                .into_any_element();
        };
        match &self.route {
            Route::Home => self.render_home(library, window, cx).into_any_element(),
            Route::Library { .. } => self
                .render_library(library, &self.route, &self.library_scroll, cx)
                .into_any_element(),
            Route::Note(note_id) => self.render_note(library, note_id, heading, window, cx),
            Route::AgentsChat => self
                .render_chat_content("Agents Chat", cx)
                .into_any_element(),
            Route::Tasks => self.render_tasks(cx),
            Route::Canvas => self.render_canvas(library, window, cx).into_any_element(),
            Route::Sheet(_) | Route::SheetLibrary(_) => self.render_sheets(cx),
            Route::RelationshipGraph => self.render_people(library, cx).into_any_element(),
            Route::KnowledgeInsights => self.render_knowledge_insights(cx).into_any_element(),
            Route::Calendar { .. } => self.render_calendar(library, cx).into_any_element(),
            Route::NotFound => div()
                .p_8()
                .child(div().text_xl().child("Page not found"))
                .child(div().mt_2().child("The requested route does not exist."))
                .child(
                    div()
                        .id("return-from-missing-route")
                        .tab_index(0)
                        .mt_4()
                        .cursor_pointer()
                        .text_color(rgb(ACCENT_HOVER))
                        .hover(|style| style.text_color(rgb(TEXT)))
                        .focus(|style| style.text_color(rgb(TEXT)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.navigate(Route::Home, cx);
                            this.focus_shell(window, cx);
                        }))
                        .child("Return to library"),
                )
                .into_any_element(),
        }
    }

    /// Lists `route`, a section or folder of the library, scrolled by
    /// `scroll`. The phone also draws the folder a note was opened from,
    /// beneath the note as it slides in or out.
    fn render_library(
        &self,
        library: &AppSnapshot,
        route: &Route,
        scroll: &UniformListScrollHandle,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let Route::Library { section, directory } = route else {
            return div().id("library-page");
        };
        let section_id = section.as_deref();
        let mut page = div()
            .id("library-page")
            .min_h_0()
            .flex_1()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(rgb(CANVAS))
            // The phone names the place in its top bar and lists edge to edge.
            .when(self.phone.is_none(), |page| page.p_8().pb_16());
        let query = self.search_input.read(cx).text().trim().to_lowercase();

        if let Some(section_id) = section_id {
            if !route.is_stash() {
                page = self.library_context_target(page, route.clone(), true, cx);
            }
            let section = library.section(section_id);
            let current_label = directory
                .last()
                .map(|value| title_case(value))
                .or_else(|| section.map(|section| section.label.clone()))
                .unwrap_or_else(|| title_case(section_id));
            let folder_indexes = library.folders_in_directory(section_id, directory);
            let folder_count = folder_indexes.len();
            let folders = folder_indexes
                .into_iter()
                .filter(|index| {
                    query.is_empty()
                        || library.folders[*index]
                            .directory
                            .last()
                            .is_some_and(|name| title_case(name).to_lowercase().contains(&query))
                })
                .collect::<Vec<_>>();
            let note_indexes = library.notes_in_directory(section_id, directory);
            let note_count = note_indexes.len();
            let notes = note_indexes
                .into_iter()
                .filter(|index| {
                    query.is_empty() || note_search_text(&library.notes[*index]).contains(&query)
                })
                .collect::<Vec<_>>();
            if self.phone.is_none() {
                page = page.child(self.library_heading(
                    &current_label,
                    &format!(
                        "{} {} and {} {}",
                        folder_count,
                        plural(folder_count, "folder", "folders"),
                        note_count,
                        plural(note_count, "note", "notes")
                    ),
                ));
            }
            if let Some((controls, body)) =
                self.render_library_playlists(library, route, &notes, cx)
            {
                page = page.child(
                    div()
                        .when(self.phone.is_some(), |controls| controls.px_4().pt_2())
                        .child(controls),
                );
                if let Some(body) = body {
                    return page.child(body);
                }
            }
            if section_id == "stash" {
                page = page.child(
                    self.render_stash(
                        library,
                        &folders,
                        &notes,
                        directory.is_empty(),
                        !query.is_empty(),
                        cx,
                    )
                    .when(self.phone.is_some(), |stash| stash.px_4().pt_2()),
                );
            } else if folders.is_empty() && notes.is_empty() {
                page = page.child(self.empty_library());
            } else {
                page = page
                    .child(self.render_entries(library, section_id, &folders, &notes, scroll, cx));
            }
        } else {
            let sections = library
                .sections
                .iter()
                .filter(|section| {
                    query.is_empty()
                        || format!("{} {}", section.label, section.id)
                            .to_lowercase()
                            .contains(&query)
                })
                .cloned()
                .collect::<Vec<_>>();
            page = if sections.is_empty() {
                page.child(self.empty_search())
            } else {
                page.child(self.render_sections(&sections, scroll, cx))
            };
        }
        page
    }

    fn library_heading(&self, label: &str, summary: &str) -> impl IntoElement {
        div()
            .flex()
            .items_end()
            .justify_between()
            .gap_8()
            .pt_3()
            .pb_7()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .child(
                        div()
                            .text_size(px(46.0))
                            .line_height(px(46.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(TEXT))
                            .child(label.to_owned()),
                    )
                    .child(
                        div()
                            .mt_2()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(summary.to_owned()),
                    ),
            )
    }

    fn render_sections(
        &self,
        sections: &[SectionSummary],
        scroll: &UniformListScrollHandle,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let sections = sections.to_vec();
        let columns = if self.view_mode() == ViewMode::Grid {
            3
        } else {
            1
        };
        let row_count = sections.len().div_ceil(columns);
        let selected = self.library_selection.min(sections.len().saturating_sub(1));
        let list_id = SharedString::from(format!("library-section-rows-{columns}"));
        uniform_list(
            list_id,
            row_count,
            cx.processor(move |this, rows: Range<usize>, _, cx| {
                rows.map(|row| {
                    let mut container = div()
                        .h(px(this.library_row_height(columns)))
                        .w_full()
                        .when(columns == 3, |row| row.grid().grid_cols(3))
                        .when(columns == 1, |row| row.flex());
                    for (index, section) in sections
                        .iter()
                        .enumerate()
                        .take(((row + 1) * columns).min(sections.len()))
                        .skip(row * columns)
                    {
                        container =
                            container.child(div().min_w_0().w_full().child(this.section_tile(
                                section,
                                index == selected,
                                cx,
                            )));
                    }
                    container
                })
                .collect::<Vec<_>>()
            }),
        )
        .min_h_0()
        .flex_1()
        .when(self.phone.is_none(), |list| {
            list.border_t_1().border_l_1().border_color(rgb(LINE))
        })
        .track_scroll(scroll)
        .pb(phone::scroll_clearance(self.phone.is_some()))
    }

    fn section_tile(
        &self,
        section: &SectionSummary,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let destination = Route::Library {
            section: Some(section.id.clone()),
            directory: Vec::new(),
        };
        let detail = format!(
            "{} {}",
            section.count,
            plural(section.count, "note", "notes")
        );
        if self.phone.is_some() {
            return self.phone_library_row(
                SharedString::from(format!("section-tile-{}", section.id)),
                &section.icon,
                section.label.clone(),
                detail,
                false,
                destination,
                cx,
            );
        }
        let grid = self.view_mode() == ViewMode::Grid;
        self.library_context_target(
            div().id(SharedString::from(format!("section-tile-{}", section.id))),
            destination.clone(),
            false,
            cx,
        )
        .min_h(px(if grid { 136.0 } else { 56.0 }))
        .flex()
        .when(grid, |tile| tile.flex_col().items_start().justify_between())
        .when(!grid, |tile| tile.items_center().gap_3())
        .p_4()
        .border_r_1()
        .border_b_1()
        .border_color(rgb(LINE))
        .bg(rgb(if selected { ACTIVE } else { CANVAS }))
        .cursor_pointer()
        .text_color(rgb(TEXT))
        .hover(|style| style.bg(rgb(HOVER)))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.focus_shell(window, cx);
            this.navigate(destination.clone(), cx);
        }))
        .child(self.library_icon(&section.icon, false))
        .child(
            div()
                .min_w_0()
                .when(grid, |content| content.mt_4().w_full())
                .child(
                    div()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(section.label.clone()),
                )
                .child(
                    div()
                        .mt_1()
                        .text_size(px(10.0))
                        .text_color(rgb(MUTED))
                        .child(detail),
                ),
        )
        .child(div().ml_auto().child(icon("chevron-right", 16, MUTED)))
        .into_any_element()
    }

    fn render_entries(
        &self,
        library: &AppSnapshot,
        section_id: &str,
        folders: &[usize],
        notes: &[usize],
        scroll: &UniformListScrollHandle,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut entries = folders
            .iter()
            .map(|index| LibraryEntry::Folder(library.folders[*index].clone()))
            .collect::<Vec<_>>();
        entries.extend(
            notes
                .iter()
                .map(|index| LibraryEntry::Note(Box::new(library.notes[*index].clone()))),
        );
        let section_id = section_id.to_owned();
        let columns = if self.view_mode() == ViewMode::Grid {
            3
        } else {
            1
        };
        let row_count = entries.len().div_ceil(columns);
        let selected = self.library_selection.min(entries.len().saturating_sub(1));
        let list_id = SharedString::from(format!("library-entry-rows-{section_id}-{columns}"));
        uniform_list(
            list_id,
            row_count,
            cx.processor(move |this, rows: Range<usize>, _, cx| {
                rows.map(|row| {
                    let mut container = div()
                        .h(px(this.library_row_height(columns)))
                        .w_full()
                        .when(columns == 3, |row| row.grid().grid_cols(3))
                        .when(columns == 1, |row| row.flex());
                    for (index, entry) in entries
                        .iter()
                        .enumerate()
                        .take(((row + 1) * columns).min(entries.len()))
                        .skip(row * columns)
                    {
                        let tile = match entry {
                            LibraryEntry::Folder(folder) => this
                                .folder_tile(&section_id, folder, index == selected, cx)
                                .into_any_element(),
                            LibraryEntry::Note(note) => this
                                .note_tile(note, index == selected, cx)
                                .into_any_element(),
                        };
                        container = container.child(div().min_w_0().w_full().child(tile));
                    }
                    container
                })
                .collect::<Vec<_>>()
            }),
        )
        .min_h_0()
        .flex_1()
        .when(self.phone.is_none(), |list| {
            list.mt_6()
                .border_t_1()
                .border_l_1()
                .border_color(rgb(LINE))
        })
        .track_scroll(scroll)
        .pb(phone::scroll_clearance(self.phone.is_some()))
    }

    fn folder_tile(
        &self,
        section_id: &str,
        folder: &LibraryFolder,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let destination = Route::Library {
            section: Some(section_id.to_owned()),
            directory: folder.directory.clone(),
        };
        let name = folder
            .directory
            .last()
            .map(|name| title_case(name))
            .unwrap_or_else(|| "Folder".into());
        let detail = format!(
            "{} {}{}",
            folder.note_count,
            plural(folder.note_count, "note", "notes"),
            if folder.note_count == 0 && folder.entry_count > 0 {
                format!(" · {} items", folder.entry_count)
            } else {
                String::new()
            }
        );
        self.entry_tile(
            SharedString::from(format!(
                "folder-{}-{}",
                section_id,
                folder.directory.join("-")
            )),
            "folder-close",
            name,
            detail,
            false,
            selected,
            destination,
            cx,
        )
    }

    fn note_tile(
        &self,
        note: &CatalogNote,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.entry_tile(
            SharedString::from(format!("note-tile-{}", note.id)),
            "document",
            note.title.clone(),
            if note.tags.is_empty() {
                format!("{} words", note.word_count)
            } else {
                note.tags.join(" · ")
            },
            true,
            selected,
            Route::Note(note.id.clone()),
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn entry_tile(
        &self,
        id: SharedString,
        icon_name: &'static str,
        title: String,
        detail: String,
        note: bool,
        selected: bool,
        destination: Route,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.phone.is_some() {
            return self.phone_library_row(id, icon_name, title, detail, note, destination, cx);
        }
        let grid = self.view_mode() == ViewMode::Grid;
        self.library_context_target(div().id(id), destination.clone(), false, cx)
            .when(self.route.is_stash(), |tile| tile.tab_index(0))
            .min_h(px(if grid { 136.0 } else { 56.0 }))
            .flex()
            .when(grid, |tile| tile.flex_col().items_start())
            .when(!grid, |tile| tile.items_center().gap_3())
            .p_4()
            .border_r_1()
            .border_b_1()
            .border_color(rgb(LINE))
            .bg(rgb(if selected { ACTIVE } else { CANVAS }))
            .cursor_pointer()
            .hover(|style| style.bg(rgb(HOVER)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.focus_shell(window, cx);
                this.navigate(destination.clone(), cx)
            }))
            .child(self.library_icon(icon_name, note))
            .child(
                div()
                    .min_w_0()
                    .when(grid, |content| content.mt_4().w_full())
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child(title),
                    )
                    .child(
                        div()
                            .mt_2()
                            .truncate()
                            .text_size(px(10.0))
                            .text_color(rgb(MUTED))
                            .child(detail),
                    ),
            )
            .child(
                div()
                    .ml_auto()
                    .when(grid, |arrow| arrow.mt_auto())
                    .child(icon("chevron-right", 16, MUTED)),
            )
            .into_any_element()
    }

    fn library_icon(&self, icon_name: &str, note: bool) -> impl IntoElement {
        div()
            .size_9()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(rgb(if note { LINE } else { 0x28466b }))
            .bg(rgb(if note { RAISED } else { 0x0d1928 }))
            .child(icon(
                icon_name,
                18,
                if note { TEXT_SECONDARY } else { ACCENT_HOVER },
            ))
    }

    fn empty_library(&self) -> impl IntoElement {
        div()
            .h(px(280.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .when(self.phone.is_none(), |empty| {
                empty.mt_6().border_1().border_color(rgb(LINE))
            })
            .text_color(rgb(MUTED))
            .child(icon("folder-open", 24, ACCENT_HOVER))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child("This folder is empty"),
            )
            .child(
                div()
                    .text_xs()
                    .child("Markdown files added here will appear automatically."),
            )
    }

    fn empty_search(&self) -> impl IntoElement {
        div()
            .h(px(280.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .when(self.phone.is_none(), |empty| {
                empty.border_1().border_color(rgb(LINE))
            })
            .text_color(rgb(MUTED))
            .child(icon("search", 24, ACCENT_HOVER))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child("No matching items"),
            )
            .child(
                div()
                    .text_xs()
                    .child("Try a different collection or note name."),
            )
    }
}
