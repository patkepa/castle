use std::collections::{HashMap, HashSet};

use castle_runtime::{AppSnapshot, LibraryViewMode};
use gpui::{
    AnyElement, Context, Div, FontWeight, SharedString, Stateful, div, prelude::*, px, rgb,
};

use super::{
    CastleApp,
    actions::{LibraryDown, LibraryUp, OpenSelected},
    media::{PlayableVideo, VideoKind, find_playable_videos},
    playback::{NATIVE_PLAYBACK_AVAILABLE, PlaybackOwner},
};
use crate::{route::Route, theme::*};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct PlaylistFolder {
    section: String,
    directory: Vec<String>,
}

#[derive(Default)]
pub(super) struct PlaylistsState {
    enabled: HashSet<PlaylistFolder>,
    selected: HashMap<PlaylistFolder, String>,
    manual_advance: HashSet<PlaylistFolder>,
}

struct Entry {
    id: String,
    note: usize,
    video: PlayableVideo,
}

fn entries(library: &AppSnapshot, notes: &[usize]) -> Vec<Entry> {
    notes
        .iter()
        .flat_map(|&index| {
            let note = &library.notes[index];
            let body = note
                .preview
                .as_deref()
                .filter(|preview| !preview.is_empty())
                .unwrap_or(&note.excerpt);
            find_playable_videos(body)
                .into_iter()
                .map(move |video| Entry {
                    id: format!("{}:{}", note.id, video.key()),
                    note: index,
                    video,
                })
        })
        .collect()
}

