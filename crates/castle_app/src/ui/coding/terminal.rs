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

struct Slot {
    view: Entity<Terminal>,
    open: bool,
}

impl Terminals {
    pub(super) fn running(&self, cx: &App) -> bool {
        self.by_checkout
            .values()
            .any(|slot| !slot.view.read(cx).exited)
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
    _updates: gpui::Task<()>,
}

struct ResizeTerminal;

enum Control {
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
                window.focus(&slot.view.read(cx).focus.clone(), cx);
            } else {
                self.focus_after_terminal(window, cx);
            }
        } else {
            self.start_terminal(folder, window, cx);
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

    fn start_terminal(&mut self, folder: Workspace, window: &mut Window, cx: &mut Context<Self>) {
        let checkout = folder.checkout().to_owned();
        if self.coding.projects.removing.contains(&checkout) {
            return;
        }
        // Alacritty picks the user's login shell on macOS and the platform
        // default elsewhere. Tests use a plain interactive shell with no profile.
        let shell = if cfg!(all(test, unix)) {
            Some(Shell::new("/bin/sh".into(), vec!["-i".into()]))
        } else {
            None
        };
        let (session, wake) = match Session::start(&folder, shell) {
            Ok(session) => session,
            Err(error) => {
                self.coding.current_mut().notice = Some(format!("Couldn’t open terminal. {error}"));
                return;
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
                .is_some_and(|s| s.open && &s.view == view)
            {
                return;
            }
            match control {
                Control::Hide => app.toggle_code_terminal(&ToggleTerminal, window, cx),
                Control::Restart if view.read(cx).exited => {
                    let folder = app.coding.current().place().unwrap().clone();
                    app.start_terminal(folder, window, cx);
                    cx.notify();
                }
                Control::End => app.end_terminal(view, window, cx),
                _ => {}
            }
        })
        .detach();
        window.focus(&view.read(cx).focus.clone(), cx);
        self.coding
            .terminals
            .by_checkout
            .insert(checkout, Slot { view, open: true });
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
            self.coding.terminals.forget(&path);
            self.focus_after_terminal(window, cx);
            cx.notify();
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
                    let sessions = &mut app.coding.terminals.by_checkout;
                    if sessions
                        .get(&path)
                        .is_some_and(|s| s.view.entity_id() == id)
                    {
                        sessions.remove(&path);
                        if app
                            .coding
                            .threads
                            .get(app.coding.selected)
                            .and_then(|t| t.checkout())
                            == Some(&path)
                        {
                            app.focus_after_terminal(window, cx);
                        }
                        cx.notify();
                    }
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
                .child(slot.view.clone())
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
                caption(name(path))
                    .id("terminal-folder")
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(full_path.clone())
                            .build(window, cx)
                    }),
            )
            .when(self.exited, |bar| {
                bar.child(caption("Shell exited")).child(
                    button("code-terminal-restart", "Restart")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Control::Restart))),
                )
            })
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
