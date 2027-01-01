use std::ops::Range;

use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Point, Side},
    selection::{Selection, SelectionType},
    term::{TermMode, viewport_to_point},
};
use gpui::{
    Bounds, ClipboardItem, Context, EntityInputHandler, KeyDownEvent, Keystroke, MouseDownEvent,
    MouseMoveEvent, Pixels, ScrollEvent, UTF16Selection, Window, px,
};

use super::{Terminal, display::LINE_HEIGHT};
use crate::ui::text_input::{Copy, Paste};

/// Printable characters arrive through the platform's text input system.
/// Encode only the keys the shell or a full-screen application handles itself.
fn sequence(key: &Keystroke, mode: TermMode) -> Option<String> {
    let m = &key.modifiers;
    if m.platform {
        return None;
    }
    let code = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.control);
    let cursor = |suffix: char| {
        if code != 1 {
            format!("\x1b[1;{code}{suffix}")
        } else if mode.contains(TermMode::APP_CURSOR) {
            format!("\x1bO{suffix}")
        } else {
            format!("\x1b[{suffix}")
        }
    };
    let value = match key.key.as_str() {
        "enter" => "\r",
        "escape" => "\x1b",
        "tab" if m.shift => "\x1b[Z",
        "tab" => "\t",
        "backspace" if m.alt => "\x1b\x7f",
        "backspace" => "\x7f",
        "insert" => "\x1b[2~",
        "delete" => "\x1b[3~",
        "pageup" => "\x1b[5~",
        "pagedown" => "\x1b[6~",
        "up" => return Some(cursor('A')),
        "down" => return Some(cursor('B')),
        "right" => return Some(cursor('C')),
        "left" => return Some(cursor('D')),
        "home" => return Some(cursor('H')),
        "end" => return Some(cursor('F')),
        "f1" => "\x1bOP",
        "f2" => "\x1bOQ",
        "f3" => "\x1bOR",
        "f4" => "\x1bOS",
        "f5" => "\x1b[15~",
        "f6" => "\x1b[17~",
        "f7" => "\x1b[18~",
        "f8" => "\x1b[19~",
        "f9" => "\x1b[20~",
        "f10" => "\x1b[21~",
        "f11" => "\x1b[23~",
        "f12" => "\x1b[24~",
        "space" | "2" if m.control => "\0",
        "6" if m.control => "\x1e",
        "-" if m.control => "\x1f",
        k if m.control && k.len() == 1 => {
            let byte = k.as_bytes()[0].to_ascii_uppercase();
            return (b'@'..=b'_')
                .contains(&byte)
                .then(|| char::from(byte & 0x1f).to_string());
        }
        _ => return None,
    };
    Some(value.into())
}

