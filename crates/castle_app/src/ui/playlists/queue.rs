use std::collections::HashMap;

use castle_runtime::AppSnapshot;
use gpui::{
    Context, Div, FocusHandle, FontWeight, ScrollHandle, SharedString, Window, div, prelude::*, px,
    rgb,
};

use super::{CastleApp, Entry, PlaylistFolder, progress_indicator, queue_with_active};
use crate::ui::elastic::ElasticScrollExt;
use crate::{
    theme::MUTED,
    ui::actions::{LibraryDown, LibraryUp, PlaylistQueueFirst, PlaylistQueueLast},
    ui::brick::{self, Place},
};

#[derive(Default)]
pub(super) struct QueueView {
    folder: Option<PlaylistFolder>,
    rows: Vec<(String, FocusHandle)>,
    active: Option<String>,
    scroll: ScrollHandle,
}

impl QueueView {
    fn prepare(
        &mut self,
        folder: &PlaylistFolder,
        queue: &[&Entry],
        active: &Entry,
        cx: &mut Context<CastleApp>,
    ) {
        if self.folder.as_ref() != Some(folder) {
            *self = Self {
                folder: Some(folder.clone()),
                ..Self::default()
            };
        }
        if self
            .rows
            .iter()
            .map(|(id, _)| id)
            .ne(queue.iter().map(|entry| &entry.id))
        {
            let mut old = self.rows.drain(..).collect::<HashMap<_, _>>();
            self.rows = queue
                .iter()
                .map(|entry| {
                    let focus = old.remove(&entry.id).unwrap_or_else(|| cx.focus_handle());
                    (entry.id.clone(), focus)
                })
                .collect();
        }
        if self.active.as_deref() != Some(active.id.as_str()) {
            self.active = Some(active.id.clone());
            if let Some(index) = self.rows.iter().position(|(id, _)| id == &active.id) {
                self.scroll.scroll_to_item(index);
            }
        }
    }

    fn focused_row(&self, window: &Window) -> Option<usize> {
        self.rows
            .iter()
            .position(|(_, focus)| focus.is_focused(window))
    }
}

enum Move {
    Previous,
    Next,
    First,
    Last,
}

fn destination(current: usize, len: usize, direction: Move) -> Option<usize> {
    let last = len.checked_sub(1)?;
    if current > last {
        return None;
    }
    let next = match direction {
        Move::Previous => current.saturating_sub(1),
        Move::Next => (current + 1).min(last),
        Move::First => 0,
        Move::Last => last,
    };
    (next != current).then_some(next)
}

impl CastleApp {
    fn move_playlist_queue_focus(
        &self,
        direction: Move,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let queue = self.playlists.queue.borrow();
        let Some(current) = queue.focused_row(window) else {
            return;
        };
        cx.stop_propagation();
        if let Some(next) = destination(current, queue.rows.len(), direction) {
            queue.rows[next].1.focus(window, cx);
            queue.scroll.scroll_to_item(next);
            cx.notify();
        }
    }

    pub(in crate::ui) fn scroll_focused_playlist_row(&self, window: &Window) {
        if self.open_playlist_folder().is_none() {
            return;
        }
        let queue = self.playlists.queue.borrow();
        if let Some(index) = queue.focused_row(window) {
            queue.scroll.scroll_to_item(index);
        }
    }

    pub(super) fn render_playlist_queue_panel(
        &self,
        library: &AppSnapshot,
        folder: &PlaylistFolder,
        active: &Entry,
        matching: &[&Entry],
        cx: &mut Context<Self>,
    ) -> Div {
        let queue = queue_with_active(active, matching);
        let mut view = self.playlists.queue.borrow_mut();
        view.prepare(folder, &queue, active, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(brick::GAP))
            .min_h_0()
            .w(px(275.))
            .max_w(gpui::relative(0.46))
            .flex_none()
            .child(
                div()
                    .relative()
                    .child(self.brick.stone(None))
                    .px(px(14.))
                    .py(px(12.))
                    .text_size(px(crate::theme::UI_SIZE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Queue · {}", matching.len())),
            )
            .when(matching.is_empty(), |panel| {
                panel.child(
                    div()
                        .text_xs()
                        .text_color(rgb(MUTED))
                        .child("No matching videos."),
                )
            })
            .child(
                div()
                    .id("playlist-queue")
                    .key_context("CastlePlaylistQueue")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(brick::GAP))
                    .on_action(cx.listener(|this, _: &LibraryUp, window, cx| {
                        this.move_playlist_queue_focus(Move::Previous, window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &LibraryDown, window, cx| {
                        this.move_playlist_queue_focus(Move::Next, window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &PlaylistQueueFirst, window, cx| {
                        this.move_playlist_queue_focus(Move::First, window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &PlaylistQueueLast, window, cx| {
                        this.move_playlist_queue_focus(Move::Last, window, cx);
                    }))
                    .children(queue.iter().zip(&view.rows).map(|(entry, (_, focus))| {
                        let folder = folder.clone();
                        let id = entry.id.clone();
                        let video = entry.video.clone();
                        let poster =
                            self.render_playlist_poster(&entry.video, Some(px(72.)), 42., cx);
                        let place = (id == active.id).then(|| Place::Video(id.clone().into()));
                        let lit = place.as_ref().is_some_and(|place| self.brick.is_on(place));
                        let row = self
                            .playlist_control(
                                SharedString::from(format!("playlist-entry-{id}")),
                                &library.notes[entry.note].title,
                                place,
                            )
                            .track_focus(focus)
                            .flex_none()
                            .child(
                                div().flex().items_center().gap_2().child(poster).child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .line_clamp(2)
                                        .child(library.notes[entry.note].title.clone()),
                                ),
                            )
                            .children(
                                self.playlists
                                    .state
                                    .videos
                                    .get(&id)
                                    .map(|progress| progress_indicator(progress, lit)),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_playlist_video(&folder, &id, &video, cx);
                            }));
                        self.playlist_note_context(row, &library.notes[entry.note].id, cx)
                    }))
                    .elastic_scroll_with(&view.scroll),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigates_the_visible_queue_without_wrapping() {
        assert_eq!(destination(1, 3, Move::Previous), Some(0));
        assert_eq!(destination(1, 3, Move::Next), Some(2));
        assert_eq!(destination(2, 3, Move::First), Some(0));
        assert_eq!(destination(0, 3, Move::Last), Some(2));
        assert_eq!(destination(0, 3, Move::Previous), None);
        assert_eq!(destination(2, 3, Move::Next), None);
        assert_eq!(destination(0, 0, Move::First), None);
    }
}
