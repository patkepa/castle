use std::time::Duration;

use castle_runtime::{DrawingEdge, UpdateViewPreference};
use gpui::{
    App, ClipboardItem, Context, Div, Entity, FocusHandle, FontWeight, MouseButton, Pixels, Point,
    SharedString, Window, anchored, div, point, prelude::*, px, rgb, rgba,
};
use gpui_kit::{base::Button as BaseButton, component::menu::PopupMenuItem};

use super::{
    CastleApp,
    actions::{
        FocusNext, FocusPrevious, LibraryDown, LibraryLeft, LibraryRight, LibraryUp,
        OpenLibraryContext, OpenSelected,
    },
    controls::TINT,
    ink,
    library::title_case,
    library_creation::EntryKind,
    note_placement::PlacementKind,
    panel::{afloat, menu_rows},
};
use crate::{
    route::{Route, folder_path},
    theme::*,
};

pub(super) struct LibraryContextMenu {
    subject: String,
    items: Vec<MenuItem>,
    position: Point<Pixels>,
    selection: usize,
    return_focus: Option<FocusHandle>,
}

struct MenuItem {
    label: &'static str,
    command: MenuCommand,
}

#[derive(Clone)]
enum MenuCommand {
    Open(Route),
    EditSource,
    Copy(String, &'static str),
    Place(PlacementKind, String),
    Pin(String),
    ToggleDrawingTools(ink::Page),
    MoveDrawingTools(ink::Page, DrawingEdge),
    Create(EntryKind, Route),
    Remove(Route),
}

impl MenuItem {
    fn new(label: &'static str, command: MenuCommand) -> Self {
        Self { label, command }
    }
}

impl CastleApp {
    pub(super) fn playlist_note_context(
        &self,
        target: BaseButton,
        note_id: &str,
        cx: &mut Context<Self>,
    ) -> BaseButton {
        let destination = Route::Note(note_id.to_owned());
        self.library_context_target(target, destination.clone(), false, cx)
            .on_action(
                cx.listener(move |view, _: &OpenLibraryContext, window, cx| {
                    let viewport = window.viewport_size();
                    view.open_library_context(
                        destination.clone(),
                        false,
                        point(viewport.width * 0.4, viewport.height * 0.29),
                        window,
                        cx,
                    );
                }),
            )
    }

