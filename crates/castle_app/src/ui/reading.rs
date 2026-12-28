//! The sizes notes are set in, shared by the editor and the reader.

use gpui::{Div, FontWeight, Pixels, div, prelude::*, px, rgb};

use crate::theme::HEAD_FONT;

/// Text and line height of paragraphs and lists.
pub(super) const BODY: (f32, f32) = (16., 27.);
pub(super) const QUOTE: (f32, f32) = (17., 28.);
pub(super) const TABLE: (f32, f32) = (14., 21.);
pub(super) const CODE: (f32, f32) = (13., 21.);
pub(super) const FOOTNOTE: (f32, f32) = (14., 23.);

/// The space between two paragraphs, and between two items of a list.
pub(super) const PARAGRAPH_GAP: f32 = 14.;
pub(super) const ITEM_GAP: f32 = 6.;
/// Below a list, and around a quote, a table or code.
pub(super) const LIST_GAP: f32 = 18.;
pub(super) const BLOCK_GAP: f32 = 22.;
pub(super) const RULE_GAP: f32 = 30.;
/// Between the head of a note and its text.
pub(super) const FIRST_GAP: f32 = 30.;
/// How far the text of a list is from the edge of its marks.
pub(super) const ITEM_INDENT: f32 = 23.;
/// Between a quote's edge and its words.
pub(super) const QUOTE_INSET: f32 = 22.;
pub(super) const QUOTE_PADDING: f32 = 18.;

/// The ground of quotes, code and the cells of a table.
pub(super) const INSET: u32 = 0x191919;
pub(super) const INSET_CORNER: Pixels = px(6.);
/// Between the cells of a table.
pub(super) const CELL_GAP: f32 = 2.;
/// Behind code within a line. White shows through it, as it does for the
/// text cursor and the selection.
pub(super) const CODE_GROUND: u32 = 0xffffff16;
/// The small stones in front of list items, and the line below a link.
pub(super) const BULLET: u32 = 0x6c6c6c;
pub(super) const LINK_LINE: u32 = 0x6a6a6a;

/// How a heading is set, and the space it wants around it.
pub(super) struct Heading {
    pub(super) size: f32,
    pub(super) line: f32,
    pub(super) above: f32,
    pub(super) below: f32,
}

pub(super) fn heading(level: usize) -> Heading {
    let (size, line, above, below) = match level {
        1 => (26., 33., 40., 10.),
        2 => (20., 27., 36., 8.),
        3 => (16.5, 24., 26., 6.),
        _ => (14.5, 23., 22., 4.),
    };
    Heading {
        size,
        line,
        above,
        below,
    }
}

/// Words set as a heading. Its size is up to the caller.
pub(super) fn heading_font<E: Styled>(element: E) -> E {
    element
        .font_family(HEAD_FONT)
        .font_weight(FontWeight::SEMIBOLD)
}

/// The column beside an item of a list, with the small stone that marks it.
pub(super) fn bullet_column(indent: Pixels, line: Pixels, shown: bool) -> Div {
    let side = (indent * 0.26).max(px(3.));
    div()
        .flex_none()
        .w(indent)
        .h(line)
        .pl(indent * 0.13)
        .flex()
        .items_center()
        .when(shown, |column| {
            column.child(
                div()
                    .size(side)
                    .rounded(side / 4.)
                    .bg(rgb(BULLET)),
            )
        })
}
