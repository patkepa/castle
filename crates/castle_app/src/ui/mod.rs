mod actions;
mod ai_chat;
pub(crate) mod app_menu;
mod breadcrumb;
mod calendar;
mod canvas;
pub(crate) use canvas::CanvasTextRaster;
mod cloud;
mod coding;
mod controls;
mod dictation;
mod document_tabs;
mod editor;
mod elastic;
mod file_dialog;
mod focus_regions;
mod folder_removal;
mod form_factor;
mod haptics;
pub(crate) mod icons;
mod ink;
#[cfg(target_os = "macos")]
mod keyboard_focus;
mod knowledge_insights;
mod library;
mod library_context;
mod library_creation;
mod map;
mod markdown;
mod markdown_help;
mod media;
mod model_preview;
mod motion;
mod note_editor;
mod note_navigation;
mod note_placement;
mod notes;
pub(crate) mod open_request;
mod people;
mod phone;
mod playback;
mod playlists;
mod preferences;
mod preview;
mod remote_agents;
mod route_history;
mod search_palette;
mod sheets;
mod shell;
mod sidebar;
mod surface_touch;
mod tablet;
mod tasks;
pub(crate) use tasks::install_task_notifications;
mod text_input;
pub(crate) mod top_bar;
mod trash;
mod view_settings;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, mpsc::Receiver},
};

use castle_app::{RunningLibrary, SessionLauncher};
use castle_runtime::{LibraryClient, LibrarySession, RecentLibrary, RuntimeEvent};
use gpui::{
    AnyElement, Context, Entity, FocusHandle, Focusable, FontWeight, IntoElement,
    PathPromptOptions, ScrollHandle, ScrollStrategy, SharedString, Task, UniformListScrollHandle,
    Window, div, prelude::*, px, rgb,
};

use gpui_kit::component::{
    Disableable,
    button::{Button, ButtonVariants},
};

use crate::{library_state::LibraryState, route::Route, theme::*};
use actions::FocusSearch;
use controls::icon_button;
use file_dialog::ProjectSave;
use icons::icon;
use library::*;
use note_editor::session::Leave;
use route_history::{Navigation, RouteHistory};
use text_input::{TextInput, TextInputKind};

pub(crate) fn bind_keys(cx: &mut gpui::App) {
    dictation::install(cx);
    actions::bind_keys(cx);
    text_input::bind_keys(cx);
    ai_chat::bind_composer_keys(cx);
    note_editor::bind_keys(cx);
    #[cfg(not(target_os = "ios"))]
    coding::terminal::bind_keys(cx);
}

