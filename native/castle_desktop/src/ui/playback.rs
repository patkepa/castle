mod platform;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, Context, Div, ObjectFit, RenderImage, SharedString, Stateful, StyledImage, Task,
    div, img, prelude::*, px, rgb,
};
use url::Url;

use super::{CastleApp, playlists::PlaylistFolder};
use crate::theme::*;
use platform::{Player, Snapshot};

pub(super) const NATIVE_PLAYBACK_AVAILABLE: bool = platform::AVAILABLE;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum PlaybackOwner {
    Playlist {
        folder: PlaylistFolder,
        entry: String,
    },
    Note {
        note: String,
        asset: String,
        inline: bool,
    },
}

#[derive(Default)]
pub(super) struct PlaybackState {
    session: Option<Session>,
    generation: u64,
    tick: Option<Task<()>>,
}

struct Session {
    owner: PlaybackOwner,
    player: Player,
    video: bool,
    state: Snapshot,
    image: Option<Arc<RenderImage>>,
    muted: bool,
    started: Instant,
    error: Option<&'static str>,
}

impl Snapshot {
    fn presentation(&self) -> (u64, u64, u32, u32, u32) {
        (
            self.position as u64,
            self.duration as u64,
            self.status,
            self.playing,
            self.ended,
        )
    }

    fn sanitize(&mut self) {
        self.position = if self.position.is_finite() {
            self.position.max(0.)
        } else {
            0.
        };
        self.duration = if self.duration.is_finite() {
            self.duration.max(0.)
        } else {
            0.
        };
    }
}

impl CastleApp {
    pub(super) fn start_playback(
        &mut self,
        owner: PlaybackOwner,
        url: &Url,
        video: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(player) = Player::open(url, video) else {
            return false;
        };
        self.stop_playback(cx);
        player.play(true);
        self.playback.session = Some(Session {
            owner,
            player,
            video,
            state: Snapshot {
                playing: 1,
                ..Snapshot::default()
            },
            image: None,
            muted: false,
            started: Instant::now(),
            error: None,
        });
        let generation = self.playback.generation;
        let background = cx.background_executor().clone();
        self.playback.tick = Some(cx.spawn(async move |this, cx| {
            loop {
                background.timer(Duration::from_millis(33)).await;
                let active = this
                    .update(cx, |this, cx| {
                        this.playback.generation == generation && this.poll_playback(cx)
                    })
                    .unwrap_or(false);
                if !active {
                    break;
                }
            }
        }));
        cx.notify();
        true
    }

    fn poll_playback(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.playback.session.as_mut() else {
            return false;
        };
        let (mut current, frame) = session.player.poll();
        current.sanitize();
        if current.status == 2
            || (current.status == 0 && session.started.elapsed() > Duration::from_secs(20))
        {
            session.player.play(false);
            session.error = Some("This media could not be played.");
            cx.notify();
            return false;
        }
        let ended = current.ended != 0 && session.state.ended == 0;
        let changed = frame.is_some() || current.presentation() != session.state.presentation();
        session.state = current;
        if let Some(frame) = frame
            && let Some(previous) = session.image.replace(frame)
        {
            cx.drop_image(previous, None);
        }
        if changed {
            cx.notify();
        }
        if ended && let PlaybackOwner::Playlist { folder, entry } = &session.owner {
            let folder = folder.clone();
            let entry = entry.clone();
            self.playlist_playback_ended(&folder, &entry, cx);
        }
        true
    }

    pub(super) fn stop_playback(&mut self, cx: &mut Context<Self>) {
        self.playback.generation = self.playback.generation.wrapping_add(1);
        self.playback.tick = None;
        if let Some(session) = self.playback.session.take()
            && let Some(image) = session.image
        {
            cx.drop_image(image, None);
        }
    }

    pub(super) fn playing_playlist(&self) -> Option<(&PlaylistFolder, &str)> {
        let PlaybackOwner::Playlist { folder, entry } = &self.playback.session.as_ref()?.owner
        else {
            return None;
        };
        Some((folder, entry))
    }

    pub(super) fn stop_other_playlist_playback(
        &mut self,
        folder: &PlaylistFolder,
        entry: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if let Some(Session {
            owner:
                PlaybackOwner::Playlist {
                    folder: active,
                    entry: playing,
                },
            ..
        }) = &self.playback.session
            && active == folder
            && entry != Some(playing)
        {
            self.stop_playback(cx);
        }
    }

    pub(super) fn render_note_playback(
        &self,
        note_id: &str,
        inline_asset: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.playback.session.as_ref()?;
        if let PlaybackOwner::Note {
            note,
            asset,
            inline,
        } = &session.owner
            && note == note_id
            && inline_asset == inline.then_some(asset.as_str())
        {
            let asset = asset.clone();
            return Some(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(self.render_playback(session, cx))
                    .child(div().child(
                        player_button("media-open-system", "Open in system player").on_click(
                            cx.listener(move |this, _, _, cx| {
                                if let Some(path) = this
                                    .library_state
                                    .snapshot()
                                    .and_then(|library| library.asset_path(&asset))
                                {
                                    this.stop_playback(cx);
                                    cx.open_with_system(&path);
                                    cx.notify();
                                }
                            }),
                        ),
                    ))
                    .into_any_element(),
            );
        }
        None
    }

