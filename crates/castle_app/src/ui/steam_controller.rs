//! Foreground-only Steam Controller (2026) support on macOS.
mod input;
mod native;
mod pointer;
#[cfg(test)]
mod tests;

use std::{fs, path::Path};

use gpui::{Context, Div, Task, Window, div, prelude::*, px, rgb};

use self::input::Command;
use super::{
    CastleApp,
    actions::{self, NextTask, PreviousTask},
    controls::{button, switch},
    route_history::HistoryDirection,
};
use crate::theme::{DANGER, MUTED, PROGRESS, SUCCESS, WAITING};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transport {
    Usb,
    Bluetooth,
    Puck,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Status {
    #[default]
    Disconnected,
    Detected(Transport),
    Waiting(Transport),
    Connected(Transport),
    Unavailable,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Disconnected => "No Steam Controller or Puck detected",
            Self::Detected(Transport::Puck) => "Steam Controller Puck detected",
            Self::Detected(Transport::Usb) => "Steam Controller detected over USB",
            Self::Detected(Transport::Bluetooth) => "Steam Controller detected over Bluetooth",
            Self::Waiting(Transport::Puck) => "Puck detected. Wake your controller to connect.",
            Self::Waiting(_) => "Steam Controller detected. Waiting for input.",
            Self::Connected(Transport::Usb) => "Connected via USB",
            Self::Connected(Transport::Bluetooth) => "Connected via Bluetooth",
            Self::Connected(Transport::Puck) => "Connected via Steam Controller Puck",
            Self::Unavailable => {
                "Couldn’t open the controller. Quit other controller apps and retry."
            }
        }
    }
}

enum Event {
    Status(Status),
    Command(Command),
}

#[derive(Default)]
pub(super) struct Controller {
    enabled: bool,
    suggest_setup: bool,
    access: bool,
    status: Status,
    cursor: Option<gpui::Point<gpui::Pixels>>,
    session: Option<(native::Monitor, Task<()>)>,
}

const PREFERENCE: &str = "steam-controller.json";