#[cfg(test)]
fn copy_example_library(target: &std::path::Path) {
    use std::{fs, path::Path};
    fn copy_fixture(source: &Path, target: &Path) {
        fs::create_dir_all(target).unwrap();
        for entry in fs::read_dir(source).unwrap() {
            let entry = entry.unwrap();
            let destination = target.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_fixture(&entry.path(), &destination);
            } else {
                fs::copy(entry.path(), destination).unwrap();
            }
        }
    }
    copy_fixture(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/library"),
        target,
    );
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
    trash: Option<trash::TrashPanel>,
    project_cloud: cloud::ProjectCloud,
    chooser_open: bool,
    switching_library: bool,
    route: Route,
    desktop_history: RouteHistory,
    document_tabs: document_tabs::DocumentTabs,
    breadcrumb_menu: Option<breadcrumb::BreadcrumbMenu>,
    form_factor: form_factor::FormFactor,
    tablet: tablet::Gestures,
    phone: Option<phone::PhoneNavigation>,
    note_history: note_navigation::NoteHistory,
    note_history_open: bool,
    expanded_backlink: Option<String>,
    note_placement: Option<note_placement::NotePlacement>,
    note_scroll: ScrollHandle,
    pending_heading: Option<String>,
    pending_open: Option<open_request::OpenRequest>,
    library_creation: Option<library_creation::LibraryCreation>,
    pending_library_folder: Option<Route>,
    library_context: Option<library_context::LibraryContextMenu>,
    library_context_focus: FocusHandle,
    library_context_feedback: Option<SharedString>,
    library_context_timer: Option<Task<()>>,
    removal_pending: bool,
    folder_removal_error: Option<String>,
    search_input: Entity<TextInput>,
    search_palette: Option<search_palette::SearchPalette>,
    search_reveal: motion::Reveal,
    /// The iPhone Search tab's field and results.
    phone_search: Option<phone::PhoneSearch>,
    search_diagnostics: search_palette::diagnostics::SearchDiagnostics,
    view_settings: view_settings::ViewSettings,
    ai_chat: ai_chat::AiChat,
    coding: coding::Coding,
    remote_agents: remote_agents::RemoteAgents,
    dictation: dictation::Dictation,
    knowledge_insights: knowledge_insights::InsightsState,
    search_index_update: Option<Task<()>>,
    editor: Option<editor::NoteEditor>,
    open_note: Option<note_editor::session::OpenNote>,
    allow_close: bool,
    close_prompt_open: bool,
    shell_focus: FocusHandle,
    focus_regions: focus_regions::FocusRegions,
    library_selection: usize,
    library_filter: String,
    library_scroll: UniformListScrollHandle,
    library_motion: LibraryMotion,
    task_search_input: Entity<TextInput>,
    task_list_focus: FocusHandle,
    tasks: tasks::TasksState,
    calendar: calendar::CalendarState,
    calendar_ink: calendar::ink::CalendarInk,
    ink_saves: ink::Saves,
    canvas: canvas::CanvasState,
    sheets: sheets::SheetsState,
    playlists: playlists::PlaylistsState,
    playback: playback::PlaybackState,
    note_media_error: Option<String>,
    people: people::PeopleState,
}

impl CastleApp {
    pub fn new(
        launcher: SessionLauncher,
        recent_libraries: anyhow::Result<Vec<RecentLibrary>>,
        runtime: Result<Option<RunningLibrary>, SharedString>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_layout(
            launcher,
            recent_libraries,
            runtime,
            form_factor::FormFactor::current(),
            cx,
        )
    }