impl CastleApp {
    pub(super) fn render_library_playlists(
        &self,
        library: &AppSnapshot,
        route: &Route,
        filtered_notes: &[usize],
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, Option<AnyElement>)> {
        let Route::Library {
            section: Some(section),
            directory,
        } = route
        else {
            return None;
        };
        if section == "stash" {
            return None;
        }
        let notes = library.notes_in_directory(section, directory);
        let all = entries(library, &notes);
        if all.is_empty() {
            return None;
        }
        let folder = PlaylistFolder {
            section: section.clone(),
            directory: directory.clone(),
        };
        let queue_open = self.playlists.enabled.contains(&folder);
        let video_notes = all.iter().map(|entry| entry.note).collect::<HashSet<_>>();
        let needs_video_grid = self.view_mode() == LibraryViewMode::Grid
            && video_notes.len() == notes.len()
            && library.folders_in_directory(section, directory).is_empty();
        let filtered_notes = filtered_notes.iter().copied().collect::<HashSet<_>>();
        let visible = all
            .iter()
            .filter(|entry| filtered_notes.contains(&entry.note))
            .collect::<Vec<_>>();
        let toggle_folder = folder.clone();
        let controls = playlist_button(
            "toggle-playlist-view",
            if queue_open {
                "Browse notes"
            } else {
                "Playlist"
            },
            queue_open,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            if !this.playlists.enabled.remove(&toggle_folder) {
                this.playlists.enabled.insert(toggle_folder.clone());
            }
            cx.notify();
        }));
        let body = if queue_open {
            Some(self.render_playlist_queue(library, &folder, &all, &visible, cx))
        } else if needs_video_grid {
            Some(self.render_playlist_tiles(library, &folder, &visible, cx))
        } else {
            None
        };
        let controls = div()
            .flex()
            .gap_3()
            .pb_3()
            .child(controls)
            .into_any_element();
        Some((controls, body))
    }

    pub(super) fn exit_library_playlist(&mut self, cx: &mut Context<Self>) {
        if let Route::Library {
            section: Some(section),
            directory,
        } = &self.route
        {
            let folder = PlaylistFolder {
                section: section.clone(),
                directory: directory.clone(),
            };
            self.playlists.enabled.remove(&folder);
            self.stop_other_playlist_playback(&folder, None, cx);
        }
    }

    fn set_playlist_entry(&mut self, folder: &PlaylistFolder, id: &str, cx: &mut Context<Self>) {
        self.playlists.enabled.insert(folder.clone());
        self.playlists
            .selected
            .insert(folder.clone(), id.to_owned());
        cx.notify();
    }

    pub(super) fn reconcile_playlist_playback(&mut self, cx: &mut Context<Self>) {
        let Some((folder, playing)) = self.playing_playlist() else {
            return;
        };
        let still_exists = self.library_state.snapshot().is_some_and(|library| {
            let notes = library.notes_in_directory(&folder.section, &folder.directory);
            entries(library, &notes)
                .iter()
                .any(|entry| entry.id == playing)
        });
        if !still_exists {
            self.stop_playback(cx);
        }
    }

    fn select_playlist_video(
        &mut self,
        folder: &PlaylistFolder,
        id: &str,
        video: &PlayableVideo,
        cx: &mut Context<Self>,
    ) {
        self.set_playlist_entry(folder, id, cx);
        self.start_direct_playlist_entry(folder, id, video, cx);
    }

    pub(super) fn playlist_playback_ended(
        &mut self,
        folder: &PlaylistFolder,
        entry: &str,
        cx: &mut Context<Self>,
    ) {
        if self.playlists.manual_advance.contains(folder)
            || !self.playlists.enabled.contains(folder)
        {
            return;
        }
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let notes = library.notes_in_directory(&folder.section, &folder.directory);
        let all = entries(library, &notes);
        let Some(next) = all.iter().skip_while(|video| video.id != entry).nth(1) else {
            return;
        };
        self.select_playlist_video(folder, &next.id, &next.video, cx);
    }

    fn start_playlist_entry(
        &mut self,
        folder: &PlaylistFolder,
        id: &str,
        video: &PlayableVideo,
        cx: &mut Context<Self>,
    ) {
        if !self.start_direct_playlist_entry(folder, id, video, cx) {
            cx.open_url(video.url.as_str());
        }
    }

    fn start_direct_playlist_entry(
        &mut self,
        folder: &PlaylistFolder,
        id: &str,
        video: &PlayableVideo,
        cx: &mut Context<Self>,
    ) -> bool {
        video.kind == VideoKind::Direct
            && self.start_playback(
                PlaybackOwner::Playlist {
                    folder: folder.clone(),
                    entry: id.to_owned(),
                },
                &video.url,
                true,
                cx,
            )
    }

    fn render_playlist_tiles(
        &self,
        library: &AppSnapshot,
        folder: &PlaylistFolder,
        visible: &[&Entry],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("playlist-video-grid")
            .overflow_y_scroll()
            .min_h_0()
            .flex_1()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .when(visible.is_empty(), |tiles| {
                        tiles.child(
                            div()
                                .text_sm()
                                .text_color(rgb(MUTED))
                                .child("No matching videos."),
                        )
                    })
                    .children(visible.iter().map(|entry| {
                        let note = &library.notes[entry.note];
                        let folder = folder.clone();
                        let id = entry.id.clone();
                        let video = entry.video.clone();
                        playlist_button(
                            SharedString::from(format!("playlist-video-{}", entry.id)),
                            note.title.clone(),
                            false,
                        )
                        .flex()
                        .flex_col()
                        .items_start()
                        .justify_center()
                        .w(px(224.))
                        .min_h(px(100.))
                        .child(
                            div()
                                .mt_2()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child(entry.video.kind.label()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_playlist_video(&folder, &id, &video, cx)
                        }))
                    })),
            )
            .into_any_element()
    }

    fn render_playlist_queue(
        &self,
        library: &AppSnapshot,
        folder: &PlaylistFolder,
        all: &[Entry],
        visible: &[&Entry],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self
            .playlists
            .selected
            .get(folder)
            .and_then(|id| all.iter().position(|entry| entry.id == *id))
            .unwrap_or(0);
        let entry = &all[active];
        let note = &library.notes[entry.note];
        let open_url = entry.video.url.clone();
        let direct = NATIVE_PLAYBACK_AVAILABLE && entry.video.kind == VideoKind::Direct;
        let playback = self.render_playlist_playback(folder, &entry.id, cx);
        let start_entry = entry.id.clone();
        let start_folder = folder.clone();
        let start_video = entry.video.clone();
        let key_entry = entry.id.clone();
        let key_folder = folder.clone();
        let key_video = entry.video.clone();
        let autoplay = !self.playlists.manual_advance.contains(folder);
        let autoplay_folder = folder.clone();
        let note_route = Route::Note(note.id.clone());
        let next = all.get(active + 1);
        let previous = active.checked_sub(1).and_then(|index| all.get(index));
        let queue_position = visible.iter().position(|item| item.id == entry.id);
        let queue_down =
            queue_position.map_or_else(|| visible.first(), |current| visible.get(current + 1));
        let queue_up = queue_position
            .and_then(|index| index.checked_sub(1))
            .and_then(|index| visible.get(index));
        let move_up = queue_up.map(|entry| entry.id.clone());
        let move_down = queue_down.map(|entry| entry.id.clone());
        let up_folder = folder.clone();
        let down_folder = folder.clone();
        let toolbar = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .when(direct, |toolbar| {
                toolbar.child(
                    playlist_button(
                        "playlist-play-direct",
                        if playback.is_some() {
                            "Restart video"
                        } else {
                            "Play video"
                        },
                        true,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.start_playlist_entry(&start_folder, &start_entry, &start_video, cx);
                    })),
                )
            })
            .when(
                NATIVE_PLAYBACK_AVAILABLE
                    && all
                        .iter()
                        .any(|entry| entry.video.kind == VideoKind::Direct),
                |toolbar| {
                    toolbar.child(
                        playlist_button(
                            "playlist-autoplay",
                            if autoplay {
                                "Autoplay next on"
                            } else {
                                "Autoplay next off"
                            },
                            autoplay,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.playlists.manual_advance.remove(&autoplay_folder) {
                                this.playlists
                                    .manual_advance
                                    .insert(autoplay_folder.clone());
                            }
                            cx.notify();
                        })),
                    )
                },
            )
            .child(
                playlist_button("playlist-open-source", "Open video source", true)
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(open_url.as_str()))),
            )
            .child(
                playlist_button("playlist-open-note", "Open note", false).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.follow_reader_route(note_route.clone(), None, window, cx)
                    },
                )),
            )
            .children(
                [
                    ("playlist-prev", "Previous", previous),
                    ("playlist-next", "Next", next),
                ]
                .into_iter()
                .filter_map(|(id, label, target)| {
                    let target = target?;
                    let video = target.video.clone();
                    let target = target.id.clone();
                    let folder = folder.clone();
                    Some(playlist_button(id, label, false).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.select_playlist_video(&folder, &target, &video, cx)
                        },
                    )))
                }),
            );
        div()
            .id("library-playlist")
            .tab_index(0)
            .flex()
            .gap_4()
            .flex_1()
            .min_h_0()
            .on_action(cx.listener(move |this, _: &LibraryUp, _, cx| {
                cx.stop_propagation();
                if let Some(id) = &move_up {
                    this.set_playlist_entry(&up_folder, id, cx);
                }
            }))
            .on_action(cx.listener(move |this, _: &LibraryDown, _, cx| {
                cx.stop_propagation();
                if let Some(id) = &move_down {
                    this.set_playlist_entry(&down_folder, id, cx);
                }
            }))
            .on_action(cx.listener(move |this, _: &OpenSelected, _, cx| {
                cx.stop_propagation();
                this.start_playlist_entry(&key_folder, &key_entry, &key_video, cx);
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .p_4()
                    .rounded_sm()
                    .bg(rgb(PANEL))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child(entry.video.kind.label()),
                    )
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(note.title.clone()),
                    )
                    .children(playback)
                    .child(toolbar)
                    .when(!note.excerpt.is_empty(), |body| {
                        body.child(
                            div()
                                .line_clamp(5)
                                .text_sm()
                                .text_color(rgb(MUTED))
                                .child(note.excerpt.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .id("playlist-queue")
                    .overflow_y_scroll()
                    .min_h_0()
                    .w(px(275.))
                    .flex_none()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("Queue · {}", visible.len())),
                            )
                            .when(visible.is_empty(), |queue| {
                                queue.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(MUTED))
                                        .child("No matching videos."),
                                )
                            })
                            .children(visible.iter().map(|item| {
                                let folder = folder.clone();
                                let id = item.id.clone();
                                let video = item.video.clone();
                                playlist_button(
                                    SharedString::from(format!("playlist-entry-{id}")),
                                    library.notes[item.note].title.clone(),
                                    item.id == entry.id,
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.select_playlist_video(&folder, &id, &video, cx)
                                    },
                                ))
                            })),
                    ),
            )
            .into_any_element()
    }
}

fn playlist_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .tab_index(0)
        .cursor_pointer()
        .min_w_0()
        .px_3()
        .py_2()
        .text_sm()
        .rounded_sm()
        .border_1()
        .border_color(rgb(LINE))
        .bg(rgb(if selected { ACTIVE } else { PANEL }))
        .hover(|style| style.bg(rgb(ACTIVE)))
        .focus(|style| style.border_color(rgb(ACCENT)))
        .child(div().line_clamp(2).child(label.into()))
}
