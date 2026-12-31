//! The text cursor of a note is the white block, as wide as the letter it
//! stands on. It follows the typing and flies to wherever else it goes.

use std::ops::Range;

use castle_runtime::{ATOM, BlockId, Position};
use gpui::{
    AnyElement, Bounds, Context, Pixels, Window, canvas, div, fill, prelude::*, px, rgb, size,
};
use gpui_kit::base::text::editor_host::Caret;
use unicode_segmentation::UnicodeSegmentation;

use super::{NoteEditor, blocks::Cell};
use crate::ui::{
    brick::{self, Brick, Place},
    reading,
};

/// How wide the block is where there is no letter, as a share of its height.
const BLANK: f32 = 0.42;
/// A thin line beside an image or in front of a link.
const THIN: Pixels = px(3.);
const CORNER: Pixels = px(2.);

#[derive(Default)]
pub(super) struct Pen {
    /// The white of the window. A note by itself paints its own.
    brick: Option<Brick>,
    /// Counts the times it went elsewhere without typing.
    moves: u64,
    /// Where it was last, on which side of a wrapped line's end, and in which
    /// version of the text.
    at: Option<(Position, bool, u64)>,
    /// What it covers in this frame.
    bounds: Option<Bounds<Pixels>>,
}

impl Pen {
    pub(super) fn borrow(&mut self, brick: Brick) {
        self.brick = Some(brick);
    }

    fn place(&self) -> Place {
        Place::Caret(self.moves)
    }

    /// Whether the letter under it is on white.
    fn covers(&self) -> bool {
        let brick = self.brick.as_ref();
        brick.is_none_or(|brick| brick.is_on(&self.place()))
    }

    /// The gray of words that were at `bounds` in the last frame.
    pub(super) fn gray(&self, bounds: Option<Bounds<Pixels>>) -> Option<u32> {
        Some(self.brick.as_ref()?.reading_gray(bounds))
    }
}

/// What the cursor is in front of.
#[derive(Debug, PartialEq)]
enum Next {
    Letter(Range<usize>),
    /// An image, a link to a note or an equation.
    Object,
    /// The end of a line.
    Nothing,
}

fn next(text: &str, offset: usize) -> Next {
    let letter = text
        .get(offset..)
        .and_then(|rest| rest.graphemes(true).next());
    match letter {
        None | Some("\n" | "\r\n") => Next::Nothing,
        Some(letter) if letter.starts_with(ATOM) => Next::Object,
        Some(letter) => Next::Letter(offset..offset + letter.len()),
    }
}

impl NoteEditor {
    /// Whether the cursor shows in the text, rather than a selection.
    pub(super) fn writes(&self, window: &Window) -> bool {
        self.compact_field().is_none()
            && self.focus.is_focused(window)
            && self.state.selection().is_caret()
    }

    /// Where the cursor is. New text stands in front of it while it is composed.
    fn pen_caret(&self) -> Caret {
        match &self.composing {
            Some(composing) => Caret::new(composing.caret),
            None => self.caret_at(self.head()),
        }
    }

    fn pen_next(&self) -> Next {
        let head = self.head();
        if head.upstream && self.composing.is_none() {
            return Next::Nothing;
        }
        next(self.state.text_of(head.position), self.pen_caret().index)
    }

    /// Notices whether the cursor went elsewhere since the last frame.
    pub(super) fn follow_pen(&mut self, window: &Window) {
        if self.state.selection().is_caret() {
            let head = self.head();
            let at = (head.position, head.upstream, self.edit_generation);
            if let Some(last) = self.pen.at.replace(at)
                && last != at
                && last.2 == at.2
            {
                self.pen.moves += 1;
            }
        }
        if !self.focus.is_focused(window) {
            self.pen.at = None;
        }
    }

    /// Asks for the white where the text ended up in this frame.
    pub(super) fn place_pen(&mut self, window: &Window) {
        self.pen.bounds = None;
        if self.compact_field().is_some() || !self.focus.is_focused(window) {
            return;
        }
        let Some(bounds) = self.pen_bounds() else {
            return;
        };
        if let Some(brick) = &self.pen.brick {
            brick.offer(self.pen.place(), bounds, window);
        }
        // A selection is white itself.
        self.pen.bounds = self.state.selection().is_caret().then_some(bounds);
    }

