mod platform;
mod provider;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, Context, Div, ObjectFit, RenderImage, StyledImage, Task, div, img, prelude::*, px,
    rgb,
};

use url::Url;

use super::{CastleApp, brick, playlists::PlaylistFolder};
use crate::theme::*;
use platform::{Player, Snapshot};

pub(super) const NATIVE_PLAYBACK_AVAILABLE: bool = platform::AVAILABLE;
pub(super) const PROVIDER_PLAYBACK_AVAILABLE: bool = provider::AVAILABLE;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum PlaybackOwner {
    Chat,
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
    provider: Option<provider::Session>,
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
    resume: Option<Resume>,
    error: Option<&'static str>,
}

struct Resume {
    position: f64,
    seeking_since: Option<Instant>,
}

fn resume_for_duration(position: f64, duration: f64) -> f64 {
    if duration > 0. && position >= duration - 10. {
        0.
    } else {
        position
    }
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
        let resume = if let PlaybackOwner::Playlist { entry, .. } = &owner {
            let position = self.playlist_resume_seconds(entry);
            (position > 0).then_some(Resume {
                position: position as f64,
                seeking_since: None,
            })
        } else {
            None
        };
        if resume.is_none() {
            player.play(true);
        }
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
            resume,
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
        if current.status == 1
            && let Some(resume) = &mut session.resume
        {
            if let Some(since) = resume.seeking_since {
                if current.position + 1. >= resume.position
                    || since.elapsed() >= Duration::from_secs(3)
                {
                    session.resume = None;
                } else {
                    current.position = resume.position;
                    current.playing = 1;
                }
            } else {
                let position = resume_for_duration(resume.position, current.duration);
                if position > 0. {
                    resume.position = position;
                    resume.seeking_since = Some(Instant::now());
                    session.player.resume(position);
                    current.position = position;
                } else {
                    session.resume = None;
                    session.player.play(true);
                }
                current.playing = 1;
            }
        }
        let ended = current.ended != 0 && session.state.ended == 0;
        let status_changed = current.presentation() != session.state.presentation();
        let changed = frame.is_some() || status_changed;
        session.state = current;
        if let Some(frame) = frame
            && let Some(previous) = session.image.replace(frame)
        {
            cx.drop_image(previous, None);
        }
        if changed {
            cx.notify();
        }
        let report = if session.resume.is_none()
            && status_changed
            && let PlaybackOwner::Playlist { folder, entry } = &session.owner
        {
            Some((
                folder.clone(),
                entry.clone(),
                session.state.position,
                session.state.duration,
            ))
        } else {
            None
        };
        if let Some((folder, entry, position, duration)) = report {
            self.record_playlist_progress(&entry, position, duration, ended, ended);
            if ended {
                self.playlist_playback_ended(&folder, &entry, cx);
            }
        }
        true
    }

    pub(crate) fn stop_playback(&mut self, cx: &mut Context<Self>) {
        self.playback.generation = self.playback.generation.wrapping_add(1);
        self.playback.tick = None;
        if let Some(provider) = self.playback.provider.take() {
            provider.finish(self);
        }
        if let Some(session) = self.playback.session.take() {
            if let Some(image) = session.image {
                cx.drop_image(image, None);
            }
            if session.resume.is_none()
                && let PlaybackOwner::Playlist { entry, .. } = &session.owner
            {
                self.record_playlist_progress(
                    entry,
                    session.state.position,
                    session.state.duration,
                    session.state.ended != 0,
                    true,
                );
            }
        }
    }

    pub(super) fn playing_playlist(&self) -> Option<(&PlaylistFolder, &str)> {
        if let Some(provider) = &self.playback.provider {
            return Some(provider.playlist());
        }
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
        if self
            .playing_playlist()
            .is_some_and(|(active, playing)| active == folder && entry != Some(playing))
        {
            self.stop_playback(cx);
        }
    }

    fn chat_playback(&self) -> Option<&Session> {
        self.playback
            .session
            .as_ref()
            .filter(|session| session.owner == PlaybackOwner::Chat)
    }

    pub(super) fn stop_chat_playback(&mut self, cx: &mut Context<Self>) {
        if self.chat_playback().is_some() {
            self.stop_playback(cx);
        }
    }

    pub(super) fn render_chat_playback(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.chat_playback()
            .map(|session| self.render_playback(session, session.video, cx))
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
                    .child(self.render_playback(session, false, cx))
                    .child(
                        div().child(
                            self.page_button(
                                "media-open-system",
                                "Open in system player",
                                false,
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(path) = this
                                        .library_state
                                        .snapshot()
                                        .and_then(|library| library.asset_path(&asset))
                                    {
                                        this.stop_playback(cx);
                                        if let Some(url) = this
                                            .note_attachment_url(&path)
                                            .filter(|u| u.scheme() == "http")
                                        {
                                            cx.open_url(url.as_str());
                                        } else {
                                            cx.open_with_system(&path);
                                        }
                                        cx.notify();
                                    }
                                },
                            )),
                        ),
                    )
                    .into_any_element(),
            );
        }
        None
    }

    pub(super) fn render_playlist_playback(
        &self,
        folder: &PlaylistFolder,
        entry: &str,
        fullscreen: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(player) = self.render_provider_playback(folder, entry, fullscreen, cx) {
            return Some(player);
        }
        let session = self.playback.session.as_ref()?;
        if let PlaybackOwner::Playlist {
            folder: active,
            entry: playing,
        } = &session.owner
            && active == folder
            && playing == entry
        {
            return Some(self.render_playback(session, fullscreen, cx));
        }
        None
    }

    fn render_playback(
        &self,
        session: &Session,
        fullscreen: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = &session.state;
        let progress = if state.duration > 0. {
            (state.position / state.duration).clamp(0., 1.)
        } else {
            0.
        };
        let active = session.error.is_none() && state.status == 1 && session.resume.is_none();
        let in_motion = state.playing != 0 && state.ended == 0;
        let transport = div()
            .flex()
            .flex_wrap()
            .gap(px(brick::GAP))
            .items_center()
            .when(active, |row| {
                row.child(
                    self.page_button(
                        "media-play-pause",
                        if in_motion { "Pause" } else { "Play" },
                        false,
                        cx,
                    )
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
                            self.page_button(id, label, false, cx).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(session) = this.playback.session.as_mut() {
                                        let position = (session.state.position + offset)
                                            .clamp(0., session.state.duration);
                                        session.player.seek(position);
                                        session.state.position = position;
                                        session.state.ended = 0;
                                        cx.notify();
                                    }
                                },
                            ))
                        }),
                    )
                })
                .child(
                    self.page_button(
                        "media-mute",
                        if session.muted { "Unmute" } else { "Mute" },
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(session) = this.playback.session.as_mut() {
                            session.muted = !session.muted;
                            session.player.mute(session.muted);
                            cx.notify();
                        }
                    })),
                )
            })
            // The chat preview has its own close button above the media.
            .when(session.owner != PlaybackOwner::Chat, |row| {
                row.child(
                    self.page_button("media-close", "Close player", false, cx)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.stop_playback(cx);
                            cx.notify();
                        })),
                )
            })
            .child(div().text_xs().text_color(rgb(MUTED)).child(format!(
                "{} / {}",
                playback_time(state.position),
                playback_time(state.duration)
            )));
        div()
            .id("inline-media-player")
            .flex()
            .flex_col()
            .gap(px(brick::GAP))
            .my_2()
            .flex_none()
            .relative()
            .child(self.brick.stone(None).back())
            .when(fullscreen, |player| player.flex_1().min_h_0().my_0())
            .when(session.video, |player| {
                player.child(media_surface(fullscreen).when_some(
                    session.image.as_ref(),
                    |area, frame| {
                        area.child(
                            img(frame.clone())
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full()
                                .object_fit(ObjectFit::Contain),
                        )
                    },
                ))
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

fn media_surface(fullscreen: bool) -> Div {
    div()
        .relative()
        .w_full()
        .bg(rgb(0x000000))
        .when(fullscreen, |surface| surface.flex_1().min_h_0())
        .when(!fullscreen, |surface| surface.h(px(260.)))
}

pub(super) fn playback_time(seconds: f64) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_the_duration_of_the_reopened_source_before_seeking() {
        assert_eq!(resume_for_duration(27., 100.), 27.);
        assert_eq!(resume_for_duration(27., 35.), 0.);
        assert_eq!(resume_for_duration(27., 0.), 27.);
    }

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
