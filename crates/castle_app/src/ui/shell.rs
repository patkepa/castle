use gpui::{
    BoxShadow, Context, FontWeight, MouseButton, NavigationDirection, Render, Window, deferred,
    div, prelude::*, px, rgb,
};

use super::{
    CastleApp,
    actions::{
        FocusNext, FocusPrevious, FocusRegionLeft, FocusRegionRight, FocusSidebar, NavigateBack,
        NavigateForward, NextAppTab, PreviousAppTab, TogglePlaylistFullscreen, ToggleSidebar,
    },
    app_menu::{
        MarkdownHelp, Minimize, NewItem, NewNote, NewProject, OpenFile, OpenSettings,
        SaveProjectCopy, SwitchLibrary, Zoom,
    },
    brick,
    file_dialog::ProjectSave,
    library_creation::EntryKind,
    motion,
    panel::edge,
    route_history::HistoryDirection,
};
use crate::theme::{CANVAS, TEXT, UI_FONT, UI_LINE, UI_SIZE};

impl Render for CastleApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let start = brick::SHOWS_FRAME_TIMES.then(std::time::Instant::now);
        #[cfg(target_os = "macos")]
        super::keyboard_focus::install(window, cx);
        #[cfg(target_os = "ios")]
        {
            unsafe extern "C" {
                fn castle_reduce_motion() -> bool;
            }
            if self.on_tablet() {
                self.install_pencil_dictation(window, cx);
            }
            // UIKit settings can change while the scene is backgrounded.
            cx.set_reduce_motion(unsafe { castle_reduce_motion() });
        }
        if cfg!(target_os = "macos") {
            let title = self
                .project_name()
                .map_or_else(|| "Castle".into(), |name| format!("{name} — Castle"));
            if window.window_title() != title {
                window.set_window_title(&title);
            }
        }
        // The chooser's focused row disappears while a project opens. Keep
        // keyboard commands routed through this window between projects.
        if self.switching_library && !self.shell_focus.is_focused(window) {
            self.focus_shell(window, cx);
        }
        self.journal_task_form(cx);
        self.observe_task_activation(window, cx);
        self.observe_presence(window, cx);
        self.refresh_phone_task_text(window, cx);
        self.open_pending_request(window, cx);
        self.check_dictation(window);
        let heading = self.pending_heading.take();
        self.open_linked_calendar_event(window, cx);
        self.ensure_external_calendars(window, cx);
        self.ensure_calendar_ink(cx);
        self.ensure_note_ink(cx);
        self.animate_people_graph(window, cx);
        self.animate_canvas(window, cx);
        self.ensure_canvas_catalog(cx);
        self.ensure_sheets(cx);
        if self.policy().remote_agents {
            self.ensure_remote_agents(window, cx);
        } else if castle_runtime::coding::SUPPORTED {
            self.ensure_code(window, cx);
        }
        self.reconcile_playlist_note_panel();
        self.sync_view_settings(window);
        self.animate_sidebar(window, cx);
        self.animate_library(window, cx);
        self.animate_tasks(window, cx);
        self.animate_search(window, cx);
        let feedback = self.library_context_feedback.clone().or_else(|| {
            self.library_state.checkpoint_pending().then(|| {
                "Changes saved. Keep the project and its journal together while Castle retries the checkpoint.".into()
            })
        });
        let fade = motion::change(feedback.clone(), motion::FADE, window, cx);
        let toast = match (feedback, fade) {
            (Some(message), fade) => Some((message, fade.map_or(1., |(_, t)| t))),
            (None, Some((Some(message), t))) => Some((message, 1. - t)),
            _ => None,
        };
        if self.search_palette.is_some() || self.view_settings.open || self.editor.is_some() {
            self.library_context = None;
        }
        if self.search_palette.is_some()
            || self.library_chooser_visible
            || self.view_settings.open
            || self.library_context.is_some()
        {
            self.hide_provider_player();
        }
        let fullscreen = self.prepare_playlist_fullscreen(window, cx);
        let has_bar = fullscreen.is_none() && self.phone.is_none();
        if fullscreen.is_none() {
            let offline = !self.library_chooser_visible && self.project_cloud.offline();
            self.brick.update_light(offline, window, cx);
        }
        let search = self.search_layer(has_bar, window, cx);
        let dialog = self
            .library_dialog(window, cx)
            .or_else(|| self.new_task_dialog(window, cx))
            .or_else(|| self.calendars_dialog(window, cx));
        // How high the white has to fly when something covers the page.
        // An on-page search palette carries its own flight. Otherwise the
        // phone orders its offers from the dock up through the front layer.
        let flight = if dialog.is_some() {
            None
        } else if self.on_phone() && fullscreen.is_none() && search.is_none() {
            Some(95)
        } else if !has_bar {
            None
        } else if search.is_some() {
            Some(3)
        } else {
            self.view_settings.covers_page().then_some(95)
        };
        if self.on_tablet() {
            #[cfg(target_os = "ios")]
            if fullscreen.is_none() {
                super::tablet::native::listen(self.top_bar_height(), window, cx);
            }
            self.animate_app_swipe(fullscreen.is_some(), window, cx);
        }
        let shell = div()
            .when(self.on_tablet(), |shell| {
                shell.child(super::tablet::hold::continuation(cx))
            })
            .key_context(self.playlist_key_context())
            .map(|shell| self.task_browse_keys(shell, cx))
            .map(|shell| self.people_browse_keys(shell, cx))
            .when(
                self.route == crate::route::Route::Code && self.can_navigate_from_shell(),
                |shell| {
                    // A disappearing control can leave GPUI without a dispatch
                    // path for the Agents shortcuts. Keep typing opt-in.
                    window.use_keyed_state("agents-focus", cx, |window, cx| {
                        cx.on_focus_lost(window, |shell: &mut gpui::FocusHandle, window, cx| {
                            // A diff comment can keep focus while it scrolls into view.
                            if window.focused(cx).is_none() {
                                window.focus(shell, cx);
                            }
                        })
                        .detach();
                        self.shell_focus.clone()
                    });
                    if self.policy().remote_agents {
                        return shell
                            .key_context("Castle CastleAgents")
                            .on_action(cx.listener(Self::cycle_remote_thread))
                            .on_action(cx.listener(Self::remote_changes_key))
                            .capture_key_down(cx.listener(Self::remote_key));
                    }
                    #[cfg(not(target_os = "ios"))]
                    let shell = shell.on_action(cx.listener(Self::toggle_code_terminal));
                    shell
                        .key_context("Castle CastleAgents")
                        .on_action(cx.listener(Self::cycle_agent_thread))
                        .on_action(cx.listener(Self::toggle_agent_changes))
                },
            )
            .track_focus(&self.shell_focus)
            .on_action(cx.listener(Self::toggle_dictation))
            .capture_key_down(cx.listener(Self::dictation_down))
            .capture_key_up(cx.listener(Self::dictation_up))
            .on_action(cx.listener(|this, _: &NewItem, window, cx| {
                if this.route == crate::route::Route::Code {
                    if this.can_navigate_from_shell() {
                        if this.policy().remote_agents {
                            this.new_remote_thread(cx);
                        } else {
                            this.new_thread(window, cx);
                        }
                    }
                } else {
                    window.dispatch_action(Box::new(NewNote), cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NewNote, window, cx| {
                if this.can_create_library_entry(EntryKind::Note) && this.search_palette.is_none() {
                    this.close_view_settings(window, cx);
                    this.open_library_creation(EntryKind::Note, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                if this.library_state.snapshot().is_some()
                    && !this.library_chooser_visible
                    && this.search_palette.is_none()
                {
                    if this.phone_shows_tabs() {
                        this.select_phone_tab(super::phone::PhoneTab::Settings, cx);
                        this.focus_shell(window, cx);
                    } else {
                        this.open_settings_modal(window, cx);
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &NewProject, _, cx| {
                this.save_project_as(ProjectSave::Create, cx)
            }))
            .on_action(cx.listener(|this, _: &SaveProjectCopy, _, cx| {
                if this.client.is_some() {
                    this.save_project_as(ProjectSave::Copy, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenFile, _, cx| this.pick_desktop_file(cx)))
            .on_action(cx.listener(|this, _: &SwitchLibrary, _, cx| this.show_library_chooser(cx)))
            .on_action(cx.listener(|this, _: &MarkdownHelp, window, cx| {
                this.open_markdown_help(window, cx);
            }))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .on_action(cx.listener(Self::zoom_ui))
            .on_action(cx.listener(|this, _: &FocusNext, window, cx| {
                if this.search_palette.is_some() {
                    this.step_search_selection(1, cx);
                } else {
                    window.focus_next(cx);
                    this.scroll_focused_playlist_row(window);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                if this.search_palette.is_some() {
                    this.step_search_selection(-1, cx);
                } else {
                    window.focus_prev(cx);
                    this.scroll_focused_playlist_row(window);
                }
            }))
            .on_action(cx.listener(Self::focus_search))
            .on_action(cx.listener(Self::toggle_search_palette))
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| {
                // On the phone the sidebar shortcut opens the destination menu.
                if this.on_phone() {
                    this.toggle_phone_destinations(window, cx);
                } else {
                    this.toggle_sidebar_from_window(window, cx);
                }
            }))
            .on_action(cx.listener(Self::open_search_result))
            .on_action(cx.listener(Self::find_next_action))
            .on_action(cx.listener(Self::find_previous_action))
            .when(fullscreen.is_none(), |shell| {
                shell
                    .on_action(cx.listener(|this, _: &FocusSidebar, window, cx| {
                        this.focus_sidebar(window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &FocusRegionLeft, window, cx| {
                        this.focus_sidebar_region(window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &FocusRegionRight, window, cx| {
                        this.focus_main_region(window, cx);
                    }))
                    .on_action(cx.listener(
                        |this, _: &super::actions::PreviousDocument, window, cx| {
                            this.step_document(-1, window, cx)
                        },
                    ))
                    .on_action(
                        cx.listener(|this, _: &super::actions::NextDocument, window, cx| {
                            this.step_document(1, window, cx)
                        }),
                    )
                    .on_action(cx.listener(|this, _: &PreviousAppTab, window, cx| {
                        this.step_app_tab(-1, window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &NextAppTab, window, cx| {
                        this.step_app_tab(1, window, cx);
                    }))
                    .on_action(cx.listener(Self::library_up))
                    .on_action(cx.listener(Self::library_down))
                    .on_action(cx.listener(Self::library_left))
                    .on_action(cx.listener(Self::library_right))
                    .on_action(cx.listener(Self::open_selected))
                    .on_action(cx.listener(Self::keyboard_library_context))
                    .on_action(cx.listener(|this, _: &NavigateBack, window, cx| {
                        this.traverse_route_history(HistoryDirection::Back, window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &NavigateForward, window, cx| {
                        this.traverse_route_history(HistoryDirection::Forward, window, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Navigate(NavigationDirection::Back),
                        cx.listener(|this, _, window, cx| {
                            this.traverse_route_history(HistoryDirection::Back, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Navigate(NavigationDirection::Forward),
                        cx.listener(|this, _, window, cx| {
                            this.traverse_route_history(HistoryDirection::Forward, window, cx);
                        }),
                    )
            })
            .on_action(
                cx.listener(|this, _: &TogglePlaylistFullscreen, window, cx| {
                    this.toggle_playlist_fullscreen(window, cx);
                }),
            )
            .on_action(cx.listener(Self::submit_library_entry))
            .on_action(cx.listener(Self::toggle_edit))
            .on_action(cx.listener(Self::save_note))
            .on_action(cx.listener(Self::cancel))
            .size_full()
            .flex()
            .overflow_hidden()
            .bg(rgb(CANVAS))
            .font_family(UI_FONT)
            .text_size(px(UI_SIZE))
            .line_height(px(UI_LINE))
            .text_color(rgb(TEXT));
        #[cfg(target_os = "ios")]
        let shell = {
            let insets = window.insets();
            let effective = insets.effective();
            shell
                .pt(effective.top)
                .pr(effective.right)
                .pb(effective.bottom)
                .pl(effective.left)
        };
        #[cfg(target_os = "macos")]
        let shell = shell.children(self.controller_cursor(window));
        let shell = match fullscreen {
            Some(player) => shell.child(player),
            None if let Some(phone) = &self.phone => {
                shell.child(self.render_phone(phone, heading.as_deref(), window, cx))
            }
            None => shell.child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(self.render_top_bar(window, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .relative()
                            .flex()
                            .when(!self.view_settings.narrow, |row| {
                                row.children(self.render_sidebar_beside(cx))
                            })
                            .child(self.tablet_page(
                                self.render_main(heading.as_deref(), window, cx),
                                window,
                                cx,
                            ))
                            // Over the bar and the page, but under everything
                            // that can cover them.
                            .when(flight.is_none() && dialog.is_none(), |row| {
                                row.child(self.brick.flight())
                            })
                            .when(self.view_settings.narrow, |row| {
                                row.children(self.render_sidebar_overlay(cx))
                            })
                            .map(|body| self.tablet_body(body, cx))
                            .map(|body| self.app_swipe_body(body))
                            .children(self.search_dimming().map(deferred)),
                    ),
            ),
        }
        .children(search.map(deferred))
        .when(self.view_settings.open, |shell| {
            // Keep the outside click that dismisses the popover off the page underneath.
            shell.child(self.settings_overlay(window, cx))
        })
        // The white goes to the search or the settings and back over the page.
        .when_some(flight, |shell, priority| {
            shell.child(deferred(self.brick.flight()).with_priority(priority))
        })
        .when_some(toast, |shell, (message, shown)| {
            // A stone that comes up from below the window.
            let depth = BoxShadow::new(px(0.), px(14.), rgb(brick::GROUND).into());
            shell.child(deferred(
                div()
                    .absolute()
                    .bottom(px(20. - 28. * (1. - shown)))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .opacity(shown)
                    .child(
                        div()
                            .debug_selector(|| "feedback-toast".into())
                            .max_w(gpui::relative(0.9))
                            .px(px(16.))
                            .py(px(10.))
                            .rounded(px(7.))
                            .bg(rgb(brick::HELD))
                            .shadow(vec![edge(), depth.blur_radius(px(40.))])
                            .font_weight(FontWeight::MEDIUM)
                            .child(message),
                    ),
            ))
        })
        .when_some(self.library_context.as_ref(), |shell, menu| {
            shell.child(deferred(self.render_library_context(menu, cx)))
        })
        .children(
            self.dictation_overlay(window, cx)
                .map(|view| deferred(view).with_priority(100)),
        )
        .children(start.map(|start| self.brick.frame_times(start)));
        // A modal has its own focus scope. Shell shortcuts and tab traversal
        // must not reach the page behind it.
        match dialog {
            Some(dialog) => div().size_full().child(shell).child(dialog),
            None => shell,
        }
    }
}
