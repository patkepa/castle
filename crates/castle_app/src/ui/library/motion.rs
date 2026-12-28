use super::{CastleApp, ViewMode};
use crate::ui::{
    brick::GAP,
    motion::{PANEL_SLIDE, Reveal, destination_tint},
};
use gpui::{Context, Div, Pixels, Rgba, Window, prelude::*, px, relative};
use std::{ops::Range, time::Instant};

#[derive(Default)]
pub(in crate::ui) struct LibraryMotion {
    grid: Reveal,
    previous_scroll: Option<Pixels>,
    pin: Option<(String, Instant)>,
    pin_tint: Option<Rgba>,
}

impl CastleApp {
    pub(in crate::ui) fn remember_library_offset(&mut self) {
        self.library_motion.previous_scroll =
            Some(self.library_scroll.0.borrow().base_handle.offset().y);
    }

    pub(in crate::ui) fn mark_pinned_note(&mut self, id: String, cx: &Context<Self>) {
        self.library_motion.pin = Some((id, cx.background_executor().now()));
    }

    pub(in crate::ui) fn animate_library(&mut self, window: &Window, cx: &Context<Self>) {
        let grid = self.view_mode() == ViewMode::Grid;
        let snap = self.library_motion.previous_scroll.is_none()
            || !self.route.is_library()
            || self.library_chooser_visible
            || cx.reduce_motion();
        let motion = &mut self.library_motion;
        if motion
            .grid
            .advance(PANEL_SLIDE, grid, snap, cx.background_executor().now())
        {
            window.request_animation_frame();
        } else {
            motion.previous_scroll = None;
        }
        motion.pin_tint = motion
            .pin
            .as_ref()
            .and_then(|(_, start)| destination_tint(*start, window, cx));
        if motion.pin_tint.is_none() {
            motion.pin = None;
        }
    }

    pub(super) fn pinned_tint(&self, id: &str) -> Option<Rgba> {
        self.library_motion
            .pin
            .as_ref()
            .filter(|(pinned, _)| pinned == id)
            .and(self.library_motion.pin_tint)
    }

    fn tile_height(&self) -> Pixels {
        let grid = self.library_motion.grid.shown();
        let (row, stone) = (
            self.library_row_height(1) - 2.,
            self.library_row_height(3) - GAP,
        );
        px(row * (1. - grid) + stone * grid)
    }

    /// The uniform list still lays out and virtualizes the destination
    /// rows. Move each visible tile from its slot in the other layout.
    /// `course` has the weights of the stones in its row of the grid.
    pub(super) fn moving_tile(
        &self,
        tile: Div,
        index: usize,
        columns: usize,
        course: impl FnOnce(Range<usize>) -> Vec<f32>,
    ) -> Div {
        if self.on_phone() {
            return tile;
        }
        let Some(previous_scroll) = self.library_motion.previous_scroll else {
            return tile.h(self.tile_height());
        };
        let grid = self.library_motion.grid.shown();
        let remaining = if columns == 3 { 1. - grid } else { grid };
        let old = if columns == 3 { 1 } else { 3 };
        let first = index / 3 * 3;
        let course = course(first..first + 3);
        let whole = course.iter().sum::<f32>();
        let width = course[index - first] / whole;
        let left = course[..index - first].iter().sum::<f32>() / whole;
        let old_y = (index / old) as f32 * self.library_row_height(old);
        let new_y = (index / columns) as f32 * self.library_row_height(columns);
        let offset = self.library_scroll.0.borrow().base_handle.offset().y;
        let dy = px(old_y - new_y) + previous_scroll - offset;
        // Both are measured in the width of the tile's new slot.
        let (ratio, dx) = if columns == 3 {
            (1. / width, -left / width)
        } else {
            (width, left)
        };
        // Keep the grid cell in place, moving only its contents.
        gpui::div().relative().w_full().min_w_0().child(
            tile.absolute()
                .overflow_hidden()
                .top(dy * remaining)
                .left(relative(dx * remaining))
                .w(relative(1. + (ratio - 1.) * remaining))
                .h(self.tile_height()),
        )
    }
}