    pub(super) fn library_context_target<T: InteractiveElement>(
        &self,
        target: T,
        destination: Route,
        contents: bool,
        cx: &mut Context<Self>,
    ) -> T {
        target.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                this.open_library_context(
                    destination.clone(),
                    contents,
                    event.position,
                    window,
                    cx,
                );
            }),
        )
    }

    pub(super) fn keyboard_library_context(
        &mut self,
        _: &OpenLibraryContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.library_context.is_some() || self.focus_regions.sidebar.contains_focused(window, cx)
        {
            return;
        }
        let destination = if self.route.is_note() {
            self.route.clone()
        } else if self.route.is_library() {
            self.selected_library_route(cx)
                .unwrap_or_else(|| self.route.clone())
        } else {
            return;
        };
        let contents = self.route.is_library() && destination == self.route;
        let viewport = window.viewport_size();
        let position = point(viewport.width * 0.4, viewport.height * 0.29);
        self.open_library_context(destination, contents, position, window, cx);
    }

    pub(super) fn show_page_actions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let position = point(
            window.viewport_size().width - px(240.),
            window.insets().safe_area.top + px(56.),
        );
        self.open_library_context(self.route.clone(), false, position, window, cx);
    }

    pub(super) fn open_library_context(
        &mut self,
        destination: Route,
        contents: bool,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.library_chooser_visible
            || self.switching_library
            || self.editor.is_some()
            || self.note_placement.is_some()
            || self.library_creation.is_some()
            || self.removal_pending
            || self.search_palette.is_some()
            || self.view_settings.open
        {
            return;
        }
        let Some((subject, items)) = self.library_context_items(&destination, contents) else {
            return;
        };
        self.library_context = Some(LibraryContextMenu {
            subject,
            items,
            position,
            selection: 0,
            return_focus: window.focused(cx),
        });
        window.focus(&self.library_context_focus, cx);
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn close_library_context(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.library_context.take() {
            if let Some(focus) = menu.return_focus {
                window.focus(&focus, cx);
            } else {
                self.focus_shell(window, cx);
            }
            cx.notify();
        }
    }

    /// Also offer a way to move the pencil without a hardware keyboard.
    fn drawing_menu_items(&self, page: ink::Page) -> Vec<MenuItem> {
        let (visible, edge) = page.settings(self.library_state.preferences());
        let label = if visible {
            "Hide drawing tools"
        } else {
            "Show drawing tools"
        };
        let mut items = vec![MenuItem::new(label, MenuCommand::ToggleDrawingTools(page))];
        if visible {
            let next = ink::next_edge(edge);
            let label = match next {
                DrawingEdge::Bottom => "Move tools to bottom",
                DrawingEdge::Left => "Move tools to left",
                DrawingEdge::Top => "Move tools to top",
                DrawingEdge::Right => "Move tools to right",
            };
            items.push(MenuItem::new(
                label,
                MenuCommand::MoveDrawingTools(page, next),
            ));
        }
        items
    }

    fn library_context_items(
        &self,
        destination: &Route,
        contents: bool,
    ) -> Option<(String, Vec<MenuItem>)> {
        use MenuCommand::*;
        let library = self.library_state.snapshot()?;
        let creation_items = || {
            EntryKind::ALL
                .into_iter()
                .filter(|kind| self.new_entry_directory(destination, *kind).is_some())
                .map(|kind| MenuItem::new(kind.new_label(), Create(kind, destination.clone())))
        };
        if contents {
            self.client.as_ref()?;
            let directory = self.new_entry_directory(destination, EntryKind::Folder)?;
            let subject = if directory.is_empty() {
                "Library".into()
            } else {
                directory
            };
            return Some((subject, creation_items().collect()));
        }
        match destination {
            Route::Collections => Some((
                destination.label().to_owned(),
                vec![
                    MenuItem::new("Open", Open(destination.clone())),
                    MenuItem::new(
                        "Copy Castle link",
                        Copy(castle_link("/browse"), "Castle link copied"),
                    ),
                ],
            )),
            Route::Calendar { .. } if self.client.is_some() => Some((
                "Calendar".into(),
                self.drawing_menu_items(ink::Page::Calendar),
            )),
            Route::Note(id) => {
                let note = library.note_by_id(id)?;
                let current_markdown = self.client.is_some()
                    && destination == &self.route
                    && super::note_editor::session::editable_in_place(note);
                let mut items = vec![
                    if current_markdown {
                        MenuItem::new("Edit source", EditSource)
                    } else {
                        MenuItem::new("Open", Open(destination.clone()))
                    },
                    MenuItem::new(
                        "Copy Castle link",
                        Copy(castle_link(&note.route), "Castle link copied"),
                    ),
                    MenuItem::new(
                        "Copy wiki link",
                        Copy(
                            wiki_link(&note.source_file, &note.title),
                            "Wiki link copied",
                        ),
                    ),
                    MenuItem::new("Copy record ID", Copy(note.id.clone(), "Record ID copied")),
                ];
                if self.client.is_some() {
                    if current_markdown {
                        items.extend(self.drawing_menu_items(ink::Page::Note));
                    }
                    items.extend([
                        MenuItem::new("Move to…", Place(PlacementKind::Move, id.clone())),
                        MenuItem::new("Rename", Place(PlacementKind::Rename, id.clone())),
                        MenuItem::new("Move to Trash…", Remove(destination.clone())),
                    ]);
                }
                Some((note.title.clone(), items))
            }
            Route::Library {
                section: Some(section),
                directory,
            } => {
                let label = &library.section(section)?.label;
                let subject = directory
                    .last()
                    .map_or_else(|| label.clone(), |name| title_case(name));
                let can_create =
                    self.client.is_some() && self.library_creation_directory(destination).is_some();
                let path = folder_path(section, directory);
                let pinned = self
                    .library_state
                    .preferences()
                    .pinned_folder_routes
                    .contains(&path);
                let mut items = vec![MenuItem::new("Open", Open(destination.clone()))];
                if self.client.is_some() {
                    items.push(MenuItem::new(
                        if pinned {
                            "Remove from Pinned"
                        } else {
                            "Add to Pinned"
                        },
                        Pin(path.clone()),
                    ));
                }
                items.push(MenuItem::new(
                    "Copy Castle link",
                    Copy(castle_link(&path), "Castle link copied"),
                ));
                if can_create {
                    items.extend(creation_items());
                    if self.removable_folder(destination).is_some() {
                        items.push(MenuItem::new("Remove folder…", Remove(destination.clone())));
                    }
                }
                Some((subject, items))
            }
            _ => None,
        }
    }

    fn run_library_context_item(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(command) = self
            .library_context
            .as_ref()
            .and_then(|menu| menu.items.get(index))
            .map(|item| item.command.clone())
        else {
            return;
        };
        self.close_library_context(window, cx);
        match command {
            MenuCommand::EditSource => self.start_editing(window, cx),
            MenuCommand::Open(route) => self.follow_reader_route(route, None, window, cx),
            MenuCommand::Copy(value, message) => {
                cx.write_to_clipboard(ClipboardItem::new_string(value));
                self.show_context_feedback(message, cx);
            }
            MenuCommand::Place(kind, note) => self.begin_note_placement(kind, note, window, cx),
            MenuCommand::Pin(path) => {
                self.update_preference(UpdateViewPreference::ToggleFolderPin(path), cx);
            }
            MenuCommand::ToggleDrawingTools(page) => {
                if self.update_preference(page.toggle(), cx) {
                    self.focus_shell(window, cx);
                }
            }
            MenuCommand::MoveDrawingTools(page, edge) => {
                self.update_preference(page.move_to(edge), cx);
            }
            MenuCommand::Create(kind, route) => {
                self.open_library_creation_at(kind, &route, window, cx)
            }
            MenuCommand::Remove(Route::Note(id)) => self.confirm_note_removal(id, window, cx),
            MenuCommand::Remove(route) => self.confirm_folder_removal(&route, window, cx),
        }
    }

    pub(super) fn show_context_feedback(
        &mut self,
        message: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.library_context_feedback = Some(message.into());
        let timer = cx.background_executor().timer(Duration::from_secs(3));
        self.library_context_timer = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |this, cx| {
                this.library_context_feedback = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn step_library_context(&mut self, offset: isize, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.library_context {
            menu.selection =
                (menu.selection as isize + offset).rem_euclid(menu.items.len() as isize) as usize;
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(super) fn render_library_context(
        &self,
        menu: &LibraryContextMenu,
        cx: &mut Context<Self>,
    ) -> Div {
        let surface = afloat(div())
            .id("library-context-menu")
            .track_focus(&self.library_context_focus)
            .on_action(cx.listener(|this, _: &LibraryUp, _, cx| this.step_library_context(-1, cx)))
            .on_action(cx.listener(|this, _: &LibraryDown, _, cx| this.step_library_context(1, cx)))
            .on_action(cx.listener(|_, _: &LibraryLeft, _, cx| cx.stop_propagation()))
            .on_action(cx.listener(|_, _: &LibraryRight, _, cx| cx.stop_propagation()))
            .on_action(
                cx.listener(|this, _: &FocusPrevious, _, cx| this.step_library_context(-1, cx)),
            )
            .on_action(cx.listener(|this, _: &FocusNext, _, cx| this.step_library_context(1, cx)))
            .on_action(cx.listener(|this, _: &OpenSelected, window, cx| {
                cx.stop_propagation();
                if let Some(menu) = &this.library_context {
                    this.run_library_context_item(menu.selection, window, cx);
                }
            }))
            .occlude()
            .w(px(232.))
            .child(
                div()
                    .truncate()
                    .px(px(15.))
                    .pt(px(11.))
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(MUTED))
                    .child(menu.subject.clone()),
            )
            .child(
                menu_rows().children(menu.items.iter().enumerate().map(|(index, item)| {
                    div()
                        .id(("library-context-option", index))
                        .when(
                            matches!(item.command, MenuCommand::ToggleDrawingTools(_)),
                            |row| row.debug_selector(|| "toggle-drawing-tools".into()),
                        )
                        .when(
                            matches!(item.command, MenuCommand::MoveDrawingTools(..)),
                            |row| row.debug_selector(|| "move-drawing-tools".into()),
                        )
                        .cursor_pointer()
                        .min_h(self.metrics().menu_row)
                        .px(px(10.))
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .text_color(rgb(if matches!(item.command, MenuCommand::Remove(_)) {
                            DANGER
                        } else {
                            TEXT
                        }))
                        .when(index == menu.selection, |row| row.bg(rgb(BUTTON)))
                        .when(index != menu.selection, |row| {
                            row.hover(|row| row.bg(rgba(TINT)))
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.run_library_context_item(index, window, cx)
                        }))
                        .child(item.label)
                })),
            );
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("library-context-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_library_context(window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_library_context(window, cx);
                        }),
                    ),
            )
            .child(
                anchored()
                    .position(menu.position)
                    .snap_to_window()
                    .child(super::motion::popover("context-in", surface)),
            )
    }
}

