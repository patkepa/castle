//! The message box: a stone below the conversation. The white block is its text
//! cursor while someone writes.
use gpui::{
    Context, Corners, Div, ElementId, Focusable, MouseButton, Window, div, prelude::*, px, rgb,
};
use gpui_kit::component::{
    Disableable, Icon,
    button::Button,
    input::{self, Enter, Textarea},
    menu::DropdownMenu,
};

use super::{
    Activity, CastleApp, Thread,
    view::{TEXT_WIDTH, caption, row, thread_item},
};
use crate::{
    theme::*,
    ui::{
        brick::{CORNER, OUTER_CORNER},
        controls::toolbar_button,
        icons::{glyph, icon},
    },
};

/// A quiet button in the row below the text.
pub(in crate::ui) fn tool(id: impl Into<ElementId>) -> Button {
    toolbar_button(id).text_size(px(13.)).text_color(rgb(QUIET))
}

/// The square at the end of the row, which sends a message or stops the agent.
pub(in crate::ui) fn main_tool(
    id: &'static str,
    shape: &'static str,
    label: &'static str,
    color: u32,
) -> Button {
    toolbar_button(id)
        .debug_selector(move || id.into())
        .size(px(32.))
        .px_0()
        .mr(px(-8.))
        .accessibility_label(label)
        .child(glyph(shape, 14., color))
}

/// The kit keeps the words of a text field this far from its sides.
pub(super) const FIELD_INSET: f32 = 10.;

impl CastleApp {
    /// The stone below a conversation. What is on it lines up with the words
    /// above. It is in the corner of the window unless something is beside it.
    pub(in crate::ui) fn code_foot(&self, inset: f32, in_corner: bool, contents: Div) -> Div {
        let corners = Corners {
            bottom_right: if in_corner { OUTER_CORNER } else { CORNER },
            ..Corners::all(CORNER)
        };
        let contents = contents
            .w_full()
            .min_h_0()
            .max_w(px(TEXT_WIDTH + 2. * inset))
            .px(px(inset));
        self.brick
            .slab_of(self.brick.stone(None).base(4.).corners(corners))
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .child(contents)
    }

