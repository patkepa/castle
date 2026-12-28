//! Take a snapshot of the visible cells, then release the PTY lock before
//! shaping text. Adjacent cells with matching attributes share a GPUI line.
use alacritty_terminal::{
    term::{RenderableContent, cell::Flags, color::Colors, point_to_viewport},
    vte::ansi::{Color, CursorShape, Rgb},
};
use gpui::{
    App, Bounds, ElementInputHandler, Entity, FontStyle, FontWeight, Pixels, TextAlign, TextRun,
    UnderlineStyle, Window, canvas, fill, font, point, prelude::*, px, rgb, size,
};

use super::{Terminal, session::Size};
use crate::{
    theme::*,
    ui::brick::{INK, Place},
};

pub(super) const LINE_HEIGHT: Pixels = px(18.);
const FONT_SIZE: Pixels = px(13.);

fn unpack(code: u32) -> Rgb {
    let [_, r, g, b] = code.to_be_bytes();
    Rgb { r, g, b }
}

fn pack(color: Rgb) -> u32 {
    u32::from_be_bytes([0, color.r, color.g, color.b])
}

pub(super) fn palette(index: usize) -> Rgb {
    const ANSI: [u32; 16] = [
        PANEL,
        DANGER,
        0xa4bf9d,
        0xd6c08f,
        0xa9b6cc,
        0xc0abc9,
        0x9fc0c2,
        TEXT_SECONDARY,
        MUTED,
        0xff9098,
        0xbdd6b7,
        0xeadbb2,
        0xc3cfe2,
        0xd8c6e0,
        0xb9d6d8,
        TEXT,
    ];
    match index {
        0..16 => unpack(ANSI[index]),
        16..232 => {
            let component = |i: usize| [0, 95, 135, 175, 215, 255][i % 6];
            let n = index - 16;
            Rgb {
                r: component(n / 36),
                g: component(n / 6),
                b: component(n),
            }
        }
        232..256 => {
            let v = 8 + (index - 232) as u8 * 10;
            Rgb { r: v, g: v, b: v }
        }
        256 => unpack(TEXT_SECONDARY),
        257 => unpack(PANEL),
        258 => unpack(ACCENT_HOVER),
        259..267 => unpack(ANSI[index - 259]) * 0.65,
        267 => unpack(TEXT),
        268 => unpack(MUTED),
        _ => unpack(TEXT_SECONDARY),
    }
}

fn resolve(color: Color, colors: &Colors) -> Rgb {
    let index = match color {
        Color::Spec(rgb) => return rgb,
        Color::Indexed(i) => i as usize,
        Color::Named(name) => name as usize,
    };
    colors[index].unwrap_or_else(|| palette(index))
}

#[derive(PartialEq)]
struct Style {
    fg: u32,
    bg: u32,
    flags: Flags,
}

struct Span {
    row: usize,
    col: usize,
    width: usize,
    text: String,
    style: Style,
}

/// `on_white` says whether the white already stands in for a block cursor.
fn spans(content: RenderableContent<'_>, on_white: bool) -> Vec<Span> {
    let mut spans: Vec<Span> = vec![];
    for cell in content.display_iter {
        let flags = cell.flags;
        if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let mut fg = resolve(cell.fg, content.colors);
        let mut bg = resolve(cell.bg, content.colors);
        if flags.contains(Flags::DIM) {
            fg = fg * 0.65;
        }
        if flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if content.selection.is_some_and(|s| s.contains(cell.point)) {
            bg = unpack(0x404040);
            fg = unpack(TEXT);
        }
        if on_white
            && content.cursor.point == cell.point
            && content.cursor.shape == CursorShape::Block
        {
            bg = unpack(PANEL);
            fg = unpack(INK);
        }
        let c = if flags.contains(Flags::HIDDEN) || cell.c.is_control() {
            ' '
        } else {
            cell.c
        };
        let style = Style {
            fg: pack(fg),
            bg: pack(bg),
            flags: flags
                & (Flags::BOLD_ITALIC
                    | Flags::ALL_UNDERLINES
                    | Flags::WIDE_CHAR
                    | Flags::STRIKEOUT),
        };
        let row = (cell.point.line.0 + content.display_offset as i32) as usize;
        let col = cell.point.column.0;
        let wide = flags.contains(Flags::WIDE_CHAR);
        let last = spans
            .last_mut()
            .filter(|s| s.row == row && s.col + s.width == col && s.style == style && !wide);
        let span = if let Some(span) = last {
            span
        } else {
            if c == ' '
                && style.bg == PANEL
                && !flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT)
            {
                continue;
            }
            spans.push(Span {
                row,
                col,
                width: 0,
                text: String::new(),
                style,
            });
            spans.last_mut().unwrap()
        };
        span.text.push(c);
        if !flags.contains(Flags::HIDDEN)
            && let Some(chars) = cell.zerowidth()
        {
            span.text.extend(chars);
        }
        span.width += if wide { 2 } else { 1 };
    }
    spans
}

