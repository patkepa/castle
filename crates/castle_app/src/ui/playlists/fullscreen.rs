use gpui::{AnyElement, Context, FontWeight, Window, div, prelude::*, px, rgb};

use super::{CastleApp, PlaylistFolder, can_play_inline};
use crate::theme::*;

#[derive(Default)]
pub(super) struct Fullscreen {
    folder: Option<PlaylistFolder>,
    window: NativeWindow,
}

#[derive(Default, Debug, Eq, PartialEq)]
enum NativeWindow {
    #[default]
    Windowed,
    Entering,
    OwnedFullscreen,
    ExistingFullscreen,
    Leaving,
}

impl Fullscreen {
    // A window that was fullscreen before playback belongs to the user.
    // During transitions, wait for the observed state before toggling again.
    fn update_window(&mut self, fullscreen: bool) -> bool {
        let active = self.folder.is_some();
        match (&self.window, fullscreen, active) {
            (NativeWindow::Windowed | NativeWindow::Leaving, false, true) => {
                self.window = NativeWindow::Entering;
                true
            }
            (NativeWindow::Windowed, true, true) => {
                self.window = NativeWindow::ExistingFullscreen;
                false
            }
            (NativeWindow::Entering, true, true) => {
                self.window = NativeWindow::OwnedFullscreen;
                false
            }
            (NativeWindow::Entering | NativeWindow::OwnedFullscreen, true, false) => {
                self.window = NativeWindow::Leaving;
                true
            }
            (NativeWindow::OwnedFullscreen | NativeWindow::ExistingFullscreen, false, _) => {
                self.folder = None;
                self.window = NativeWindow::Windowed;
                false
            }
            (NativeWindow::ExistingFullscreen, true, false)
            | (NativeWindow::Leaving, false, false) => {
                self.window = NativeWindow::Windowed;
                false
            }
            _ => false,
        }
    }

    fn sync_window(&mut self, window: &Window) {
        if self.update_window(window.is_fullscreen()) {
            window.toggle_fullscreen();
        }
    }
}

impl CastleApp {
    pub(in crate::ui) fn playlist_key_context(&self) -> &'static str {
        if self.open_playlist_folder().is_some()
            && self.search_palette.is_none()
            && !self.library_chooser_visible
            && !self.view_settings.open
        {
            "Castle CastlePlaylistView"
        } else {
            "Castle"
        }
    }

    pub(in crate::ui) fn toggle_playlist_fullscreen(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.close_playlist_fullscreen(window, cx) {
            return;
        }
        let Some(folder) = self.open_playlist_folder() else {
            return;
        };
        let Some(library) = self.library_state.snapshot() else {
            return;
        };
        let videos = self.playlists.videos(library, &folder);
        let Some(entry) = videos
            .entries
            .get(self.active_playlist_index(&folder, &videos.entries))
        else {
            return;
        };
        if can_play_inline(&entry.video.kind) {
            self.playlists.fullscreen.folder = Some(folder);
            self.playlists.fullscreen.sync_window(window);
            self.focus_shell(window, cx);
            cx.notify();
        }
    }

    pub(in crate::ui) fn close_playlist_fullscreen(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.playlists.fullscreen.folder.take().is_none() {
            return false;
        }
        self.playlists.fullscreen.sync_window(window);
        self.focus_shell(window, cx);
        cx.notify();
        true
    }

    pub(in crate::ui) fn prepare_playlist_fullscreen(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.playlists.fullscreen.sync_window(window);
        let result = self.render_fullscreen_playlist(cx);
        if result.is_none() && self.playlists.fullscreen.folder.is_some() {
            self.close_playlist_fullscreen(window, cx);
        }
        result
    }

    fn render_fullscreen_playlist(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let folder = self.playlists.fullscreen.folder.as_ref()?;
        if self.open_playlist_folder().as_ref() != Some(folder) || self.library_chooser_visible {
            return None;
        }
        let library = self.library_state.snapshot()?;
        let videos = self.playlists.videos(library, folder);
        let entry = videos
            .entries
            .get(self.active_playlist_index(folder, &videos.entries))?;
        let title = library.notes[entry.note].title.clone();
        let stage = self.render_playlist_playback(folder, &entry.id, true, cx);
        let start = stage.is_none().then(|| {
            let folder = folder.clone();
            let id = entry.id.clone();
            let video = entry.video.clone();
            self.page_button(
                "fullscreen-play",
                if self.playlist_resume_seconds(&id) > 0 {
                    "Resume video"
                } else {
                    "Play video"
                },
                true,
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.start_playlist_entry(&folder, &id, &video, cx);
            }))
        });
        Some(
            div()
                .id("playlist-fullscreen-view")
                .size_full()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(px(crate::ui::brick::GAP))
                .p_3()
                .bg(rgb(CANVAS))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .min_w_0()
                                .line_clamp(1)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap(px(crate::ui::brick::GAP))
                                .children(start)
                                .child(
                                    self.page_button(
                                        "playlist-exit-fullscreen",
                                        "Exit fullscreen",
                                        false,
                                        cx,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, window, cx| {
                                            this.close_playlist_fullscreen(window, cx);
                                        },
                                    )),
                                ),
                        ),
                )
                .child(stage.unwrap_or_else(|| {
                    self.render_playlist_poster(&entry.video, None, 240., cx)
                        .h(px(0.))
                        .min_h_0()
                        .flex_1()
                        .into_any_element()
                }))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn requested() -> Fullscreen {
        Fullscreen {
            folder: Some(PlaylistFolder {
                section: "library".into(),
                directory: Vec::new(),
            }),
            ..Fullscreen::default()
        }
    }

    #[test]
    fn waits_to_exit_when_fullscreen_is_cancelled_during_entry() {
        let mut stage = requested();
        assert!(stage.update_window(false));
        stage.folder = None;
        assert!(!stage.update_window(false));
        assert!(stage.update_window(true));
        assert!(!stage.update_window(true));
        assert!(!stage.update_window(false));
        assert_eq!(stage.window, NativeWindow::Windowed);
    }

    #[test]
    fn keeps_an_existing_fullscreen_window_and_respects_external_exit() {
        let mut stage = requested();
        assert!(!stage.update_window(true));
        stage.folder = None;
        assert!(!stage.update_window(true));
        assert_eq!(stage.window, NativeWindow::Windowed);

        let mut stage = requested();
        assert!(stage.update_window(false));
        assert!(!stage.update_window(true));
        assert!(!stage.update_window(false));
        assert!(stage.folder.is_none());
    }

    #[test]
    fn reenters_only_after_the_previous_fullscreen_session_has_exited() {
        let mut stage = requested();
        assert!(stage.update_window(false));
        assert!(!stage.update_window(true));
        stage.folder = None;
        assert!(stage.update_window(true));

        stage.folder = requested().folder;
        assert!(!stage.update_window(true));
        assert!(stage.update_window(false));
        assert!(!stage.update_window(true));
        assert_eq!(stage.window, NativeWindow::OwnedFullscreen);
    }
}
