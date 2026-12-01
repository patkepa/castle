mod fullscreen;
mod poster_fetch;
mod posters;

use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

use castle_runtime::{
    AppSnapshot, LibraryViewMode, PlaylistProgress, PlaylistState, PlaylistStore,
};
use gpui::{
    AnyElement, Context, Div, FocusHandle, FontWeight, SharedString, Stateful, Window, div,
    prelude::*, px, rgb,
};

use super::{
    CastleApp,
    actions::{LibraryDown, LibraryUp, OpenSelected},
    markdown,
    media::{PlayableVideo, VideoKind, find_playable_videos},
    playback::{
        NATIVE_PLAYBACK_AVAILABLE, PROVIDER_PLAYBACK_AVAILABLE, PlaybackOwner, playback_time,
    },
};
use crate::{route::Route, theme::*};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct PlaylistFolder {
    section: String,
    directory: Vec<String>,
}

impl PlaylistFolder {
    fn storage_key(&self) -> String {
        if self.directory.is_empty() {
            self.section.clone()
        } else {
            format!("{}/{}", self.section, self.directory.join("/"))
        }
    }
}

#[derive(Default)]
pub(super) struct PlaylistsState {
    enabled: HashSet<PlaylistFolder>,
    note_panel: Option<PlaylistFolder>,
    fullscreen: fullscreen::Fullscreen,
    queue_focus: Option<FocusHandle>,
    state: PlaylistState,
    store: Option<PlaylistStore>,
    saved_progress: BTreeMap<String, PlaylistProgress>,
    posters: posters::Posters,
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

fn queue_with_active<'a>(active: &'a Entry, matching: &[&'a Entry]) -> Vec<&'a Entry> {
    if matching.iter().any(|entry| entry.id == active.id) {
        return matching.to_vec();
    }
    std::iter::once(active)
        .chain(matching.iter().copied())
        .collect()
}

fn can_play_inline(kind: &VideoKind) -> bool {
    match kind {
        VideoKind::Direct => NATIVE_PLAYBACK_AVAILABLE,
        VideoKind::YouTube(_) | VideoKind::Embed(_) => PROVIDER_PLAYBACK_AVAILABLE,
    }
}

impl CastleApp {
    fn open_playlist_folder(&self) -> Option<PlaylistFolder> {
        let Route::Library {
            section: Some(section),
            directory,
        } = &self.route
        else {
            return None;
        };
        let folder = PlaylistFolder {
            section: section.clone(),
            directory: directory.clone(),
        };
        self.playlists.enabled.contains(&folder).then_some(folder)
    }

    pub(super) fn reconcile_playlist_note_panel(&mut self) {
        if self.playlists.note_panel.as_ref().is_some_and(|folder| {
            !matches!(
                &self.route,
                Route::Library { section: Some(section), directory }
                    if section == &folder.section && directory == &folder.directory
            ) || !self.playlists.enabled.contains(folder)
        }) {
            self.playlists.note_panel = None;
        }
    }

    pub(super) fn close_playlist_note_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.playlists.note_panel.take().is_none() {
            return false;
        }
        self.focus_shell(window);
        cx.notify();
        true
    }

    pub(super) fn restore_playlist_state(&mut self, root: &Path) {
        let store = PlaylistStore::new(self.launcher.cache_root(), root);
        if let Ok(state) = store.load() {
            self.playlists.saved_progress = state.videos.clone();
            self.playlists.state = state;
            self.playlists.store = Some(store);
        }
    }

    fn persist_playlist_state(&mut self) {
        if let Some(store) = &self.playlists.store
            && store.save(&self.playlists.state).is_ok()
        {
            self.playlists.saved_progress = self.playlists.state.videos.clone();
        }
    }

    pub(super) fn playlist_resume_seconds(&self, id: &str) -> u64 {
        self.playlists
            .state
            .videos
            .get(id)
            .map_or(0, PlaylistProgress::resume_seconds)
    }

    pub(super) fn record_playlist_progress(
        &mut self,
        id: &str,
        position: f64,
        duration: f64,
        ended: bool,
        flush: bool,
    ) {
        let latest = PlaylistProgress::from_position(position, duration, ended);
        if latest.position_seconds == 0 && !ended {
            return;
        }
        let stored = self.playlists.saved_progress.get(id);
        let write = should_save_progress(&latest, stored, flush);
        self.playlists.state.update_progress(id, latest);
        if write {
            self.persist_playlist_state();
        }
    }

    fn autoplay_next(&self, folder: &PlaylistFolder) -> bool {
        self.playlists
            .state
            .folders
            .get(&folder.storage_key())
            .is_none_or(|entry| entry.autoplay_next)
    }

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
        let default_entry = all[self.active_playlist_index(&folder, &all)].id.clone();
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
            if this.playlists.enabled.remove(&toggle_folder) {
                this.stop_other_playlist_playback(&toggle_folder, None, cx);
                this.clear_playlist_poster_queue();
            } else {
                this.set_playlist_entry(&toggle_folder, &default_entry, cx);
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
        self.stop_other_playlist_playback(folder, Some(id), cx);
        self.playlists.enabled.insert(folder.clone());
        self.playlists
            .queue_focus
            .get_or_insert_with(|| cx.focus_handle());
        let state = self
            .playlists
            .state
            .folders
            .entry(folder.storage_key())
            .or_default();
        if state.active_video_id != id {
            state.active_video_id = id.to_owned();
            self.persist_playlist_state();
        }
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
        self.start_inline_playlist_entry(folder, id, video, cx);
    }

    pub(super) fn playlist_playback_ended(
        &mut self,
        folder: &PlaylistFolder,
        entry: &str,
        cx: &mut Context<Self>,
    ) {
        if !self.autoplay_next(folder) || !self.playlists.enabled.contains(folder) {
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
        if !self.start_inline_playlist_entry(folder, id, video, cx) {
            cx.open_url(video.url.as_str());
            cx.notify();
        }
    }

    fn start_inline_playlist_entry(
        &mut self,
        folder: &PlaylistFolder,
        id: &str,
        video: &PlayableVideo,
        cx: &mut Context<Self>,
    ) -> bool {
        if video.kind == VideoKind::Direct {
            return self.start_playback(
                PlaybackOwner::Playlist {
                    folder: folder.clone(),
                    entry: id.to_owned(),
                },
                &video.url,
                true,
                cx,
            );
        }
        PROVIDER_PLAYBACK_AVAILABLE && self.start_provider_playback(folder, id, &video.kind, cx)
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
                        let poster = self.render_playlist_poster(&entry.video, None, 112., cx);
                        playlist_control(
                            SharedString::from(format!("playlist-video-{}", entry.id)),
                            false,
                        )
                        .flex()
                        .flex_col()
                        .items_start()
                        .justify_center()
                        .w(px(224.))
                        .min_h(px(100.))
                        .child(poster)
                        .child(div().mt_2().line_clamp(2).child(note.title.clone()))
                        .child(
                            div()
                                .mt_2()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .child(entry.video.kind.label()),
                        )
                        .children(
                            self.playlists
                                .state
                                .videos
                                .get(&entry.id)
                                .map(progress_indicator),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_playlist_video(&folder, &id, &video, cx)
                        }))
                    })),
            )
            .into_any_element()
    }

    fn active_playlist_index(&self, folder: &PlaylistFolder, entries: &[Entry]) -> usize {
        self.playlists
            .state
            .folders
            .get(&folder.storage_key())
            .and_then(|state| {
                entries
                    .iter()
                    .position(|entry| entry.id == state.active_video_id)
            })
            .unwrap_or(0)
    }

    fn render_playlist_queue(
        &self,
        library: &AppSnapshot,
        folder: &PlaylistFolder,
        all: &[Entry],
        visible: &[&Entry],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self.active_playlist_index(folder, all);
        let entry = &all[active];
        let note = &library.notes[entry.note];
        let open_url = entry.video.url.clone();
        let direct = NATIVE_PLAYBACK_AVAILABLE && entry.video.kind == VideoKind::Direct;
        let inline = can_play_inline(&entry.video.kind);
        let tracks_progress = direct
            || (PROVIDER_PLAYBACK_AVAILABLE && matches!(entry.video.kind, VideoKind::YouTube(_)));
        let playback = self.render_playlist_playback(folder, &entry.id, false, cx);
        let poster = playback
            .is_none()
            .then(|| self.render_playlist_poster(&entry.video, None, 240., cx));
        let start_entry = entry.id.clone();
        let start_folder = folder.clone();
        let start_video = entry.video.clone();
        let key_entry = entry.id.clone();
        let key_folder = folder.clone();
        let key_video = entry.video.clone();
        let autoplay = self.autoplay_next(folder);
        let autoplay_folder = folder.clone();
        let note_open = self.playlists.note_panel.as_ref() == Some(folder);
        let note_folder = folder.clone();
        let next = all.get(active + 1);
        let previous = active.checked_sub(1).and_then(|index| all.get(index));
        let queue = queue_with_active(entry, visible);
        let queue_position = queue.iter().position(|item| item.id == entry.id);
        let queue_down =
            queue_position.map_or_else(|| queue.first(), |current| queue.get(current + 1));
        let queue_up = queue_position
            .and_then(|index| index.checked_sub(1))
            .and_then(|index| queue.get(index));
        let move_up = queue_up.map(|entry| entry.id.clone());
        let move_down = queue_down.map(|entry| entry.id.clone());
        let up_folder = folder.clone();
        let down_folder = folder.clone();
        let toolbar = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .when(inline, |toolbar| {
                toolbar.child(
                    playlist_button(
                        "playlist-play-video",
                        if playback.is_some() {
                            "Reload video"
                        } else if tracks_progress && self.playlist_resume_seconds(&entry.id) > 0 {
                            "Resume video"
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
                all.iter().any(|entry| match entry.video.kind {
                    VideoKind::Direct => NATIVE_PLAYBACK_AVAILABLE,
                    VideoKind::YouTube(_) => PROVIDER_PLAYBACK_AVAILABLE,
                    VideoKind::Embed(_) => false,
                }),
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
                            let state = this
                                .playlists
                                .state
                                .folders
                                .entry(autoplay_folder.storage_key())
                                .or_default();
                            state.autoplay_next = !state.autoplay_next;
                            this.persist_playlist_state();
                            cx.notify();
                        })),
                    )
                },
            )
            .child(
                playlist_button("playlist-open-source", "Open video source", true)
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(open_url.as_str()))),
            )
            .when(inline, |toolbar| {
                toolbar.child(
                    playlist_button("playlist-fullscreen", "Fullscreen", false).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.toggle_playlist_fullscreen(window, cx)
                        }),
                    ),
                )
            })
            .when(!note_open, |toolbar| {
                toolbar.child(
                    playlist_button("playlist-open-note", "Note", false).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.playlists.note_panel = Some(note_folder.clone());
                            cx.notify();
                        },
                    )),
                )
            })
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
            .when_some(self.playlists.queue_focus.as_ref(), |body, focus| {
                body.track_focus(focus)
            })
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
            .on_action(cx.listener(move |this, _: &OpenSelected, window, cx| {
                cx.stop_propagation();
                if this
                    .playlists
                    .queue_focus
                    .as_ref()
                    .is_some_and(|focus| focus.is_focused(window))
                {
                    this.start_playlist_entry(&key_folder, &key_entry, &key_video, cx);
                }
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
                    .children(poster)
                    .children(playback)
                    .child(toolbar)
                    .when(!note_open && !note.excerpt.is_empty(), |body| {
                        body.child(
                            div()
                                .line_clamp(5)
                                .text_sm()
                                .text_color(rgb(MUTED))
                                .child(note.excerpt.clone()),
                        )
                    }),
            )
            .when(note_open, |body| {
                body.child(self.render_playlist_note_panel(library, &note.id, &note.title, cx))
            })
            .when(!note_open, |body| {
                body.child(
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
                                .children(queue.iter().map(|item| {
                                    let folder = folder.clone();
                                    let id = item.id.clone();
                                    let video = item.video.clone();
                                    let poster = self.render_playlist_poster(
                                        &item.video,
                                        Some(px(72.)),
                                        42.,
                                        cx,
                                    );
                                    let title = div()
                                        .min_w_0()
                                        .flex_1()
                                        .line_clamp(2)
                                        .child(library.notes[item.note].title.clone());
                                    playlist_control(
                                        SharedString::from(format!("playlist-entry-{id}")),
                                        item.id == entry.id,
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(poster)
                                            .child(title),
                                    )
                                    .children(
                                        self.playlists
                                            .state
                                            .videos
                                            .get(&item.id)
                                            .map(progress_indicator),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.select_playlist_video(&folder, &id, &video, cx)
                                        },
                                    ))
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_playlist_note_panel(
        &self,
        library: &AppSnapshot,
        note_id: &str,
        title: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let status = |message: &'static str| div().text_sm().text_color(rgb(MUTED)).child(message);
        let body = match library.note_content(note_id) {
            None => status("The note could not be loaded."),
            Some(content) if content.content.trim().is_empty() => {
                status("This note does not have any body content yet.")
            }
            Some(content) => div().children(
                markdown::parse(&content.content)
                    .into_iter()
                    .enumerate()
                    .map(|(index, block)| {
                        div().id(("playlist-markdown-block", index)).child(
                            self.render_markdown_block(block, index, None, note_id, library, cx),
                        )
                    }),
            ),
        };
        let route = Route::Note(note_id.to_owned());
        div()
            .id("playlist-note-panel")
            .w(px(360.))
            .max_w(gpui::relative(0.46))
            .flex_none()
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_hidden()
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(PANEL))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .p_3()
                    .border_b_1()
                    .border_color(rgb(LINE))
                    .child(
                        div()
                            .min_w_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title.to_owned()),
                    )
                    .child(
                        playlist_button("playlist-close-note", "Close", false).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.close_playlist_note_panel(window, cx);
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("playlist-note-{note_id}")))
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .p_3()
                    .child(body),
            )
            .child(
                div()
                    .flex_none()
                    .p_3()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(
                        playlist_button("playlist-full-note", "Open full note", false).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.follow_reader_route(route.clone(), None, window, cx);
                            }),
                        ),
                    ),
            )
            .into_any_element()
    }
}