    pub(super) fn code_composer(
        &self,
        thread: &Thread,
        width: f32,
        (inset, in_corner): (f32, bool),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let text = thread.draft.read(cx).value();
        let blank = text.is_empty();
        let command = super::commands::shell_command(&text);
        let empty = thread.picking(cx) || thread.message_text(cx).is_empty();
        let action = if let Some(command) = command {
            let disabled = command.is_empty()
                || thread.place().is_none()
                || thread.repo.action
                || !matches!(thread.activity, Activity::Idle | Activity::Working);
            tool("code-run-command")
                .debug_selector(|| "code-run-command".into())
                .label("Run locally")
                .tooltip("Run in a new terminal with your shell permissions")
                .disabled(disabled)
                .on_click(cx.listener(|app, _, window, cx| app.send_code(window, cx)))
        } else if thread.busy() {
            self.code_stop(thread, cx)
        } else {
            let still = empty || thread.folder.is_none() || self.chooser_open || thread.repo.action;
            main_tool(
                "code-send",
                "send",
                "Send",
                if still { STILL } else { TEXT },
            )
            .disabled(still)
            .tooltip(if self.coding.newline_on_enter() {
                "Send (⌘Return)"
            } else {
                "Send (Return)"
            })
            .on_click(cx.listener(|this, _, window, cx| this.send_code(window, cx)))
        };
        let status = thread.usage.clone();
        let compact = width < 630.;
        let tools = row()
            .gap_1()
            .child(self.code_attachments_menu(thread, cx))
            .when(thread.unsent(), |tools| {
                tools.child(self.code_project_picker(thread, cx))
            })
            .child(self.code_model_picker(super::settings::Scope::Composer, cx));
        let actions = row()
            .gap_1()
            .justify_end()
            .when(thread.busy() && command.is_some(), |r| {
                r.child(self.code_stop(thread, cx))
            })
            .when(
                thread.activity == Activity::Working && command.is_none(),
                |r| {
                    let newline = self.coding.newline_on_enter();
                    let short = width - 2. * inset < 640.;
                    r.child(
                        tool("code-queue")
                            .debug_selector(|| "code-queue".into())
                            .label(if short {
                                "Queue"
                            } else if newline {
                                "Queue for later"
                            } else {
                                "Queue for later  ↵"
                            })
                            .accessibility_label("Queue for later")
                            .tooltip(if newline {
                                "Send after this turn"
                            } else {
                                "Send after this turn (Return)"
                            })
                            .disabled(empty)
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.code_followup(false, window, cx)
                            })),
                    )
                    .child(
                        tool("code-steer")
                            .debug_selector(|| "code-steer".into())
                            .label(if short { "Steer" } else { "Steer now  ⌘↵" })
                            .accessibility_label("Steer now")
                            .tooltip("Send a correction now (⌘Return)")
                            .disabled(empty || thread.steering.is_some())
                            .on_click(cx.listener(|app, _, window, cx| {
                                app.code_followup(true, window, cx)
                            })),
                    )
                },
            )
            .children(self.dictation_button("code-dictate", thread.draft.focus_handle(cx), cx))
            .child(action);
        // Wrap permissions and the send controls together in a narrow chat.
        let controls = row()
            .gap_1()
            .flex_grow(1.)
            .child(self.code_permissions_picker(thread, Some(width), cx))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .justify_end()
                    .when(!status.is_empty() && (!compact || !thread.busy()), |info| {
                        info.child(caption(status).truncate().px_2())
                    }),
            )
            .child(actions);
        let footer = row().gap_1().flex_wrap().child(tools).child(controls);
        // Before the first letter the white is with the castle or the agent.
        let cursor = (!blank || !(thread.turns.is_empty() || thread.busy()))
            .then(|| self.brick.cursor(&thread.draft, 19., window, cx))
            .flatten();
        let field = Textarea::new(&thread.draft)
            .aria_label(format!("Message {}", thread.agent.name()))
            .accessibility_id("code-draft")
            .appearance(false)
            .bordered(false)
            .w_full()
            .p_0()
            .text_size(px(14.))
            .line_height(px(22.));
        let contents = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(16.))
            .pb(px(8.))
            .children(self.code_extras(thread, window, cx))
            .when(command.is_some(), |panel| {
                panel.child(
                    caption("Local command · Uses your shell permissions").text_color(rgb(WAITING)),
                )
            })
            .child(
                div()
                    .relative()
                    .mx(px(-FIELD_INSET))
                    .child(field)
                    .children(cursor),
            )
            .child(footer);
        self.code_foot(inset, in_corner, contents)
            .debug_selector(|| "code-composer".into())
            .on_drop(cx.listener(Self::drop_code_paths))
            .on_drop(cx.listener(Self::drop_code_document))
            .key_context("CastleTextInput CastleAgentDraft")
            // The stone is bigger than the text on it.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, window, cx| {
                    window.prevent_default();
                    app.focus_thread_draft(window, cx);
                }),
            )
            .capture_action(cx.listener(|app, _: &input::MoveUp, window, cx| {
                if app.move_suggestion(-1, cx) {
                    cx.stop_propagation();
                } else {
                    app.recall_code(true, window, cx);
                }
            }))
            .capture_action(cx.listener(|app, _: &input::MoveDown, window, cx| {
                if app.move_suggestion(1, cx) {
                    cx.stop_propagation();
                } else {
                    app.recall_code(false, window, cx);
                }
            }))
            .capture_action(cx.listener(|app, action: &Enter, window, cx| {
                if !action.secondary
                    && !action.shift
                    && app.accept_suggestion(None, true, window, cx)
                {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|app, _: &input::IndentInline, window, cx| {
                if app.accept_suggestion(None, false, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|app, _: &input::Paste, _, cx| {
                if app.paste_code_image(cx) {
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|this, action: &Enter, window, cx| {
                cx.stop_propagation();
                if action.secondary && this.coding.current().busy() {
                    this.code_followup(true, window, cx);
                } else {
                    this.send_code(window, cx);
                }
            }))
    }

    pub(super) fn code_stop(&self, thread: &Thread, cx: &Context<Self>) -> Button {
        let key = thread.key();
        main_tool("code-stop", "stop", "Stop", TEXT)
            .tooltip("Stop (⌘.)")
            .disabled(thread.activity == Activity::Stopping)
            .on_click(cx.listener(move |app, _, window, cx| app.stop_code(key, window, cx)))
    }

    fn code_attachments_menu(&self, t: &Thread, cx: &Context<Self>) -> impl IntoElement {
        let app = cx.weak_entity();
        let key = t.key();
        tool("code-attach")
            .debug_selector(|| "code-attach".into())
            .w(px(28.))
            .px_0()
            .ml(px(-6.))
            .accessibility_label("Attach files or context")
            .tooltip("Attach files or context")
            .child(icon("plus", 16, QUIET))
            .dropdown_menu_with_anchor(gpui::Anchor::BottomLeft, move |menu, _, cx| {
                let Some(view) = app.upgrade() else {
                    return menu;
                };
                let mut menu = menu.min_w(px(195.));
                for category in super::suggestions::Category::ALL {
                    menu = menu.item(
                        thread_item(&app, key, category.label(), move |app, window, cx| {
                            app.pick_category(Some(category), window, cx);
                        })
                        .icon(Icon::empty().path(format!("16/{}", category.icon()))),
                    );
                }
                let menu = menu
                    .separator()
                    .item(thread_item(
                        &app,
                        key,
                        "Files or images…",
                        |app, window, cx| {
                            app.pick_code_paths(false, window, cx);
                        },
                    ))
                    .item(thread_item(
                        &app,
                        key,
                        "Project folder…",
                        |app, window, cx| {
                            app.pick_code_paths(true, window, cx);
                        },
                    ))
                    .item(thread_item(&app, key, "Paste image", |app, _, cx| {
                        if !app.paste_code_image(cx) {
                            app.coding.current_mut().notice = Some("Copy an image first.".into());
                            cx.notify();
                        }
                    }));
                let coding = &view.read(cx).coding;
                if coding
                    .current()
                    .folder
                    .as_ref()
                    .is_some_and(|f| coding.project_context(f.path()).is_some())
                {
                    menu.separator().item(thread_item(
                        &app,
                        key,
                        "Insert project context",
                        CastleApp::insert_code_context,
                    ))
                } else {
                    menu
                }
            })
    }
}
