//! The message box: a stone below the conversation. The white block is its text
//! cursor while someone writes.
use gpui::{
    App, Bounds, Context, Corners, Div, ElementId, Entity, Focusable, MouseButton, Window, canvas,
    div, point, prelude::*, px, rgb, size,
};
use gpui_kit::component::{
    Disableable, Icon,
    button::Button,
    input::{self, Enter, Textarea, TextareaState},
    menu::DropdownMenu,
};

use super::{
    Activity, CastleApp, Thread,
    view::{TEXT_WIDTH, caption, row, thread_item},
};
use crate::{
    theme::*,
    ui::{
        brick::{CORNER, OUTER_CORNER, Place},
        controls::toolbar_button,
        icons::{glyph, icon},
    },
};

/// The cursor at the end of a line, and how narrow it is in front of a letter.
const CURSOR: (f32, f32) = (9., 19.);
const THIN: f32 = 2.;

/// A quiet button in the row below the text.
pub(super) fn tool(id: impl Into<ElementId>) -> Button {
    toolbar_button(id).text_size(px(13.)).text_color(rgb(QUIET))
}

/// The square at the end of the row, which sends a message or stops the agent.
fn main_tool(id: &'static str, shape: &'static str, label: &'static str, color: u32) -> Button {
    toolbar_button(id)
        .debug_selector(move || id.into())
        .size(px(32.))
        .px_0()
        .mr(px(-8.))
        .accessibility_label(label)
        .child(glyph(shape, 14., color))
}

impl CastleApp {
    /// The stone below a conversation. What is on it lines up with the words
    /// above. It is in the corner of the window unless something is beside it.
    pub(super) fn code_foot(&self, inset: f32, in_corner: bool, contents: Div) -> Div {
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

    /// Lets the white stand in for the text cursor of a field. This has to come
    /// after the field.
    pub(super) fn code_cursor(
        &self,
        input: &Entity<TextareaState>,
        window: &Window,
        cx: &App,
    ) -> Option<impl IntoElement + use<>> {
        if !input.focus_handle(cx).is_focused(window) {
            return None;
        }
        let place = Place::Caret(input.entity_id().as_u64());
        let (asked, offers, paints) = (place.clone(), self.brick.clone(), self.brick.clone());
        let input = input.clone();
        let cursor = canvas(
            move |_, window, cx| {
                let input = input.read(cx);
                let selection = input.selected_range();
                if !selection.is_empty() {
                    return None;
                }
                let caret = input.prepaint_caret_geometry()?.cursor_bounds();
                let rest = &input.value()[selection.end..];
                let ends = rest.is_empty() || rest.starts_with('\n');
                let cursor = size(px(if ends { CURSOR.0 } else { THIN }), px(CURSOR.1));
                let top = caret.center().y - cursor.height / 2.;
                let cursor = Bounds::new(point(caret.left(), top), cursor);
                offers.offer(asked, cursor, window);
                Some(cursor)
            },
            move |_, cursor, window, _| {
                if let Some(cursor) = cursor {
                    paints.paint_at(&place, cursor, px(2.), window);
                }
            },
        );
        Some(cursor.absolute().size_0())
    }

    pub(super) fn code_composer(
        &self,
        thread: &Thread,
        width: f32,
        (inset, in_corner): (f32, bool),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let blank = thread.draft.read(cx).value().is_empty();
        let empty = thread.picking(cx) || thread.message_text(cx).is_empty();
        let action = if thread.busy() {
            self.code_stop(thread, cx)
        } else {
            let still =
                empty || thread.folder.is_none() || self.chooser_open || thread.repo.action;
            main_tool("code-send", "send", "Send", if still { STILL } else { TEXT })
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
            .when(thread.activity == Activity::Working, |r| {
                r.child(
                    tool("code-queue")
                        .debug_selector(|| "code-queue".into())
                        .label("Queue")
                        .tooltip("Send after this turn")
                        .disabled(empty)
                        .on_click(
                            cx.listener(|app, _, window, cx| app.code_followup(false, window, cx)),
                        ),
                )
                .child(
                    tool("code-steer")
                        .debug_selector(|| "code-steer".into())
                        .label("Steer")
                        .tooltip("Send a correction now (⌘Return)")
                        .disabled(empty || thread.steering.is_some())
                        .on_click(
                            cx.listener(|app, _, window, cx| app.code_followup(true, window, cx)),
                        ),
                )
            })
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
            .then(|| self.code_cursor(&thread.draft, window, cx))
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
            .children(self.code_extras(thread, cx))
            .child(div().relative().w_full().child(field).children(cursor))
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