fn should_save_progress(
    latest: &PlaylistProgress,
    stored: Option<&PlaylistProgress>,
    flush: bool,
) -> bool {
    if let Some(stored) = stored {
        !latest.same_position(stored)
            && (flush
                || latest.completed != stored.completed
                || latest.position_seconds.abs_diff(stored.position_seconds) >= 5)
    } else {
        flush || latest.completed || latest.position_seconds >= 5
    }
}

fn progress_indicator(progress: &PlaylistProgress) -> Div {
    let caption = if progress.completed {
        "Watched".to_owned()
    } else if progress.duration_seconds == 0 {
        playback_time(progress.position_seconds as f64)
    } else {
        format!(
            "{} / {}",
            playback_time(progress.position_seconds as f64),
            playback_time(progress.duration_seconds as f64)
        )
    };
    div()
        .mt_2()
        .flex()
        .flex_col()
        .gap_1()
        .text_xs()
        .text_color(rgb(MUTED))
        .child(caption)
        .when(progress.ratio() > 0., |bar| {
            bar.child(
                div().w_full().h(px(3.)).bg(rgb(LINE)).child(
                    div()
                        .h_full()
                        .w(gpui::relative(progress.ratio() as f32))
                        .bg(rgb(ACCENT)),
                ),
            )
        })
}

