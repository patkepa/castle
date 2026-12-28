//! The white as the text cursor of a field.

use gpui::{App, Bounds, Entity, Focusable, Window, canvas, point, prelude::*, px, size};
use gpui_kit::base::input::{InputBaseState, InputModeKind};

use super::{Brick, Place};

/// How wide the cursor is at the end of a line, and in front of a letter.
const WIDE: f32 = 9.;
const THIN: f32 = 2.;

impl Brick {
    /// Lets the white stand in for the text cursor of a field while that has
    /// the keyboard. This has to come after the field.
    pub(in crate::ui) fn cursor<M: InputModeKind>(
        &self,
        input: &Entity<InputBaseState<M>>,
        height: f32,
        window: &Window,
        cx: &App,
    ) -> Option<impl IntoElement + use<M>> {
        if !input.focus_handle(cx).is_focused(window) {
            return None;
        }
        let place = Place::Caret(input.entity_id().as_u64());
        let (asked, offers, paints) = (place.clone(), self.clone(), self.clone());
        let input = input.clone();
        let cursor = canvas(
            move |_, window, cx| {
                let input = input.read(cx);
                let selection = input.selected_range();
                if !selection.is_empty() {
                    return None;
                }
                let caret = input.prepaint_caret_geometry()?.cursor_bounds();
                let value = input.value();
                let rest = &value[selection.end..];
                // A hint in an empty field starts where the cursor is.
                let hinted = value.is_empty() && !input.presentation().placeholder().is_empty();
                let ends = !hinted && (rest.is_empty() || rest.starts_with('\n'));
                let cursor = size(px(if ends { WIDE } else { THIN }), px(height));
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
}