impl Controller {
    pub(super) fn new(root: &Path) -> Self {
        let preference = fs::read(root.join(PREFERENCE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        Self {
            enabled: preference.unwrap_or(false),
            suggest_setup: preference.is_none(),
            ..Self::default()
        }
    }
}

impl CastleApp {
    pub(crate) fn install_controller(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.observe_window_activation(window, Self::refresh_controller)
            .detach();
        self.refresh_controller(window, cx);
    }

    fn refresh_controller(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Dropping the task discards any input queued before losing focus.
        self.controller.session = None;
        self.controller.cursor = None;
        if !window.is_window_active() {
            return;
        }
        self.controller.access = native::has_access();
        self.controller.status = Status::Disconnected;
        let capture = self.controller.enabled && self.controller.access;
        let (sender, receiver) = async_channel::unbounded();
        if let Some(monitor) = native::Monitor::start(capture, sender) {
            let task = cx.spawn_in(window, async move |this, cx| {
                while let Ok(event) = receiver.recv().await {
                    if this
                        .update_in(cx, |app, window, cx| match event {
                            Event::Status(status) => app.controller_status(status, cx),
                            Event::Command(command) => app.controller_command(command, window, cx),
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
            self.controller.session = Some((monitor, task));
        } else {
            self.controller.status = Status::Unavailable;
        }
        cx.notify();
    }

    fn controller_status(&mut self, status: Status, cx: &mut Context<Self>) {
        if self.controller.status == status {
            return;
        }
        self.controller.status = status;
        if !matches!(status, Status::Connected(_)) {
            self.controller.cursor = None;
        }
        if self.controller.suggest_setup && matches!(status, Status::Detected(_)) {
            self.controller.suggest_setup = false;
            if !self.view_settings.open && self.library_context_feedback.is_none() {
                self.show_context_feedback(
                    format!("{}. Enable it in Settings → Controller.", status.label()),
                    cx,
                );
            }
        }
        cx.notify();
    }

    fn use_controller(&mut self, enabled: &bool, window: &mut Window, cx: &mut Context<Self>) {
        let root = self.launcher.cache_root();
        let save = fs::create_dir_all(root)
            .and_then(|_| fs::write(root.join(PREFERENCE), enabled.to_string()));
        if let Err(error) = save {
            self.show_context_feedback(format!("Couldn’t save controller settings. {error}"), cx);
        }
        self.controller.enabled = *enabled;
        self.controller.suggest_setup = false;
        if *enabled {
            native::request_access();
        }
        self.refresh_controller(window, cx);
    }

    fn controller_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use Command::*;
        if !window.is_window_active()
            || window.has_active_prompt()
            || self.close_prompt_open
            || self.switching_library
            || cx.has_active_drag()
        {
            return;
        }
        if let Pointer { dx, dy, click } = command {
            self.controller_pointer(dx, dy, click, window, cx);
            return;
        }
        if let Scroll(delta) = command
            && self.scroll_at_cursor(delta, window, cx)
        {
            return;
        }
        if self.controller.cursor.take().is_some() {
            cx.notify();
        }
        if self.library_chooser_visible {
            return;
        }
        if self.search_palette.is_some() {
            match command {
                Up => self.step_search_selection(-1, cx),
                Down => self.step_search_selection(1, cx),
                Open => self.open_search_result(&actions::OpenSearchResult, window, cx),
                Back | Search => self.cancel(&actions::Cancel, window, cx),
                _ => {}
            }
            return;
        }
        if self.view_settings.open || self.library_context.is_some() || self.note_history_open {
            if command == Back {
                self.cancel(&actions::Cancel, window, cx);
            }
            return;
        }
        if self.library_creation.is_some()
            || self.note_placement.is_some()
            || self.editor.is_some()
            || self.library_state.snapshot().is_none()
        {
            return;
        }
        // Do not synthesize keystrokes, especially Return in a terminal, chat
        // composer, approval prompt or editor. Scroll notes without moving the caret.
        let contexts = window.context_stack();
        let in_context = |key| contexts.iter().any(|context| context.contains(key));
        if [
            "CastleTerminal",
            "CastleAgentApproval",
            "PopupMenu",
            "CastleWidget",
            "CastleInk",
        ]
        .into_iter()
        .any(in_context)
        {
            return;
        }
        if let Scroll(delta) = command {
            if self.route.is_note() {
                self.scroll_note(delta, cx);
            }
            return;
        }
        if (in_context("CastleTextInput") || in_context("Input")) && !in_context("CastleAgentDraft")
        {
            if command == Back {
                self.focus_shell(window, cx);
            }
            return;
        }
        match command {
            PreviousApp | NextApp => {
                self.step_app_tab(if command == NextApp { 1 } else { -1 }, window, cx);
            }
            Search => self.toggle_search_palette(&actions::ToggleSearchPalette, window, cx),
            Sidebar => self.toggle_sidebar(cx),
            Back => self.traverse_route_history(HistoryDirection::Back, window, cx),
            Up | Down if in_context("CastleTasks") => {
                if command == Up {
                    window.dispatch_action(Box::new(PreviousTask), cx);
                } else {
                    window.dispatch_action(Box::new(NextTask), cx);
                }
            }
            Up | Down if self.route.is_note() => {
                self.scroll_note(if command == Down { 96. } else { -96. }, cx);
            }
            _ if self.route.is_library() => {
                self.focus_shell(window, cx);
                match command {
                    Up => self.library_up(&actions::LibraryUp, window, cx),
                    Down => self.library_down(&actions::LibraryDown, window, cx),
                    Left => self.library_left(&actions::LibraryLeft, window, cx),
                    Right => self.library_right(&actions::LibraryRight, window, cx),
                    Open => self.open_selected(&actions::OpenSelected, window, cx),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn scroll_note(&self, delta: f32, cx: &mut Context<Self>) {
        if let Some(note) = &self.open_note {
            note.scroll_by(px(delta), cx);
        } else {
            let mut offset = self.note_scroll.offset();
            offset.y = (offset.y - px(delta)).clamp(-self.note_scroll.max_offset().y, px(0.));
            self.note_scroll.set_offset(offset);
            cx.notify();
        }
    }

    pub(super) fn controller_settings(&self, cx: &mut Context<Self>) -> Div {
        let controller = &self.controller;
        let status = controller.status;
        let needs_access = controller.enabled && !controller.access;
        let help = if needs_access {
            "Allow Castle in Privacy & Security → Input Monitoring. Reopen Castle if asked."
        } else if controller.access {
            "When enabled, only Castle receives controller input while this window is active."
        } else {
            "macOS requires Input Monitoring. When enabled, only Castle receives controller input while this window is active."
        };
        let bindings = [
            ("D-pad or left stick", "Browse"),
            ("A / B", "Open / Back"),
            ("X / Y", "Sidebar / Search"),
            ("L1 / R1", "Previous / Next app"),
            ("Left pad or right stick", "Scroll"),
            ("Right pad", "Point / Press to click"),
        ];
        div()
            .flex()
            .flex_col()
            .p_2()
            .gap_1()
            .text_sm()
            .child(
                switch("steam-controller-enabled", "Use Steam Controller", controller.enabled)
                    .on_change(cx.listener(Self::use_controller)),
            )
            .child(
                div()
                    .debug_selector(|| "controller-status".into())
                    .text_color(rgb(match status {
                        Status::Connected(_) => SUCCESS,
                        Status::Waiting(_) => WAITING,
                        Status::Detected(_) => PROGRESS,
                        Status::Unavailable => DANGER,
                        Status::Disconnected => MUTED,
                    }))
                    .child(status.label()),
            )
            .child(div().text_color(rgb(MUTED)).child(help))
            .when(needs_access, |panel| {
                panel.child(button("controller-access", "Open Input Monitoring").on_click(
                    |_, _, cx| {
                        cx.open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent")
                    },
                ))
            })
            .when(status == Status::Unavailable, |panel| {
                panel.child(button("controller-retry", "Retry").on_click(
                    cx.listener(|app, _, window, cx| app.refresh_controller(window, cx)),
                ))
            })
            .child(super::panel::joint())
            .children(bindings.map(|(control, action)| {
                div()
                    .flex()
                    .justify_between()
                    .child(control)
                    .child(div().text_color(rgb(MUTED)).child(action))
            }))
    }
}