fn playlist_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    playlist_control(id, selected).child(div().line_clamp(2).child(label.into()))
}

fn playlist_control(id: impl Into<SharedString>, selected: bool) -> Stateful<Div> {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_an_active_video_visible_when_filtered_out() {
        let video = find_playable_videos("https://example.com/recording.mp4").remove(0);
        let first = Entry {
            id: "first".into(),
            note: 0,
            video: video.clone(),
        };
        let active = Entry {
            id: "active".into(),
            note: 1,
            video,
        };
        let ids = |queue: Vec<&Entry>| {
            queue
                .into_iter()
                .map(|entry| entry.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(queue_with_active(&active, &[&first])),
            ["active", "first"]
        );
        assert_eq!(
            ids(queue_with_active(&active, &[&first, &active])),
            ["first", "active"]
        );
        assert_eq!(ids(queue_with_active(&active, &[])), ["active"]);
    }

    #[test]
    fn saves_checkpoints_and_flushes_short_changes() {
        let base = PlaylistProgress::from_position(10., 80., false);
        let small = PlaylistProgress::from_position(13., 80., false);
        let checkpoint = PlaylistProgress::from_position(15., 80., false);
        let completed = PlaylistProgress::from_position(80., 80., true);
        assert!(!should_save_progress(&small, Some(&base), false));
        assert!(should_save_progress(&small, Some(&base), true));
        assert!(should_save_progress(&checkpoint, Some(&base), false));
        assert!(should_save_progress(&completed, Some(&base), false));
        assert!(!should_save_progress(&completed, Some(&completed), true));
    }
}