    pub(super) fn render_playlist_playback(
        &self,
        folder: &PlaylistFolder,
        entry: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.playback.session.as_ref()?;
        if let PlaybackOwner::Playlist {
            folder: active,
            entry: playing,
        } = &session.owner
            && active == folder
            && playing == entry
        {
            return Some(self.render_playback(session, cx));
        }
        None
    }

    fn render_playback(&self, session: &Session, cx: &mut Context<Self>) -> AnyElement {
        let state = &session.state;
        let progress = if state.duration > 0. {
            (state.position / state.duration).clamp(0., 1.)
        } else {
            0.
        };
        let active = session.error.is_none();
        let in_motion = state.playing != 0 && state.ended == 0;
        let transport = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .when(active, |row| {
                row.child(
                    player_button("media-play-pause", if in_motion { "Pause" } else { "Play" })
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(session) = this.playback.session.as_mut() {
                                if session.state.playing == 0 || session.state.ended != 0 {
                                    if session.state.ended != 0 {
                                        session.player.seek(0.);
                                    }
                                    session.player.play(true);
                                    session.state.playing = 1;
                                    session.state.ended = 0;
                                } else {
                                    session.player.play(false);
                                    session.state.playing = 0;
                                }
                                cx.notify();
                            }
                        })),
                )
                .when(state.duration > 0., |row| {
                    row.children(
                        [
                            ("media-back", "Back 10s", -10.),
                            ("media-forward", "Forward 10s", 10.),
                        ]
                        .map(|(id, label, offset)| {
                            player_button(id, label).on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(session) = this.playback.session.as_mut() {
                                    let position = (session.state.position + offset)
                                        .clamp(0., session.state.duration);
                                    session.player.seek(position);
                                    session.state.position = position;
                                    session.state.ended = 0;
                                    cx.notify();
                                }
                            }))
                        }),
                    )
                })
                .child(
                    player_button("media-mute", if session.muted { "Unmute" } else { "Mute" })
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(session) = this.playback.session.as_mut() {
                                session.muted = !session.muted;
                                session.player.mute(session.muted);
                                cx.notify();
                            }
                        })),
                )
            })
            .child(
                player_button("media-close", "Close player").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.stop_playback(cx);
                        cx.notify();
                    },
                )),
            )
            .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                "{} / {}",
                playback_time(state.position),
                playback_time(state.duration)
            )));
        div()
            .id("inline-media-player")
            .flex()
            .flex_col()
            .gap_2()
            .my_2()
            .p_3()
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(NAV))
            .when(session.video, |player| {
                player.child(
                    div()
                        .relative()
                        .w_full()
                        .h(px(260.))
                        .bg(rgb(0x000000))
                        .when_some(session.image.as_ref(), |area, frame| {
                            area.child(
                                img(frame.clone())
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .size_full()
                                    .object_fit(ObjectFit::Contain),
                            )
                        }),
                )
            })
            .when_some(
                session
                    .error
                    .or((state.status == 0).then_some("Loading media…")),
                |player, message| {
                    player.child(
                        div()
                            .text_sm()
                            .text_color(rgb(if session.error.is_some() {
                                DANGER
                            } else {
                                MUTED
                            }))
                            .child(message),
                    )
                },
            )
            .when(state.duration > 0., |player| {
                player.child(
                    div().h(px(3.)).w_full().bg(rgb(LINE)).child(
                        div()
                            .h_full()
                            .w(gpui::relative(progress as f32))
                            .bg(rgb(ACCENT)),
                    ),
                )
            })
            .child(transport)
            .into_any_element()
    }
}

fn playback_time(seconds: f64) -> String {
    let seconds = seconds as u64;
    let hours = seconds / 3600;
    let minutes = seconds / 60 % 60;
    let rest = seconds % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{rest:02}")
    } else {
        format!("{minutes}:{rest:02}")
    }
}

fn player_button(id: &'static str, text: &'static str) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .tab_index(0)
        .cursor_pointer()
        .px_2()
        .py_1()
        .text_xs()
        .rounded_sm()
        .border_1()
        .border_color(rgb(LINE))
        .bg(rgb(PANEL))
        .hover(|style| style.bg(rgb(ACTIVE)))
        .focus(|style| style.border_color(rgb(ACCENT)))
        .child(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_support_long_recordings_and_indefinite_streams() {
        let mut status = Snapshot {
            position: -3.,
            duration: f64::NAN,
            ..Default::default()
        };
        status.sanitize();
        assert_eq!(playback_time(status.position), "0:00");
        assert_eq!(playback_time(status.duration), "0:00");
        assert_eq!(playback_time(3700.), "1:01:40");
    }
}
