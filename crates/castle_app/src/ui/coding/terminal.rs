//! Interactive shells belong to the window and checkout. A chat changing
//! worktrees must never redirect keystrokes to the previous shell.
mod display;
mod input;
mod session;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

use alacritty_terminal::tty::Shell;
use gpui::{
    AnimationExt, App, Bounds, Context, Corners, CursorStyle, Div, DragMoveEvent, Empty, Entity,
    FocusHandle, KeyBinding, MouseButton, NoAction, Pixels, PromptLevel, SpringAnimation, Window,
    div, prelude::*, px, rgb,
};
use gpui_kit::component::{Selectable, button::Button};

use super::{
    CastleApp, Coding, Workspace,
    projects::name,
    view::{caption, column, row},
};
use crate::theme::*;
use crate::ui::{
    brick::{self, Brick},
    controls::{button, icon_button, toolbar_button, words},
    icons::glyph,
    motion,
    text_input::{Copy, Paste},
};
use session::Session;

gpui::actions!(castle, [ToggleTerminal]);

pub(in crate::ui) fn bind_keys(cx: &mut App) {
    let terminal = Some("CastleTerminal");
    cx.bind_keys([
        KeyBinding::new("cmd-j", ToggleTerminal, Some("CastleAgents")),
        KeyBinding::new("ctrl-`", ToggleTerminal, Some("CastleAgents")),
        KeyBinding::new("cmd-c", Copy, terminal),
        KeyBinding::new("cmd-v", Paste, terminal),
        KeyBinding::new("ctrl-shift-c", Copy, terminal),
        KeyBinding::new("ctrl-shift-v", Paste, terminal),
    ]);
    // GPUI resolves actions before key-down. Leave these keys for the PTY,
    // except Shift+Up/Down, which switch chats across the Agents tab.
    cx.bind_keys(
        [
            "enter",
            "tab",
            "shift-tab",
            "escape",
            "left",
            "right",
            "up",
            "down",
            "shift-left",
            "shift-right",
            "alt-left",
            "alt-right",
            "ctrl-b",
            "ctrl-k",
            "ctrl-shift-b",
            "ctrl-tab",
            "ctrl-shift-tab",
            "f6",
            "shift-f10",
        ]
        .map(|key| KeyBinding::new(key, NoAction, terminal)),
    );
}

#[derive(Default)]
pub(super) struct Terminals {
    by_checkout: HashMap<PathBuf, Slot>,
    height: Option<Pixels>,
}

#[derive(Default)]
struct Slot {
    tabs: Vec<Entity<Terminal>>,
    selected: usize,
    open: bool,
    scroll: gpui::ScrollHandle,
}

impl Slot {
    fn active(&self) -> &Entity<Terminal> {
        &self.tabs[self.selected]
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut App) {
        self.selected = index;
        self.scroll.scroll_to_item(index);
        window.focus(&self.active().read(cx).focus.clone(), cx);
    }
}

impl Terminals {
    pub(super) fn running(&self, cx: &App) -> bool {
        self.by_checkout
            .values()
            .flat_map(|slot| &slot.tabs)
            .any(|view| !view.read(cx).exited)
    }

    pub(super) fn forget(&mut self, checkout: &Path) {
        self.by_checkout.remove(checkout);
    }
}

impl Coding {
    fn terminal(&self) -> Option<&Slot> {
        let path = self.threads.get(self.selected)?.checkout()?;
        self.terminals.by_checkout.get(path)
    }

    /// Whether the selected thread's terminal is showing.
    pub(super) fn terminal_open(&self) -> bool {
        self.terminal().is_some_and(|slot| slot.open)
    }
}

struct Terminal {
    /// The white is the cursor while the terminal has the keyboard.
    brick: Brick,
    session: Session,
    focus: FocusHandle,
    folder: Workspace,
    bounds: Bounds<Pixels>,
    cursor: Bounds<Pixels>,
    cell_width: Pixels,
    scroll_remainder: Pixels,
    marked: String,
    exited: bool,
    command: Option<String>,
    _updates: gpui::Task<()>,
}

struct ResizeTerminal;

enum Control {
    Add,
    Cycle(bool),
    Hide,
    Restart,
    End,
}

impl gpui::EventEmitter<Control> for Terminal {}