fn paste_bytes(text: &str, mode: TermMode) -> Vec<u8> {
    // Don't let pasted control characters end bracketed paste early.
    let text = text.replace(['\x1b', '\x03', '\0'], "");
    if mode.contains(TermMode::BRACKETED_PASTE) {
        format!("\x1b[200~{text}\x1b[201~").into_bytes()
    } else {
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

impl Terminal {
    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if !self.marked.is_empty() {
            return;
        }
        if key.modifiers.control && key.key == "tab" {
            cx.emit(super::Control::Cycle(!key.modifiers.shift));
        } else if key.modifiers.shift && matches!(key.key.as_str(), "pageup" | "pagedown") {
            let scroll = if key.key == "pageup" {
                Scroll::PageUp
            } else {
                Scroll::PageDown
            };
            self.session.grid.lock().scroll_display(scroll);
        } else if let Some(text) = sequence(key, self.session.mode()) {
            self.session.write(text.into_bytes());
        } else {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.session.grid.lock().selection_to_string() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    pub(super) fn paste_clipboard(
        &mut self,
        _: &Paste,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(item) = cx.read_from_clipboard() {
            self.paste(item, window, cx);
        }
    }

    pub(super) fn scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.scroll_remainder += event.delta.pixel_delta(LINE_HEIGHT).y;
        let lines = (self.scroll_remainder / LINE_HEIGHT).trunc() as i32;
        if lines == 0 {
            return;
        }
        self.scroll_remainder -= LINE_HEIGHT * lines as f32;
        let mode = self.session.mode();
        if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            let prefix = if mode.contains(TermMode::APP_CURSOR) {
                "\x1bO"
            } else {
                "\x1b["
            };
            let arrow = if lines > 0 { 'A' } else { 'B' };
            self.session.write(
                format!("{prefix}{arrow}")
                    .repeat(lines.unsigned_abs().min(64) as usize)
                    .into_bytes(),
            );
        } else {
            self.session
                .grid
                .lock()
                .scroll_display(Scroll::Delta(lines));
        }
        cx.notify();
    }

    pub(super) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let kind = match event.click_count {
            2 => SelectionType::Semantic,
            3.. => SelectionType::Lines,
            _ => SelectionType::Simple,
        };
        self.select(event.position, Some(kind));
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.dragging() {
            self.select(event.position, None);
            cx.notify();
        }
    }

    fn select(&mut self, position: gpui::Point<Pixels>, start: Option<SelectionType>) {
        let mut term = self.session.grid.lock();
        let col = (position.x - self.bounds.left()).max(px(0.)) / self.cell_width;
        let row = (position.y - self.bounds.top()).max(px(0.)) / LINE_HEIGHT;
        let side = if col.fract() < 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        let column = Column((col as usize).min(term.columns() - 1));
        let viewport = Point::new((row as usize).min(term.screen_lines() - 1), column);
        let point = viewport_to_point(term.grid().display_offset(), viewport);
        if let Some(kind) = start {
            term.selection = Some(Selection::new(kind, point, side));
        } else if let Some(selection) = &mut term.selection {
            selection.update(point, side);
        }
    }
}

// The shell owns the editable command line. Only uncommitted IME text belongs to GPUI.
impl EntityInputHandler for Terminal {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text: Vec<_> = self.marked.encode_utf16().collect();
        let range = range.start.min(text.len())..range.end.min(text.len());
        *adjusted = Some(range.clone());
        String::from_utf16(text.get(range)?).ok()
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.marked.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.marked.is_empty()).then(|| 0..self.marked.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked.clear();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked.clear();
        self.session.write(text.as_bytes().to_vec());
        cx.notify();
    }

    fn paste(&mut self, item: ClipboardItem, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            self.session.write(paste_bytes(&text, self.session.mode()));
            cx.notify();
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = text.to_owned();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(crate::ui::zoom::native_bounds(self.cursor, cx))
    }

    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_shell_shortcuts_and_application_cursors() {
        let bytes = |s: &'static str, mode| sequence(&Keystroke::parse(s).unwrap(), mode);
        let normal = TermMode::default();
        assert_eq!(bytes("ctrl-c", normal).as_deref(), Some("\x03"));
        assert_eq!(bytes("ctrl-d", normal).as_deref(), Some("\x04"));
        assert_eq!(bytes("ctrl-[", normal).as_deref(), Some("\x1b"));
        assert_eq!(bytes("shift-tab", normal).as_deref(), Some("\x1b[Z"));
        assert_eq!(bytes("up", normal).as_deref(), Some("\x1b[A"));
        assert_eq!(bytes("up", TermMode::APP_CURSOR).as_deref(), Some("\x1bOA"));
        assert_eq!(bytes("ctrl-left", normal).as_deref(), Some("\x1b[1;5D"));
        assert!(bytes("a", normal).is_none());
    }

    #[test]
    fn protects_paste_boundaries_and_translates_newlines() {
        assert_eq!(
            paste_bytes("one\r\ntwo\n", TermMode::default()),
            b"one\rtwo\r"
        );
        assert_eq!(
            paste_bytes("a\x1b[201~\x03\nb", TermMode::BRACKETED_PASTE),
            b"\x1b[200~a[201~\nb\x1b[201~"
        );
    }
}