pub(super) fn castle_link(route: &str) -> String {
    format!("castle://app{route}")
}

pub(super) fn wiki_link(source: &str, title: &str) -> String {
    format!(
        "[[{}|{title}]]",
        source.strip_suffix(".md").unwrap_or(source)
    )
}

pub(super) fn popup_item(
    app: &Entity<CastleApp>,
    cx: &App,
    label: &'static str,
    action: impl Fn(&mut CastleApp, &mut Window, &mut Context<CastleApp>) + 'static,
) -> PopupMenuItem {
    let epoch = app.read(cx).library_state.active_epoch();
    let app = app.downgrade();
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        let _ = app.update(cx, |view, cx| {
            if view.library_state.active_epoch() == epoch {
                action(view, window, cx);
            }
        });
    })
}

pub(super) fn popup_copy(
    app: &Entity<CastleApp>,
    cx: &App,
    label: &'static str,
    value: String,
    message: &'static str,
) -> PopupMenuItem {
    popup_item(app, cx, label, move |view, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
        view.show_context_feedback(message, cx);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::form_factor::FormFactor;
    use castle_app::SessionLauncher;
    use castle_runtime::{LibrarySession, LibrarySessionOptions, RuntimeEvent};
    use gpui_kit::test::TestWindowExt;
    use std::{fs, path::Path};

    #[gpui::test]
    fn note_menu_can_cancel_then_trash_and_restore_from_settings(cx: &mut gpui::TestAppContext) {
        exercise_note_trash(cx, FormFactor::Desktop);
    }

    #[gpui::test]
    fn phone_note_actions_can_trash_and_restore_a_note(cx: &mut gpui::TestAppContext) {
        exercise_note_trash(cx, FormFactor::Phone);
    }

    #[gpui::test]
    fn library_rows_and_open_phone_notes_show_placement_controls(cx: &mut gpui::TestAppContext) {
        for layout in [FormFactor::Desktop, FormFactor::Phone] {
            let (_temp, session, app, cx) = open_trip(cx, layout);
            for kind in [PlacementKind::Rename, PlacementKind::Move] {
                cx.update(|window, cx| {
                    app.update(cx, |app, cx| {
                        if matches!(kind, PlacementKind::Move) {
                            app.navigate(
                                Route::Library {
                                    section: Some("notes".into()),
                                    directory: vec![],
                                },
                                cx,
                            );
                        }
                        app.begin_note_placement(kind, "notes/trip".into(), window, cx);
                    });
                });
                cx.run_until_parked();
                cx.update(|window, cx| window.render_frame(cx));
                assert!(cx.debug_bounds("library-entry-name-input").is_some());
                cx.update(|window, cx| {
                    assert!(
                        window.find("submit-note-placement").bounds().right()
                            <= window.viewport_size().width
                    );
                    window.click("cancel-note-placement", cx);
                });
                cx.run_until_parked();
                assert!(cx.read(|cx| app.read(cx).note_placement.is_none()));
            }
            session.shutdown();
        }
    }

    #[gpui::test]
    fn phone_documents_can_create_a_note_from_the_action_row(cx: &mut gpui::TestAppContext) {
        let (_temp, session, app, cx) = open_trip(cx, FormFactor::Phone);
        app.update(cx, |app, cx| {
            app.navigate(
                Route::Library {
                    section: Some("notes".into()),
                    directory: vec![],
                },
                cx,
            );
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("phone-new-note", cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("cancel-library-creation").is_some());
        });
        cx.simulate_input("Packing");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click("submit-library-creation", cx);
        });
        cx.run_until_parked();
        assert!(session.client().read_source("notes/packing").is_ok());
        session.shutdown();
    }

    fn open_trip(
        cx: &mut gpui::TestAppContext,
        layout: FormFactor,
    ) -> (
        tempfile::TempDir,
        LibrarySession,
        Entity<CastleApp>,
        &mut gpui::VisualTestContext,
    ) {
        let temp = tempfile::tempdir().unwrap();
        let library = temp.path().join("library");
        let cache = temp.path().join("cache");
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        fs::create_dir_all(library.join("notes")).unwrap();
        fs::write(library.join("notes/trip.md"), "# Trip\n").unwrap();
        let project = crate::ui::import_test_project(&library);
        let (session, events) =
            LibrarySession::spawn(LibrarySessionOptions::new(project, &repo, &cache));
        let ready = loop {
            let event = events.recv_timeout(Duration::from_secs(30)).unwrap();
            if matches!(event, RuntimeEvent::LibraryReady { .. }) {
                break event;
            }
        };
        cx.update(crate::theme::init_kit);
        cx.update(crate::ui::bind_keys);
        let mut content = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                let mut app = CastleApp::with_layout(
                    SessionLauncher::new(&repo, &cache),
                    Ok(vec![]),
                    Ok(None),
                    layout,
                    cx,
                );
                app.library_chooser_visible = false;
                app.library_state.activate(session.epoch());
                app.library_state.apply(ready);
                app.client = Some(session.client());
                app.navigate(Route::Note("notes/trip".into()), cx);
                app.focus_shell(window, cx);
                app
            });
            content = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = content.unwrap();
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            window.resize(gpui::size(
                px(if layout.is_phone() { 390. } else { 1040. }),
                px(820.),
            ));
            window.render_frame(cx);
        });
        (temp, session, app, cx)
    }

    fn exercise_note_trash(cx: &mut gpui::TestAppContext, layout: FormFactor) {
        let (_temp, session, app, cx) = open_trip(cx, layout);
        for answer in ["Cancel", "Move to Trash"] {
            if layout.is_phone() {
                cx.update(|window, cx| {
                    window.render_frame(cx);
                    window.click("phone-note-actions", cx);
                });
            } else {
                cx.simulate_keystrokes("shift-f10");
            }
            cx.run_until_parked();
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let menu = app.library_context.as_ref().unwrap();
                    let index = menu
                        .items
                        .iter()
                        .position(|item| item.label == "Move to Trash…")
                        .unwrap();
                    app.run_library_context_item(index, window, cx);
                });
            });
            cx.run_until_parked();
            assert!(cx.has_pending_prompt());
            cx.simulate_prompt_answer(answer);
            cx.run_until_parked();
            if answer == "Cancel" {
                assert!(session.client().read_source("notes/trip").is_ok());
            }
        }
        assert!(session.client().read_source("notes/trip").is_err());
        assert!(cx.read(|cx| app.read(cx).route.is_library()));
        if layout.is_phone() {
            app.update(cx, |app, cx| app.show_trash(cx));
        } else {
            for selector in ["castle-settings", "view-project", "open-trash"] {
                let target = cx.debug_bounds(selector).unwrap().center();
                cx.simulate_click(target, gpui::Modifiers::default());
                cx.run_until_parked();
            }
        }
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.click(("restore-trash", 0usize), cx);
        });
        cx.run_until_parked();
        assert_eq!(
            session.client().read_source("notes/trip").unwrap().markdown,
            "# Trip\n"
        );
        assert!(session.client().trash_items().unwrap().is_empty());
        session.shutdown();
    }
}