    fn with_layout(
        launcher: SessionLauncher,
        recent_libraries: anyhow::Result<Vec<RecentLibrary>>,
        runtime: Result<Option<RunningLibrary>, SharedString>,
        form_factor: form_factor::FormFactor,
        cx: &mut Context<Self>,
    ) -> Self {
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
            let query = input.read(cx).text();
            if this.library_filter != query {
                this.library_filter = query.to_owned();
                this.library_selection = 0;
                this.library_scroll
                    .0
                    .borrow()
                    .base_handle
                    .set_offset(Default::default());
                cx.notify();
            }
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
            this.flush_code(cx);
            let stopping = this.coding.close();
            this.journal_task_form(cx);
            this.save_before_quitting(cx);
            this.stop_playback(cx);
            stopping
        })
        .detach();

        let on_phone = form_factor.is_phone();
        let policy = form_factor.policy();
        let phone = on_phone.then(|| phone::load_phone_navigation(launcher.cache_root()));
        let mut calendar = calendar::CalendarState::for_layout(policy);
        if phone
            .as_ref()
            .is_some_and(|phone| phone.active == phone::PhoneTab::Calendar)
        {
            calendar.start_clock(cx);
        }
        let desktop_history = RouteHistory::default();
        let route = phone
            .as_ref()
            .map_or(&desktop_history, |phone| phone.history(phone.active))
            .current()
            .route
            .clone();
        Self {
            dictation: dictation::Dictation::new(launcher.cache_root()),
            launcher,
            session,
            client,
            library_state: LibraryState::new(active_epoch, library_error),
            recent_libraries,
            library_notice,
            library_chooser_visible: show_chooser,
            cloud: None,
            trash: None,
            project_cloud: Default::default(),
            chooser_open: false,
            switching_library: false,
            route,
            desktop_history,
            document_tabs: Default::default(),
            breadcrumb_menu: None,
            form_factor,
            tablet: Default::default(),
            phone,
            note_history: note_navigation::NoteHistory::default(),
            note_history_open: false,
            expanded_backlink: None,
            note_placement: None,
            note_scroll: ScrollHandle::new(),
            pending_heading: None,
            pending_open: None,
            library_creation: None,
            pending_library_folder: None,
            library_context: None,
            library_context_focus: cx.focus_handle(),
            library_context_feedback: None,
            library_context_timer: None,
            removal_pending: false,
            folder_removal_error: None,
            search_input,
            search_palette: None,
            search_reveal: motion::Reveal::default(),
            phone_search: on_phone.then(|| phone::PhoneSearch::new(cx)),
            search_diagnostics: search_palette::diagnostics::SearchDiagnostics::default(),
            view_settings: view_settings::ViewSettings::new(cx),
            ai_chat: ai_chat::AiChat::new(policy, cx),
            coding: coding::Coding::default(),
            remote_agents: Default::default(),
            knowledge_insights: knowledge_insights::InsightsState::default(),
            search_index_update: None,
            editor: None,
            open_note: None,
            allow_close: false,
            close_prompt_open: false,
            shell_focus: cx.focus_handle(),
            focus_regions: focus_regions::FocusRegions::new(cx),
            library_selection: 0,
            library_filter: String::new(),
            library_scroll: UniformListScrollHandle::new(),
            library_motion: LibraryMotion::default(),
            task_search_input,
            task_list_focus: cx.focus_handle(),
            tasks: tasks::TasksState::new(policy),
            calendar,
            calendar_ink: calendar::ink::CalendarInk::new(cx),
            ink_saves: ink::Saves::default(),
            canvas: canvas::CanvasState::new(),
            sheets: sheets::SheetsState::default(),
            playlists: playlists::PlaylistsState::default(),
            playback: playback::PlaybackState::default(),
            note_media_error: None,
            people: people::PeopleState::new(form_factor, cx),
        }
    }

    fn apply_runtime_event(&mut self, event: RuntimeEvent, cx: &mut Context<Self>) {
        if let RuntimeEvent::FilesSynced { epoch, path } = event {
            if self.library_state.active_epoch() == Some(epoch) {
                self.synced_canvas(path.as_deref(), cx);
                self.synced_sheet(path.as_deref(), cx);
            }
            return;
        }
        let opened_library = match &event {
            RuntimeEvent::LibraryReady { snapshot, .. } => Some(snapshot.project_path.clone()),
            _ => None,
        };
        let previous_view_mode = self.view_mode();
        let previous_pin_count = self.library_state.preferences().pinned_note_ids.len();
        let settings_changed = matches!(event, RuntimeEvent::ViewPreferencesChanged { .. });
        let content_changed = matches!(event, RuntimeEvent::ContentChanged { .. });
        if self.library_state.apply(event) {
            // Pinning appends to the list. Don't replay existing pins on open.
            let pinned = &self.library_state.preferences().pinned_note_ids;
            if settings_changed
                && pinned.len() > previous_pin_count
                && let Some(id) = pinned.last()
            {
                self.mark_pinned_note(id.clone(), cx);
            }
            if opened_library.is_some() || content_changed {
                self.sync_task_reminders(false, cx);
                self.update_search_index(cx);
            }
            if content_changed {
                self.reconcile_playlist_playback(cx);
            }
            if self.view_mode() != previous_view_mode {
                if settings_changed {
                    self.remember_library_offset();
                }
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
                self.load_task_forms(&library_root);
                self.recover_task_drafts(&library_root, cx);
                self.restore_playlist_state(&library_root);
                self.remember_library(library_root, cx);
            }
            if content_changed {
                self.read_calendar_ink_again();
                self.check_open_note(cx);
                self.select_created_folder(cx);
                self.refresh_palette_search(cx);
                self.reconcile_task_selection(cx);
                self.sync_canvas_task_relations(cx);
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
        let title = self.project_cloud.replica_title.clone();
        let background = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let recents = background
                .spawn(async move {
                    match title {
                        Some(name) => launcher.remember_replica(&library_root, name),
                        None => launcher.remember_library(&library_root),
                    }
                })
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
        self.trash = None;
        self.cloud = None;
        self.library_chooser_visible = true;
        cx.notify();
    }

    fn hide_library_chooser(&mut self, cx: &mut Context<Self>) {
        self.trash = None;
        self.cloud = None;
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

    fn begin_library_switch(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.hide_library_chooser(cx);
        if !self.can_leave_calendar_form(cx) {
            if self.on_phone() {
                self.select_phone_tab(phone::PhoneTab::Calendar, cx);
            }
            return;
        }
        if !self.can_leave_canvas(cx) || !self.can_leave_sheet(cx) || !self.can_leave_task_form(cx)
        {
            return;
        }
        if self.people_has_editor()
            && !self.leave_person_editor(people::LeavePersonEditor::Library(path.clone()), cx)
        {
            return;
        }
        if !self.can_leave_source_editor(None, cx) {
            return;
        }
        if !self.save_then(Leave::Library(path.clone()), cx) {
            return;
        }
        // The project may be closed before a background thread gets to it.
        self.ink_saves.finish();
        self.editor = None;
        self.open_note = None;
        self.switching_library = true;
        self.library_notice = None;
        self.project_cloud = Default::default();
        self.library_state.begin_switch(&path.to_string_lossy());
        self.library_motion = LibraryMotion::default();
        self.desktop_history = RouteHistory::default();
        self.document_tabs = Default::default();
        self.breadcrumb_menu = None;
        // A new library starts afresh, but keeps the tabs where they were.
        self.phone = self
            .phone
            .as_ref()
            .map(|phone| phone::PhoneNavigation::with_order(phone.order));
        self.phone_search = self.phone.as_ref().map(|_| phone::PhoneSearch::new(cx));
        self.route = self.history().current().route.clone();
        self.calendar = calendar::CalendarState::for_layout(self.policy());
        self.calendar_ink = calendar::ink::CalendarInk::new(cx);
        self.ink_saves.invalidate();
        self.canvas = canvas::CanvasState::new();
        self.sheets = sheets::SheetsState::default();
        self.stop_playback(cx);
        self.drop_playlist_posters(cx);
        self.playlists = playlists::PlaylistsState::default();
        self.note_media_error = None;
        self.people.reset(cx);
        self.ai_chat.reset(cx);
        self.knowledge_insights = knowledge_insights::InsightsState::default();
        self.search_index_update = None;
        self.note_history = note_navigation::NoteHistory::default();
        self.note_history_open = false;
        self.expanded_backlink = None;
        self.note_placement = None;
        self.note_scroll = ScrollHandle::new();
        self.pending_heading = None;
        self.library_creation = None;
        self.pending_library_folder = None;
        self.library_context = None;
        self.library_context_feedback = None;
        self.library_context_timer = None;
        self.search_palette = None;
        self.search_reveal = motion::Reveal::default();
        self.removal_pending = false;
        self.folder_removal_error = None;
        self.reset_library_filter(cx);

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
                self.tasks = tasks::TasksState::new(self.policy());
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
        if self.trash.is_some() {
            self.hide_library_chooser(cx);
        }
        match navigation {
            Navigation::Push(destination) if self.on_phone() => {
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
        if matches!(self.route, Route::Calendar { .. })
            && (self.calendar.busy() || !self.can_leave_calendar_form(cx))
        {
            return false;
        }
        let Some(destination) = self.history().destination(&navigation).cloned() else {
            return false;
        };
        self.close_sidebar_overlay(cx);
        let route = destination.route;
        let heading = destination.heading;
        if self.route == route
            && self.history().current().heading == heading
            && !matches!(navigation, Navigation::Tab(_))
        {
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
        if !self.can_navigate_from_canvas(&navigation, cx)
            || !self.can_leave_sheet(cx)
            || ((!self.on_phone() || self.route.is_tasks()) && !self.can_leave_task_form(cx))
        {
            return false;
        }
        if self.people_has_editor()
            && !self
                .leave_person_editor(people::LeavePersonEditor::Navigate(navigation.clone()), cx)
        {
            return false;
        }
        if !self.can_leave_source_editor(Some(&navigation), cx) {
            return false;
        }
        if self.route != route && !self.save_then(Leave::Navigate(navigation.clone()), cx) {
            return false;
        }
        self.tablet = Default::default();
        self.remember_page_position(&navigation, cx);
        let change = match &navigation {
            Navigation::Tab(change) => Some((**change).clone()),
            _ => None,
        };
        self.history_mut().commit(navigation);
        self.editor = None;
        if self.route != route {
            self.open_note = None;
        }
        self.library_context = None;
        self.breadcrumb_menu = None;
        if self.route == route {
            if change.is_some() {
                self.finish_tab_navigation(change, cx);
                cx.notify();
                return true;
            }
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
        self.note_history_open = false;
        self.expanded_backlink = None;
        self.note_placement = None;
        self.note_scroll = ScrollHandle::new();
        self.pending_heading = heading;
        self.library_creation = None;
        self.pending_library_folder = None;
        self.folder_removal_error = None;
        if let Route::Note(note_id) = &route {
            self.note_history.record(note_id);
        }
        match &route {
            Route::Calendar {
                date: None,
                event: None,
            } => self.calendar.resume(cx),
            Route::Calendar { date, event } => {
                self.calendar = calendar::CalendarState::live(*date, event.clone(), cx);
            }
            _ => self.calendar.stop_clock(),
        }
        if self.route == Route::RelationshipGraph {
            self.people.leave(cx);
        }
        if self.route == Route::Tasks {
            self.tasks.leave();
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
        self.finish_tab_navigation(change, cx);
        if self.route == Route::Tasks {
            self.resume_task_selection(cx);
        }
        if was_canvas || self.route == Route::Canvas {
            self.refresh_canvas_web_previews(cx);
        }
        self.reset_library_filter(cx);
        if self.pending_heading.is_none()
            && let Some(route_history::PagePosition::Reader(offset)) = self.history().position()
        {
            self.note_scroll.set_offset(*offset);
        }
        cx.notify();
        true
    }

    fn reset_library_filter(&mut self, cx: &mut Context<Self>) {
        let placeholder = if matches!(
            self.route,
            Route::Library {
                section: Some(_),
                ..
            }
        ) {
            "Filter notes and folders"
        } else {
            "Filter collections"
        };
        self.library_selection = 0;
        if !self.on_phone() {
            self.library_scroll = UniformListScrollHandle::new();
        }
        let position = self.history().position().cloned();
        self.library_filter = match &position {
            Some(route_history::PagePosition::Library { filter, .. }) => filter.clone(),
            _ => String::new(),
        };
        self.search_input.update(cx, |input, cx| {
            input.set_placeholder(placeholder);
            input.set_text(self.library_filter.clone(), cx);
        });
        if let Some(route_history::PagePosition::Library {
            selected, offset, ..
        }) = position
        {
            if let Some(item) = selected {
                self.library_selection = self
                    .selectable_library_routes(cx)
                    .iter()
                    .position(|route| *route == item)
                    .unwrap_or_default();
            }
            self.library_scroll
                .0
                .borrow()
                .base_handle
                .set_offset(offset);
        }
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
        } else if self.first_note_home(cx) {
            self.toggle_search_palette(&actions::ToggleSearchPalette, window, cx);
        } else if self.route == Route::Code {
            self.search_code(window, cx);
        } else if self.route == Route::Canvas {
            self.open_canvas_find(window, cx);
        } else if self.route == Route::RelationshipGraph {
            if self.sidebar_app().is_none() && !self.on_phone() {
                return;
            }
            if !self.on_phone() && !self.sidebar_visible() {
                self.toggle_sidebar(cx);
            }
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

    fn render_main(
        &self,
        heading: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let show_project = !self.library_chooser_visible
            && self.library_state.error().is_none()
            && self.library_state.snapshot().is_some();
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
            .when(show_project && self.route.is_library(), |main| {
                main.child(self.render_library_toolbar(window, cx))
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
            .when(
                show_project
                    && matches!(
                        self.route,
                        Route::Sheet(_) | Route::SheetLibrary(_) | Route::KnowledgeInsights
                    ),
                |main| {
                    main.child(self.document_drag_source(
                        self.page_toolbar(window, cx).id("sheet-toolbar"),
                        cx,
                    ))
                },
            )
            .when(show_project && self.route.is_note(), |main| {
                main.child(self.render_note_toolbar(window, cx))
                    .when(self.note_history_open && self.editor.is_none(), |main| {
                        main.child(self.render_note_history(cx))
                    })
            })
            .when(show_project && self.route.is_tasks(), |main| {
                main.child(self.render_tasks_toolbar(window, cx))
            })
            .when(show_project, |main| {
                main.children(self.library_entry_form(cx))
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

    /// A row above the page: history and breadcrumbs, with room for the page's own controls.
    fn page_toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .h(px(44.0))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .border_b_1()
            .border_color(rgb(LINE_SOFT))
            .bg(rgb(NAV))
            .child(self.render_route_history_buttons(cx).flex_none())
            .child(self.render_breadcrumb(window, cx))
    }

    /// The folder's actions share the row above the page when they fit, and
    /// otherwise get a row of their own.
    fn render_library_toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        if self.first_note_home(cx) {
            return self
                .page_toolbar(window, cx)
                .child(div().flex_1())
                .children(self.library_add_menu(cx));
        }
        const ONE_ROW_MIN_WIDTH: f32 = 860.;
        let in_folder = !matches!(self.route, Route::Library { section: None, .. });
        let actions = |row: gpui::Div, cx: &mut Context<Self>| {
            row.children(self.library_add_menu(cx))
                .children(self.remove_folder_button(cx))
                .children(self.pin_folder_button(cx))
        };
        let two_rows = self.page_width(window) < if in_folder { ONE_ROW_MIN_WIDTH } else { 580. };
        let top = self
            .page_toolbar(window, cx)
            .child(div().flex_1())
            .when(!two_rows, |row| actions(row, cx))
            .child(self.search_input.clone())
            .child(controls::view_switcher(
                self,
                "library-view-selection",
                usize::from(self.view_mode() == ViewMode::Grid),
                [
                    self.view_toggle(ViewMode::List, cx),
                    self.view_toggle(ViewMode::Grid, cx),
                ],
            ));
        div().flex_none().child(top).when(two_rows, |toolbar| {
            toolbar.child(actions(
                div()
                    .debug_selector(|| "library-actions-row".into())
                    .min_h(px(40.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(LINE_SOFT))
                    .bg(rgb(NAV)),
                cx,
            ))
        })
    }

    fn view_toggle(&self, mode: ViewMode, cx: &mut Context<Self>) -> Button {
        let (id, name, label) = match mode {
            ViewMode::List => ("list-view", "list", "List view"),
            ViewMode::Grid => ("grid-view", "grid-view", "Grid view"),
        };
        let selected = self.view_mode() == mode;
        icon_button(id, name, label, selected)
            .w(px(30.))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.exit_library_playlist(cx);
                this.update_preference(castle_runtime::UpdateViewPreference::LibraryMode(mode), cx);
                cx.notify();
            }))
    }

    fn render_note_toolbar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editing = self.editor.is_some();
        let bundled_help = self.showing_bundled_help();
        let dirty = self.has_dirty_editor(cx);
        let toolbar = self
            .page_toolbar(window, cx)
            .id("note-toolbar")
            .debug_selector(|| "note-toolbar".into());
        self.document_drag_source(toolbar, cx)
            .child(div().flex_1())
            .when(!editing, |toolbar| {
                toolbar.child(self.render_note_navigation(cx))
            })
            .when(editing, |toolbar| {
                toolbar.child(
                    Button::new("note-read-mode")
                        .ghost()
                        .label("Read")
                        .on_click(cx.listener(|this, _, _, cx| this.request_close_editor(cx))),
                )
            })
            .when(editing, |toolbar| {
                toolbar.child(
                    controls::compact_button(
                        "save-note",
                        if dirty { "Save" } else { "Saved" },
                        false,
                    )
                    .h(px(26.))
                    .disabled(
                        !dirty
                            || !self
                                .editor
                                .as_ref()
                                .is_some_and(editor::NoteEditor::can_save),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.save_editor(cx))),
                )
            })
            .children(self.pin_note_button(cx))
            .when(!editing && !bundled_help, |toolbar| {
                toolbar.child(
                    icon_button("note-actions", "more", "Note actions", false).on_click(
                        cx.listener(|this, _, window, cx| this.show_page_actions(window, cx)),
                    ),
                )
            })
            .when(!editing && bundled_help, |toolbar| {
                toolbar.child(
                    Button::new("customize-help")
                        .ghost()
                        .label("Customize")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.start_editing(window, cx)),
                        ),
                )
            })
    }

    fn render_library_chooser(&self, message: Option<&str>, cx: &mut Context<Self>) -> AnyElement {
        if let Some(panel) = &self.trash {
            return self.render_trash(panel, cx);
        }
        if self.cloud.is_some() {
            return div()
                .id("cloud-projects")
                .h_full()
                .overflow_y_scroll()
                .p_4()
                .bg(rgb(CANVAS))
                .text_color(rgb(TEXT))
                .child(
                    div()
                        .mx_auto()
                        .max_w(px(680.))
                        .pb(self.scroll_clearance())
                        .child(self.cloud_panel(cx)),
                )
                .into_any_element();
        }
        let has_open_library = self.library_state.snapshot().is_some();
        let message = message.map(str::to_owned).unwrap_or_else(|| {
            "Castle keeps your notes and media together in one .castle project file.".into()
        });
        let mut recent_list = div().mt(px(30.)).gap_1().flex().flex_col().child(
            div()
                .mb_1()
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(MUTED))
                .child("Recent projects"),
        );
        for (index, library) in self.recent_libraries.iter().enumerate() {
            let path = library.path.clone();
            let available = library.available;
            let mut row = div()
                .id(SharedString::from(format!("recent-library-{index}")))
                .min_h(px(58.0))
                .rounded_md()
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
                        .child(if available {
                            icons::app_icon(16).into_any_element()
                        } else {
                            icon("offline", 16, MUTED).into_any_element()
                        }),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .truncate()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(library.name.clone()),
                        )
                        .child(
                            div()
                                .mt_1()
                                .truncate()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child(library.path.display().to_string()),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(if available { MUTED } else { DANGER }))
                        .child(if available { "Open" } else { "Missing" }),
                );
            if available {
                row = row
                    .role(gpui::Role::Button)
                    .aria_label(format!("Open {}", library.name))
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

        use gpui_kit::component::Sizable;
        let actions = div()
            .mt_5()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        controls::primary_action("new-project", "New project…", cx)
                            .h(px(36.))
                            .px_4()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_project_as(ProjectSave::Create, cx)
                            })),
                    )
                    .child(
                        Button::new("browse-library")
                            .small()
                            .h(px(36.))
                            .px_4()
                            .label(if cfg!(target_os = "ios") {
                                "Open a copy from Files…"
                            } else {
                                "Open project…"
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.choose_library(false, cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        controls::button("open-cloud", "Sync & devices…").on_click(cx.listener(
                            |app, _, _, cx| {
                                app.show_cloud(cx);
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        controls::button("import-recovery", "Import recovery archive…")
                            .on_click(cx.listener(|app, _, _, cx| app.choose_library(true, cx))),
                    ),
            )
            .when(has_open_library, |actions| {
                actions.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_2()
                        .pt_2()
                        .border_t_1()
                        .border_color(rgb(LINE))
                        .child(
                            controls::button("add-project-media", "Add media…")
                                .on_click(cx.listener(|this, _, _, cx| this.add_project_media(cx))),
                        )
                        .child(
                            controls::button("save-project-copy", "Save a copy…").on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.save_project_as(ProjectSave::Copy, cx)
                                }),
                            ),
                        )
                        .child(div().flex_1())
                        .child(
                            controls::button("cancel-library-chooser", "Cancel").on_click(
                                cx.listener(|this, _, _, cx| this.hide_library_chooser(cx)),
                            ),
                        ),
                )
            });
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
                    .mx_auto()
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(LINE))
                    .bg(rgb(PANEL))
                    .p_8()
                    .when(!has_open_library, |chooser| {
                        chooser.child(icons::app_icon(56).mb_3())
                    })
                    .child(
                        div()
                            .text_size(px(30.))
                            .line_height(px(38.))
                            .font_weight(FontWeight::BOLD)
                            .child(if has_open_library {
                                "Switch project"
                            } else {
                                "Welcome to Castle"
                            }),
                    )
                    .child(
                        div()
                            .mt_3()
                            .text_sm()
                            .line_height(px(22.0))
                            .text_color(rgb(MUTED))
                            .child(message),
                    )
                    .child(actions)
                    .when(!self.recent_libraries.is_empty(), |chooser| {
                        chooser.child(recent_list)
                    })
                    .when_some(self.search_model_setting(cx), |chooser, setting| {
                        chooser.child(
                            div()
                                .mt_5()
                                .pt_3()
                                .border_t_1()
                                .border_color(rgb(LINE))
                                .child(setting),
                        )
                    }),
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
                self.library_notice
                    .as_deref()
                    .or_else(|| self.library_state.error()),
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
                .child(icons::app_icon(48))
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child(self.library_state.status().to_owned()),
                )
                .into_any_element();
        };
        match &self.route {
            Route::Library { .. } => self
                .render_library(library, &self.route, &self.library_scroll, window, cx)
                .into_any_element(),
            Route::Note(note_id) => {
                let note = self.render_note(library, note_id, heading, window, cx);
                let Some(tools) = self.note_ink_tools(window, cx) else {
                    return note;
                };
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(note)
                    .child(tools)
                    .into_any_element()
            }
            Route::Code if self.policy().remote_agents => {
                self.render_remote_agents(false, cx).into_any_element()
            }
            Route::Code => self.render_code(window, cx).into_any_element(),
            Route::AgentsChat => self
                .render_chat_content("Castle chat", cx)
                .into_any_element(),
            Route::Tasks => self.render_tasks(window, cx),
            Route::Canvas => self.render_canvas(library, window, cx).into_any_element(),
            Route::Sheet(_) | Route::SheetLibrary(_) => self.render_sheets(cx),
            Route::RelationshipGraph => self.render_people(library, cx).into_any_element(),
            Route::KnowledgeInsights => self.render_knowledge_insights(cx).into_any_element(),
            Route::Calendar { .. } => self.render_calendar(library, window, cx).into_any_element(),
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
                            this.navigate(Route::library_root(), cx);
                            this.focus_shell(window, cx);
                        }))
                        .child("Return to library"),
                )
                .into_any_element(),
        }
    }
}
