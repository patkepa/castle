use std::time::{Duration, Instant};

use gpui::{AnyElement, Context, div, prelude::*, rgb};

use super::{CastleApp, PlaylistFolder, media_surface, player_button};
use crate::theme::*;
use crate::ui::media::VideoKind;

pub(in crate::ui) const AVAILABLE: bool = cfg!(target_os = "macos");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Loading,
    Ready,
    Failed,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Snapshot {
    position: f64,
    duration: f64,
    status: u32,
    completions: u32,
}

impl Snapshot {
    fn status(self) -> Status {
        match self.status {
            0 => Status::Loading,
            1 => Status::Ready,
            _ => Status::Failed,
        }
    }

    fn progress_changed(self, previous: Self) -> bool {
        self.position as u64 != previous.position as u64
            || self.duration as u64 != previous.duration as u64
            || self.completions != previous.completions
    }
}

pub(super) struct Session {
    owner: Owner,
    player: platform::Player,
    status: Status,
    snapshot: Snapshot,
    started: Instant,
}

enum Owner {
    Playlist {
        folder: PlaylistFolder,
        entry: String,
    },
    Stash {
        note: String,
        video: String,
    },
}

impl Session {
    pub(super) fn playlist(&self) -> Option<(&PlaylistFolder, &str)> {
        match &self.owner {
            Owner::Playlist { folder, entry } => Some((folder, entry)),
            Owner::Stash { .. } => None,
        }
    }

    pub(super) fn finish(self, app: &mut CastleApp) {
        let current = self.player.snapshot();
        self.player.close();
        if let Some((_, entry)) = self.playlist() {
            app.record_playlist_progress(
                entry,
                current.position,
                current.duration,
                current.completions != self.snapshot.completions,
                true,
            );
        }
    }
}

impl CastleApp {
    pub(in crate::ui) fn start_provider_playback(
        &mut self,
        folder: &PlaylistFolder,
        entry: &str,
        kind: &VideoKind,
        cx: &mut Context<Self>,
    ) -> bool {
        self.start_web_player(
            Owner::Playlist {
                folder: folder.clone(),
                entry: entry.to_owned(),
            },
            kind,
            cx,
        )
    }

    pub(in crate::ui) fn start_stash_video(
        &mut self,
        note: &str,
        video: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        self.start_web_player(
            Owner::Stash {
                note: note.to_owned(),
                video: video.to_owned(),
            },
            &VideoKind::YouTube(video.to_owned()),
            cx,
        )
    }