impl CastleApp {
    pub(super) fn code_terminal_button(&self, cx: &Context<Self>) -> Button {
        let open = self.coding.terminal().is_some_and(|slot| slot.open);
        toolbar_button("code-terminal-toggle")
            .debug_selector(|| "code-terminal-toggle".into())
            .accessibility_label("Toggle terminal")
            .tooltip("Toggle terminal (⌘J or Ctrl+`)")
            .flex_1()
            .min_w_0()
            .h(self.metrics().sidebar_row)
            .p_0()
            .toggled(open)
            .selected(open)
            .rounded(px(7.))
            .when(open, |button| button.bg(rgb(RAISED)))
            .child(glyph("terminal", 14., if open { TEXT } else { MUTED }))
            .child(
                div()
                    .text_size(px(UI_SIZE))
                    .text_color(rgb(if open { TEXT } else { QUIET }))
                    .child("Terminal"),
            )
            .on_click(cx.listener(|app, _, window, cx| {
                app.close_sidebar_overlay(cx);
                app.toggle_code_terminal(&ToggleTerminal, window, cx)
            }))
    }

    pub(in crate::ui) fn toggle_code_terminal(
        &mut self,
        _: &ToggleTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(folder) = self
            .coding
            .threads
            .get(self.coding.selected)
            .and_then(|t| t.place())
            .cloned()
        else {
            return;
        };
        if let Some(slot) = self.coding.terminals.by_checkout.get_mut(folder.checkout()) {
            slot.open = !slot.open;
            if slot.open {
                slot.select(slot.selected, window, cx);
            } else {
                self.focus_after_terminal(window, cx);
            }
        } else {
            self.start_terminal(folder, false, None, window, cx);
        }
        self.close_sidebar_overlay(cx);
        cx.notify();
    }

    fn focus_after_terminal(&self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.coding.current();
        if self.coding.open() && !t.waiting() && t.panel == super::Panel::None {
            self.focus_thread_draft(window, cx);
        } else {
            // In particular, hiding a shell must not make Return approve a request.
            self.focus_shell(window, cx);
        }
    }

    /// Only an explicit submission in the local composer can run a command.
    /// Never type into an existing shell, which might be running another program.
    pub(super) fn run_chat_command(
        &mut self,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = self.coding.current();
        if self.chooser_open
            || self.search_palette.is_some()
            || !self.coding.open()
            || t.picking(cx)
            || t.repo.action
            || t.waiting()
            || !matches!(t.activity, super::Activity::Idle | super::Activity::Working)
        {
            return;
        }
        let Some(folder) = t.place().cloned() else {
            return;
        };
        if command.is_empty() || command.contains(['\n', '\r', '\0']) {
            self.coding.current_mut().notice = Some("Enter one shell command after !".into());
        } else if self.start_terminal(folder, false, Some(command), window, cx) {
            let t = self.coding.current_mut();
            t.history = None;
            t.set_draft(String::new(), window, cx);
            self.coding.dirty = true;
        }
        cx.notify();
    }

