//! The shell leaves space for the software keyboard. Keep the controls in
//! the remaining layout so the list, hit testing and caret see the same space.

use castle_runtime::{BlockKind, MarkKind};
use gpui::{Context, Div, FontWeight, MouseButton, Pixels, Role, Window, div, prelude::*, px, rgb};
use gpui_kit::component::button::{Button, ButtonVariants};

use super::{FormFactor, NoteEditor};
use crate::{theme::*, ui::icons::icon};

// Center the glyphs in the visible backing while keeping the full hit area.
const BAR_DROP: Pixels = px(8.);

#[derive(Clone, Copy)]
enum Tool {
    Insert,
    Format,
    Bullets,
    Checklist,
    Outdent,
    Indent,
    Undo,
    Redo,
    Paste,
    Bold,
    Italic,
    Strike,
    Code,
    Link,
    Style,
    Hide,
}

impl Tool {
    fn label(self) -> &'static str {
        match self {
            Self::Insert => "Insert",
            Self::Format => "Format text",
            Self::Bullets => "Bulleted list",
            Self::Checklist => "Checklist",
            Self::Outdent => "Outdent",
            Self::Indent => "Indent",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Paste => "Paste",
            Self::Bold => "Bold",
            Self::Italic => "Italic",
            Self::Strike => "Strikethrough",
            Self::Code => "Inline code",
            Self::Link => "Edit link",
            Self::Style => "Block style",
            Self::Hide => "Hide keyboard",
        }
    }

    fn mark(self) -> Option<MarkKind> {
        match self {
            Self::Bold => Some(MarkKind::Bold),
            Self::Italic => Some(MarkKind::Italic),
            Self::Strike => Some(MarkKind::Strike),
            Self::Code => Some(MarkKind::Code),
            _ => None,
        }
    }

    fn glyph(self, color: u32) -> gpui::AnyElement {
        let text = div().text_color(rgb(color)).text_base();
        let symbol = match self {
            Self::Insert => "plus",
            Self::Format => return text.child("Aa").into_any_element(),
            Self::Bullets => "list",
            Self::Checklist => "tick-circle",
            Self::Outdent => "arrow-left",
            Self::Indent => "arrow-right",
            Self::Undo => "undo",
            Self::Redo => "redo",
            Self::Paste => "clipboard",
            Self::Bold => {
                return text
                    .font_weight(FontWeight::BOLD)
                    .child("B")
                    .into_any_element();
            }
            Self::Italic => return text.italic().child("I").into_any_element(),
            Self::Strike => return text.line_through().child("S").into_any_element(),
            Self::Code => {
                return text
                    .text_sm()
                    .font_family(CODE_FONT)
                    .child("<>")
                    .into_any_element();
            }
            Self::Link => "link",
            Self::Style => "menu",
            Self::Hide => "chevron-down",
        };
        icon(symbol, 20, color).into_any_element()
    }
}

impl NoteEditor {
    pub(in crate::ui::note_editor) fn touch_clipboard(&self, cx: &mut Context<Self>) -> Div {
        use super::super::menus::{panel, tool};
        let height = FormFactor::current().metrics().note_touch_target;
        let mut row = panel()
            .flex()
            .items_center()
            .debug_selector(|| "note-clipboard".into());
        for label in ["Cut", "Copy", "Paste"] {
            row = row.child(tool(label).label(label).h(height).min_w(height).on_click(
                cx.listener(move |view, _, window, cx| {
                    window.focus(&view.focus, cx);
                    match label {
                        "Cut" => view.cut(cx),
                        "Copy" => view.copy(cx),
                        _ => view.paste(false, cx),
                    }
                    view.dismissed = Some(view.state.selection());
                    cx.notify();
                }),
            ));
        }
        row
    }