    fn start_web_player(&mut self, owner: Owner, kind: &VideoKind, cx: &mut Context<Self>) -> bool {
        self.stop_playback(cx);
        let resume = match &owner {
            Owner::Playlist { entry, .. } => self.playlist_resume_seconds(entry),
            Owner::Stash { .. } => 0,
        };
        let Some(url) = kind.provider_url(resume) else {
            return false;
        };
        let Some(player) = platform::Player::open(&url, matches!(kind, VideoKind::YouTube(_)))
        else {
            return false;
        };
        self.playback.provider = Some(Session {
            owner,
            player,
            status: Status::Loading,
            snapshot: Snapshot::default(),
            started: Instant::now(),
        });
        let generation = self.playback.generation;
        let background = cx.background_executor().clone();
        self.playback.tick = Some(cx.spawn(async move |this, cx| {
            loop {
                background.timer(Duration::from_millis(250)).await;
                let active = this
                    .update(cx, |this, cx| {
                        this.playback.generation == generation && this.poll_provider_playback(cx)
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

    fn poll_provider_playback(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.playback.provider.as_mut() else {
            return false;
        };
        let current = session.player.snapshot();
        let mut status = current.status();
        if status == Status::Loading && session.started.elapsed() > Duration::from_secs(20) {
            status = Status::Failed;
        }
        if status != session.status {
            session.status = status;
            cx.notify();
        }
        if status == Status::Failed {
            session.player.close();
        }
        let ended = current.completions != session.snapshot.completions;
        let report = session
            .playlist()
            .filter(|_| current.progress_changed(session.snapshot))
            .map(|(folder, entry)| (folder.clone(), entry.to_owned()));
        session.snapshot = current;
        if let Some((folder, entry)) = report {
            self.record_playlist_progress(&entry, current.position, current.duration, ended, ended);
            cx.notify();
            if ended {
                self.playlist_playback_ended(&folder, &entry, cx);
            }
        }
        status != Status::Failed
    }

    pub(in crate::ui) fn hide_provider_player(&self) {
        if let Some(session) = &self.playback.provider {
            session.player.hide();
        }
    }

    pub(super) fn render_provider_playback(
        &self,
        folder: &PlaylistFolder,
        entry: &str,
        fullscreen: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.playback.provider.as_ref()?;
        (session.playlist() == Some((folder, entry)))
            .then(|| self.render_web_player(session, fullscreen, cx))
    }

    pub(in crate::ui) fn playing_stash_video(&self) -> Option<(&str, &str)> {
        let session = self.playback.provider.as_ref()?;
        match &session.owner {
            Owner::Stash { note, video } => Some((note, video)),
            Owner::Playlist { .. } => None,
        }
    }

    pub(in crate::ui) fn reconcile_stash_video_visibility(
        &self,
        visible: bool,
        cx: &mut Context<Self>,
    ) {
        if visible || self.playing_stash_video().is_none() {
            return;
        }
        self.hide_provider_player();
        let generation = self.playback.generation;
        let entity = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = entity.update(cx, |this, cx| {
                if this.playback.generation == generation {
                    this.stop_playback(cx);
                    cx.notify();
                }
            });
        });
    }

    pub(in crate::ui) fn render_stash_playback(
        &self,
        note: &str,
        video: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.playback.provider.as_ref()?;
        (self.playing_stash_video() == Some((note, video)))
            .then(|| self.render_web_player(session, false, cx))
    }

    fn render_web_player(
        &self,
        session: &Session,
        fullscreen: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let visible = !self.library_chooser_visible
            && self.search_palette.is_none()
            && !self.view_settings.open
            && !self.chat_visible();
        div()
            .id("web-video-player")
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .border_1()
            .border_color(rgb(LINE))
            .bg(rgb(NAV))
            .when(fullscreen, |player| player.flex_1().min_h_0())
            .when(session.status != Status::Failed, |container| {
                container.child(
                    media_surface(fullscreen)
                        .when(!fullscreen, |surface| surface.flex_none())
                        .when(visible, |surface| surface.child(session.player.surface())),
                )
            })
            .when(session.status == Status::Loading, |container| {
                container.child(
                    div()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child("Loading video…"),
                )
            })
            .when(session.status == Status::Failed, |container| {
                container.child(
                    div()
                        .text_sm()
                        .text_color(rgb(DANGER))
                        .child("This video could not be loaded."),
                )
            })
            .child(
                div().child(player_button("web-video-close", "Close player").on_click(
                    cx.listener(|this, _, _, cx| {
                        this.stop_playback(cx);
                        cx.notify();
                    }),
                )),
            )
            .into_any_element()
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::{
        ffi::{CString, c_char, c_void},
        ptr::{NonNull, null_mut},
        rc::Rc,
    };

    use gpui::{AnyElement, Bounds, Pixels, canvas, prelude::*};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use url::Url;

    use super::Snapshot;

    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    }

    impl From<Bounds<Pixels>> for Rect {
        fn from(bounds: Bounds<Pixels>) -> Self {
            Self {
                x: bounds.origin.x.into(),
                y: bounds.origin.y.into(),
                width: bounds.size.width.into(),
                height: bounds.size.height.into(),
            }
        }
    }

    unsafe extern "C" {
        fn castle_playlist_web_player_open(
            url: *const c_char,
            youtube_script: *const c_char,
        ) -> *mut c_void;
        fn castle_playlist_web_player_place(
            player: *mut c_void,
            parent: *mut c_void,
            full: Rect,
            visible: Rect,
        );
        fn castle_playlist_web_player_snapshot(player: *mut c_void) -> Snapshot;
        fn castle_playlist_web_player_close(player: *mut c_void);
        fn castle_playlist_web_player_release(player: *mut c_void);
    }

    struct Handle {
        pointer: NonNull<c_void>,
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { castle_playlist_web_player_release(self.pointer.as_ptr()) };
        }
    }

    pub(super) struct Player(Rc<Handle>);

    impl Player {
        pub(super) fn open(url: &Url, youtube: bool) -> Option<Self> {
            let url = CString::new(url.as_str()).ok()?;
            let script = youtube
                .then(|| CString::new(include_str!("../../../platform/macos/playlist_youtube.js")))
                .transpose()
                .ok()?;
            let script = script
                .as_ref()
                .map_or(std::ptr::null(), |text| text.as_ptr());
            let pointer =
                NonNull::new(unsafe { castle_playlist_web_player_open(url.as_ptr(), script) })?;
            Some(Self(Rc::new(Handle { pointer })))
        }

        pub(super) fn close(&self) {
            unsafe { castle_playlist_web_player_close(self.0.pointer.as_ptr()) };
        }

        pub(super) fn hide(&self) {
            unsafe {
                castle_playlist_web_player_place(
                    self.0.pointer.as_ptr(),
                    null_mut(),
                    Rect::default(),
                    Rect::default(),
                )
            };
        }

        pub(super) fn snapshot(&self) -> Snapshot {
            unsafe { castle_playlist_web_player_snapshot(self.0.pointer.as_ptr()) }
        }

        pub(super) fn surface(&self) -> AnyElement {
            let player = self.0.clone();
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    let parent = HasWindowHandle::window_handle(window)
                        .ok()
                        .and_then(|handle| {
                            if let RawWindowHandle::AppKit(handle) = handle.as_raw() {
                                Some(handle.ns_view)
                            } else {
                                None
                            }
                        });
                    let visible = bounds.intersect(&window.content_mask().bounds);
                    unsafe {
                        castle_playlist_web_player_place(
                            player.pointer.as_ptr(),
                            parent.map_or(null_mut(), NonNull::as_ptr),
                            bounds.into(),
                            visible.into(),
                        )
                    };
                },
            )
            .size_full()
            .into_any_element()
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use gpui::{AnyElement, div, prelude::*};
    use url::Url;

    use super::Snapshot;

    pub(super) struct Player;

    impl Player {
        pub(super) fn open(_: &Url, _: bool) -> Option<Self> {
            None
        }

        pub(super) fn close(&self) {}

        pub(super) fn hide(&self) {}

        pub(super) fn snapshot(&self) -> Snapshot {
            Snapshot {
                status: 2,
                ..Snapshot::default()
            }
        }

        pub(super) fn surface(&self) -> AnyElement {
            div().into_any_element()
        }
    }
}