    fn start_terminal(
        &mut self,
        folder: Workspace,
        replace: bool,
        command: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let checkout = folder.checkout().to_owned();
        if self.coding.projects.removing.contains(&checkout) {
            return false;
        }
        // Alacritty picks the user's login shell on macOS and the platform
        // default elsewhere. Tests use a plain interactive shell with no profile.
        let shell = if let Some(command) = command {
            #[cfg(unix)]
            let shell = Shell::new("/bin/sh".into(), vec!["-c".into(), command.into()]);
            #[cfg(windows)]
            let shell = Shell::new(
                "cmd.exe".into(),
                vec!["/D".into(), "/C".into(), command.into()],
            );
            Some(shell)
        } else if cfg!(all(test, unix)) {
            Some(Shell::new("/bin/sh".into(), vec!["-i".into()]))
        } else {
            None
        };
        let (session, wake) = match Session::start(&folder, shell) {
            Ok(session) => session,
            Err(error) => {
                self.coding.current_mut().notice = Some(format!("Couldn’t open terminal. {error}"));
                return false;
            }
        };
        let brick = self.brick.clone();
        let view = cx.new(|cx: &mut Context<Terminal>| {
            let updates = cx.spawn(async move |view, cx| {
                while wake.recv().await.is_ok() {
                    if view.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(8))
                        .await;
                }
                let _ = view.update(cx, |term, cx| {
                    term.exited = true;
                    cx.notify();
                });
            });
            Terminal {
                brick,
                session,
                focus: cx.focus_handle(),
                folder,
                exited: false,
                command: command.map(str::to_owned),
                _updates: updates,
                bounds: Default::default(),
                cursor: Default::default(),
                cell_width: px(8.),
                scroll_remainder: px(0.),
                marked: String::new(),
            }
        });
        cx.subscribe_in(&view, window, |app, view, control, window, cx| {
            if !app
                .coding
                .terminal()
                .is_some_and(|s| s.open && s.active() == view)
            {
                return;
            }
            match control {
                Control::Hide => app.toggle_code_terminal(&ToggleTerminal, window, cx),
                Control::Add | Control::Restart => {
                    let restart = matches!(control, Control::Restart);
                    if !restart || view.read(cx).exited {
                        let folder = app.coding.current().place().unwrap().clone();
                        app.start_terminal(folder, restart, None, window, cx);
                        cx.notify();
                    }
                }
                Control::Cycle(forward) => {
                    let slot = app.coding.terminal().unwrap();
                    let n = slot.tabs.len();
                    let next = (slot.selected + if *forward { 1 } else { n - 1 }) % n;
                    app.select_terminal(&slot.tabs[next].clone(), window, cx);
                }
                Control::End => app.end_terminal(view, window, cx),
            }
        })
        .detach();
        let slot = self
            .coding
            .terminals
            .by_checkout
            .entry(checkout)
            .or_default();
        let index = if replace {
            slot.tabs[slot.selected] = view;
            slot.selected
        } else {
            slot.tabs.push(view);
            slot.tabs.len() - 1
        };
        slot.open = true;
        slot.select(index, window, cx);
        true
    }

    fn select_terminal(
        &mut self,
        view: &Entity<Terminal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = view.read(cx).folder.checkout();
        if self.coding.current().checkout() == Some(path)
            && let Some(slot) = self.coding.terminals.by_checkout.get_mut(path)
            && slot.open
            && let Some(index) = slot.tabs.iter().position(|tab| tab == view)
        {
            slot.select(index, window, cx);
            cx.notify();
        }
    }

    // A confirmation can arrive after switching tabs or even checkouts.
    fn remove_terminal(
        &mut self,
        path: &Path,
        id: gpui::EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .coding
            .threads
            .get(self.coding.selected)
            .and_then(|t| t.checkout())
            == Some(path);
        let Some(slot) = self.coding.terminals.by_checkout.get_mut(path) else {
            return;
        };
        let Some(index) = slot.tabs.iter().position(|view| view.entity_id() == id) else {
            return;
        };
        let refocus = current && slot.open && slot.selected == index;
        slot.tabs.remove(index);
        if slot.tabs.is_empty() {
            self.coding.terminals.forget(path);
            if refocus {
                self.focus_after_terminal(window, cx);
            }
        } else {
            slot.selected = if index < slot.selected {
                slot.selected - 1
            } else {
                slot.selected.min(slot.tabs.len() - 1)
            };
            if refocus {
                slot.select(slot.selected, window, cx);
            }
        }
        cx.notify();
    }

    fn end_terminal(
        &mut self,
        view: &Entity<Terminal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let terminal = view.read(cx);
        let path = terminal.folder.checkout().to_owned();
        if terminal.exited {
            self.remove_terminal(&path, view.entity_id(), window, cx);
            return;
        }
        let id = view.entity_id();
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("End the terminal in {}?", name(&path)),
            Some("This closes the shell and can stop running commands. Hide the terminal to keep them running."),
            &["Cancel", "End terminal"], cx,
        );
        cx.spawn_in(window, async move |app, cx| {
            if answer.await.ok() == Some(1) {
                let _ = app.update_in(cx, |app, window, cx| {
                    app.remove_terminal(&path, id, window, cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn with_code_terminal(
        &self,
        conversation: Div,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let slot = self.coding.terminal().filter(|s| s.open);
        let viewport = window.viewport_size().height;
        let height = self
            .coding
            .terminals
            .height
            .unwrap_or(viewport * 0.30)
            .clamp(px(110.), (viewport - px(365.)).max(px(110.)));
        let panel = slot.map(|slot| {
            column()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(height)
                .gap_0()
                .debug_selector(|| "code-terminal-panel".into())
                .on_drag_move(
                    cx.listener(|app, event: &DragMoveEvent<ResizeTerminal>, _, cx| {
                        app.coding.terminals.height =
                            Some(event.bounds.bottom() - event.event.position.y);
                        cx.notify();
                    }),
                )
                .child(div().absolute().inset_0().top(px(brick::GAP)).child(
                    self.brick.stone(None).back().corners(Corners {
                        bottom_right: brick::OUTER_CORNER,
                        ..Corners::all(brick::CORNER)
                    }),
                ))
                .child(
                    div()
                        .id("code-terminal-resize")
                        .debug_selector(|| "code-terminal-resize".into())
                        .flex_none()
                        .h(px(8.))
                        .w_full()
                        .cursor(CursorStyle::ResizeUpDown)
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .group("code-terminal-resize")
                        .child(
                            // The gap above the terminal lights up where it can be dragged.
                            div()
                                .h(px(brick::GAP))
                                .w_full()
                                .group_hover("code-terminal-resize", |gap| gap.bg(rgb(STILL))),
                        )
                        .on_drag(ResizeTerminal, |_, _, _, cx| cx.new(|_| Empty)),
                )
                .when(slot.tabs.len() > 1, |panel| {
                    panel.child(
                        row()
                            .id("code-terminal-tabs")
                            .track_scroll(&slot.scroll)
                            .overflow_x_scroll()
                            .flex_none()
                            .px(px(10.))
                            .gap(px(brick::GAP))
                            .children(slot.tabs.iter().enumerate().map(|(index, view)| {
                                let selected = slot.selected == index;
                                let tab = view.clone();
                                toolbar_button(("terminal-tab", index))
                                    .debug_selector(move || format!("terminal-tab-{index}"))
                                    .flex_none()
                                    .toggled(selected)
                                    .selected(selected)
                                    .when(selected, |button| button.bg(rgb(ACTIVE)))
                                    .label(format!("Terminal {}", index + 1))
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        app.select_terminal(&tab, window, cx)
                                    }))
                            })),
                    )
                })
                .child(slot.active().clone())
        });
        let target = if panel.is_some() { 1. } else { 0. };
        // Size the actual PTY at the final height throughout the transition.
        // Its key events are outside the conversation's approval shortcut.
        column()
            .size_full()
            .gap_0()
            .child(conversation.flex_1().min_h_0().overflow_hidden())
            .child(
                div().relative().flex_none().overflow_hidden().with_spring(
                    "code-terminal-slide",
                    SpringAnimation::new(motion::PANEL_SLIDE)
                        .to(target)
                        .with_epsilon(0.004),
                    move |slot, shown| slot.h(height * shown).children(panel),
                ),
            )
    }
}

impl Render for Terminal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let path = self.folder.path();
        let full_path = path.display().to_string();
        let title = row()
            .flex_none()
            .pl(px(16.))
            .pr(px(10.))
            .pt(px(2.))
            .pb_1()
            .child(words("Terminal"))
            .child(
                caption(
                    self.command
                        .as_ref()
                        .map_or_else(|| name(path), |command| format!("$ {command}")),
                )
                .id("terminal-folder")
                .flex_1()
                .min_w_0()
                .truncate()
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(full_path.clone()).build(window, cx)
                }),
            )
            .when(self.exited, |bar| {
                bar.child(caption("Shell exited")).child(
                    button("code-terminal-restart", "Restart")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Control::Restart))),
                )
            })
            .child(
                icon_button("code-terminal-add", "plus", "New terminal", false)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Control::Add))),
            )
            .child(
                icon_button("code-terminal-end", "trash", "End terminal", false)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Control::End))),
            )
            .child(
                icon_button("code-terminal-hide", "chevron-down", "Hide terminal", false)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Control::Hide))),
            );
        column().flex_1().min_h_0().gap_0().child(title).child(
            div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .px(px(16.))
                .pb(px(10.))
                .id("code-terminal-screen")
                .debug_selector(|| "code-terminal-screen".into())
                .track_focus(&self.focus)
                .key_context("CastleTerminal")
                .aria_label("Local terminal")
                .cursor(CursorStyle::IBeam)
                .on_action(cx.listener(Self::copy))
                .on_action(cx.listener(Self::paste_clipboard))
                .on_key_down(cx.listener(Self::key_down))
                .on_scroll(cx.listener(Self::scroll))
                .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
                .on_mouse_move(cx.listener(Self::mouse_move))
                .child(display::screen(cx.entity())),
        )
    }
}