    fn apply_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        self.hover = Default::default();
        if !matches!(tool, Tool::Insert) {
            self.menu = None;
        }
        window.focus(&self.focus, cx);
        self.stop_composing();
        match tool {
            Tool::Insert => self.insert_menu(cx),
            Tool::Hide => {
                self.touch.formatting = false;
                window.dismiss_virtual_keyboard();
            }
            Tool::Format => self.touch.formatting = !self.touch.formatting,
            Tool::Bullets => self.edit(cx, |state| state.set_block(BlockKind::Bullets)),
            Tool::Checklist => self.edit(cx, |state| state.set_block(BlockKind::Checklist)),
            Tool::Outdent | Tool::Indent => self.edit(cx, |state| {
                state.indent(matches!(tool, Tool::Outdent));
            }),
            Tool::Undo | Tool::Redo => self.undo(matches!(tool, Tool::Undo), cx),
            Tool::Paste => self.paste(false, cx),
            Tool::Link => {
                self.edit_current_link(window, cx);
            }
            Tool::Style => self.style_menu(cx),
            Tool::Bold | Tool::Italic | Tool::Strike | Tool::Code => {
                if let Some(mark) = tool.mark() {
                    self.edit(cx, |state| state.toggle(mark));
                }
            }
        }
        cx.notify();
    }

    fn keyboard_button(&self, tool: Tool, target: Pixels, cx: &mut Context<Self>) -> Div {
        let label = tool.label();
        let active = match tool {
            Tool::Format => self.touch.formatting,
            Tool::Insert => self.menu.is_some(),
            _ => tool.mark().is_some_and(|kind| self.state.is_on(&kind)),
        };
        div()
            .size(target)
            .flex_none()
            .debug_selector(move || format!("note-key-{label}"))
            .child(
                Button::new(label)
                    .ghost()
                    .size_full()
                    .p_0()
                    .pt(BAR_DROP)
                    .toggled(active)
                    .accessibility_label(label)
                    .child(tool.glyph(if active { ACCENT_HOVER } else { TEXT_SECONDARY }))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.apply_tool(tool, window, cx);
                    })),
            )
    }

    pub(in crate::ui::note_editor) fn keyboard_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        if !self.focus.is_focused(window) || !Self::software_keyboard(window) {
            return None;
        }
        Some(self.keyboard_controls(cx))
    }

    pub(in crate::ui::note_editor) fn software_keyboard(window: &Window) -> bool {
        // A hardware keyboard can leave just the shortcut strip at the bottom.
        let hidden = window.viewport_size().height - window.fully_visible_bounds().bottom();
        hidden > window.insets().safe_area.bottom.max(px(88.))
    }

    pub(in crate::ui::note_editor) fn keyboard_controls(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        use Tool::*;
        let tools: &[Tool] = if self.touch.formatting {
            &[Format, Bold, Italic, Strike, Code, Link, Style]
        } else {
            &[
                Insert, Format, Bullets, Checklist, Outdent, Indent, Undo, Redo, Paste,
            ]
        };
        let target = FormFactor::current().metrics().note_touch_target;
        let strip = div()
            .id(if self.touch.formatting {
                "note-marks"
            } else {
                "note-actions"
            })
            .flex()
            .min_w_0()
            .overflow_x_scroll()
            .children(
                tools
                    .iter()
                    .map(|&tool| self.keyboard_button(tool, target, cx)),
            );
        div()
            .debug_selector(|| "note-keyboard-bar".into())
            .id("note-keyboard-bar")
            .role(Role::Toolbar)
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .relative()
            .child(
                div()
                    .debug_selector(|| "note-keyboard-backing".into())
                    .absolute()
                    .w_full()
                    .top(BAR_DROP)
                    .bottom_0()
                    .rounded_tl(px(18.))
                    .rounded_tr(px(18.))
                    .bg(rgb(RAISED)),
            )
            // The phone stage clips at the keyboard edge. Paint only the
            // strip behind UIKit's rounded corners outside that clip.
            .when(self.field.is_none(), |bar| {
                bar.child(gpui::deferred(
                    div()
                        .debug_selector(|| "note-keyboard-underlay".into())
                        .absolute()
                        .w_full()
                        .top(target)
                        .h(px(24.))
                        .bg(rgb(RAISED)),
                ))
            })
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .justify_center()
                    .child(strip),
            )
            .child(div().mt(BAR_DROP).w_px().h_5().bg(rgb(LINE)))
            .when(crate::ui::dictation::available(), |bar| {
                bar.child(
                    crate::ui::dictation::microphone("note-dictate")
                        .size(target)
                        .pt(BAR_DROP)
                        .on_click(|_, window, cx| {
                            window.dispatch_action(
                                Box::new(crate::ui::dictation::ToggleDictation),
                                cx,
                            );
                        }),
                )
            })
            .child(self.keyboard_button(Hide, target, cx))
    }
}