    fn pen_bounds(&self) -> Option<Bounds<Pixels>> {
        let at = self.head().position;
        let geometry = self.geometry_of(at)?;
        let height = geometry.caret_height();
        // Without any text, the Kit derives the caret height from the entire
        // image. Keep a thin, text-sized caret on either side of it.
        let (height, blank) = if height > px(reading::BODY.1)
            && !geometry.is_empty()
            && self.state.text_of(at).chars().all(|c| c == ATOM)
        {
            (px(reading::BODY.1), THIN)
        } else {
            (height, height * BLANK)
        };
        let mut origin = geometry.position_for_caret(self.pen_caret());
        let line = origin.y;
        origin.y += (geometry.line_height() - height) / 2.;
        let width = match self.pen_next() {
            Next::Nothing => blank,
            Next::Object => {
                origin.x -= THIN;
                THIN
            }
            Next::Letter(letter) => {
                let end = geometry.position_for_caret(Caret::upstream(letter.end));
                let width = (end.x - origin.x).abs();
                if end.y != line || width < px(1.5) {
                    blank
                } else {
                    // The next letter is on the left in Arabic or Hebrew.
                    origin.x = origin.x.min(end.x);
                    width
                }
            }
        };
        Some(Bounds::new(origin, size(width, height)))
    }

    /// The letter that is on white, if the cursor is in this text.
    pub(super) fn letter_on_white(
        &self,
        block: BlockId,
        cell: Cell,
        window: &Window,
    ) -> Option<Range<usize>> {
        let head = self.state.selection().head;
        if (head.block, head.cell) != (block, cell) || !self.writes(window) || !self.pen.covers() {
            return None;
        }
        match self.pen_next() {
            Next::Letter(letter) => Some(letter),
            _ => None,
        }
    }

    /// Whether the cursor was on the page in the last frame.
    pub(super) fn pen_is_shown(&self) -> bool {
        let page = self.list.viewport_bounds();
        self.pen.bounds.is_some_and(|pen| page.intersects(&pen))
    }

    fn paint_pen(&self, window: &mut Window) {
        let Some(bounds) = self.pen.bounds else {
            return;
        };
        match &self.pen.brick {
            Some(brick) => brick.paint_at(&self.pen.place(), bounds, CORNER, window),
            None if window.is_window_active() => {
                window.paint_quad(fill(bounds, rgb(brick::WHITE)).corner_radii(CORNER));
            }
            None => {}
        }
    }
}

/// Draws the cursor behind a text, but in front of whatever the text is on.
pub(super) fn behind(text: AnyElement, cx: &mut Context<NoteEditor>) -> AnyElement {
    let view = cx.entity();
    let pen = canvas(
        |_, _, _| (),
        move |_, _, window, cx| view.read(cx).paint_pen(window),
    );
    div()
        .relative()
        .child(pen.absolute().size_0())
        .child(text)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn caret_beside_a_standalone_image_stays_text_sized(cx: &mut gpui::TestAppContext) {
        use crate::ui::{media::clipboard::Source, note_editor::tests::open_in_app};
        use gpui::Focusable;

        let (library, cx) = open_in_app("# Walk\n\n", cx);
        let editor = library.editor(cx);
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("map.png");
        image::DynamicImage::new_rgba8(500, 400)
            .save(&path)
            .unwrap();
        cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
        editor.update(cx, |editor, cx| {
            editor.import_images(editor.state.selection(), Some(vec![Source::File(path)]), cx);
        });
        library.settle(cx);

        let (image, right) = editor.read_with(cx, |editor, _| {
            let image = editor.geometry_of(editor.head().position).unwrap().bounds();
            (image, editor.pen.bounds.unwrap())
        });
        assert!(image.size.height > px(150.), "{image:?}");
        assert_eq!(right.left(), image.right());
        assert_eq!(right.size, size(THIN, px(reading::BODY.1)));
        assert_eq!(right.center().y, image.center().y);

        cx.simulate_keystrokes("left");
        library.settle(cx);
        let left = editor.read_with(cx, |editor, _| editor.pen.bounds.unwrap());
        assert_eq!(left.right(), image.left());
        assert_eq!(left.size, right.size);
    }

    #[test]
    fn it_covers_a_whole_letter_but_no_picture_and_no_line_end() {
        let text = format!("né👩‍👧{ATOM}\n");
        assert_eq!(next(&text, 0), Next::Letter(0..1));
        assert_eq!(next(&text, 1), Next::Letter(1..3));
        let family = "👩‍👧".len();
        assert_eq!(next(&text, 3), Next::Letter(3..3 + family));
        assert_eq!(next(&text, 3 + family), Next::Object);
        assert_eq!(next(&text, text.len() - 1), Next::Nothing);
        assert_eq!(next(&text, text.len()), Next::Nothing);
    }
}