impl Span {
    fn paint(self, bounds: Bounds<Pixels>, width: Pixels, window: &mut Window, cx: &mut App) {
        let origin = bounds.origin + point(width * self.col as f32, LINE_HEIGHT * self.row as f32);
        let rect = Bounds::new(origin, size(width * self.width as f32, LINE_HEIGHT));
        if self.style.bg != PANEL {
            window.paint_quad(fill(rect, rgb(self.style.bg)));
        }
        let flags = self.style.flags;
        let text = if flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT) {
            self.text
        } else {
            let mut text = self.text;
            text.truncate(text.trim_end_matches(' ').len());
            text
        };
        if text.is_empty() {
            return;
        }
        let mut face = font(CODE_FONT);
        if flags.contains(Flags::BOLD) {
            face.weight = FontWeight::BOLD;
        }
        if flags.contains(Flags::ITALIC) {
            face.style = FontStyle::Italic;
        }
        let run = TextRun {
            len: text.len(),
            font: face,
            color: rgb(self.style.fg).into(),
            underline: flags
                .intersects(Flags::ALL_UNDERLINES)
                .then_some(UnderlineStyle {
                    thickness: px(1.),
                    color: None,
                    wavy: flags.contains(Flags::UNDERCURL),
                }),
            strikethrough: flags.contains(Flags::STRIKEOUT).then(Default::default),
            ..Default::default()
        };
        let line = window
            .text_system()
            .shape_line(text.into(), FONT_SIZE, &[run], Some(width));
        let _ = line.paint(origin, LINE_HEIGHT, TextAlign::Left, None, window, cx);
    }
}

impl Terminal {
    /// Takes what is on the screen and asks for the white where the cursor is.
    fn layout(
        &mut self,
        place: Place,
        bounds: Bounds<Pixels>,
        window: &Window,
    ) -> (Vec<Span>, Option<Bounds<Pixels>>) {
        let fonts = window.text_system();
        self.bounds = bounds;
        self.cell_width = fonts
            .em_layout_width(fonts.resolve_font(&font(CODE_FONT)), FONT_SIZE)
            .max(px(1.));
        self.session.resize(Size {
            cols: ((bounds.size.width / self.cell_width) as u16).max(2),
            rows: ((bounds.size.height / LINE_HEIGHT) as u16).max(1),
            width: f32::from(self.cell_width).round() as u16,
            height: f32::from(LINE_HEIGHT) as u16,
        });
        let focused = self.focus.is_focused(window) && window.is_window_active() && !self.exited;
        let grid = self.session.grid.lock();
        let content = grid.renderable_content();
        if let Some(pos) = point_to_viewport(content.display_offset, content.cursor.point) {
            self.cursor = Bounds::new(
                bounds.origin
                    + point(
                        self.cell_width * pos.column.0 as f32,
                        LINE_HEIGHT * pos.line as f32,
                    ),
                size(self.cell_width, LINE_HEIGHT),
            );
        }
        let mut cursor = focused.then_some(self.cursor);
        match (content.cursor.shape, &mut cursor) {
            (CursorShape::Hidden, cursor) => *cursor = None,
            (CursorShape::Beam, Some(cursor)) => cursor.size.width = px(2.),
            (CursorShape::Underline | CursorShape::HollowBlock, Some(cursor)) => {
                cursor.origin.y += LINE_HEIGHT - px(2.);
                cursor.size.height = px(2.);
            }
            _ => {}
        }
        let on_white = cursor.is_some() && self.brick.is_on(&place);
        if let Some(cursor) = cursor {
            self.brick.offer(place, cursor, window);
        }
        (spans(content, on_white), cursor)
    }
}

pub(super) fn screen(view: Entity<Terminal>) -> impl IntoElement {
    let measure = view.clone();
    let place = Place::Caret(view.entity_id().as_u64());
    let asked = place.clone();
    canvas(
        move |bounds, window, cx| measure.update(cx, |term, _| term.layout(asked, bounds, window)),
        move |bounds, (spans, white), window, cx| {
            let term = view.read(cx);
            let width = term.cell_width;
            let focus = term.focus.clone();
            let cursor = term.cursor;
            let marked = term.marked.clone();
            if let Some(white) = white.filter(|_| marked.is_empty()) {
                term.brick.clone().paint_at(&place, white, px(1.), window);
            }
            window.handle_input(&focus, ElementInputHandler::new(bounds, view.clone()), cx);
            for span in spans {
                span.paint(bounds, width, window, cx);
            }
            if !marked.is_empty() {
                Span {
                    row: 0,
                    col: 0,
                    width: marked.chars().count(),
                    text: marked.replace(['\r', '\n'], " "),
                    style: Style {
                        fg: TEXT,
                        bg: ACTIVE,
                        flags: Flags::UNDERLINE,
                    },
                }
                .paint(cursor, width, window, cx);
            }
        },
    )
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::{Term, event::VoidListener, grid::Scroll, vte::ansi::Processor};

    #[test]
    fn keeps_ansi_styles_and_cell_positions_when_scrolling() {
        let size = Size {
            cols: 40,
            rows: 2,
            width: 8,
            height: 18,
        };
        let mut term = Term::new(Default::default(), &size, VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(
            &mut term,
            "\x1b[1;38;2;1;2;3mShell\x1b[0m界e\u{301}\r\nsecond\r\nthird".as_bytes(),
        );
        let visible = spans(term.renderable_content(), true);
        assert!(visible[0].text.starts_with("second"));
        term.scroll_display(Scroll::Top);
        let history = spans(term.renderable_content(), true);
        assert_eq!(history[0].text, "Shell");
        assert_eq!(history[0].style.fg, 0x010203);
        assert!(history[0].style.flags.contains(Flags::BOLD));
        assert_eq!(history[1].text, "界");
        assert_eq!(history[1].width, 2);
        assert!(history[2].text.starts_with("e\u{301}"));
        assert_eq!(history[2].col, 7);
        assert_eq!(history[2].row, 0);
        assert_eq!(pack(palette(196)), 0xff0000);
        assert_eq!(pack(palette(255)), 0xeeeeee);
    }
}
