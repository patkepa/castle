use std::time::{Duration, Instant};

use gpui::{AnyElement, Context, div, prelude::*, px, rgb};
use url::Url;

use super::{CastleApp, PlaylistFolder, player_button};
use crate::theme::*;

pub(in crate::ui) const AVAILABLE: bool = cfg!(target_os = "macos");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Loading,
    Ready,
    Failed,
}

pub(super) struct Session {
    pub(super) folder: PlaylistFolder,
    pub(super) entry: String,
    player: platform::Player,
    status: Status,
    started: Instant,
}

impl Session {
    pub(super) fn close(self) {
        self.player.close();
    }
}

impl CastleApp {
    pub(in crate::ui) fn start_provider_playback(
        &mut self,
        folder: &PlaylistFolder,
        entry: &str,
        url: &Url,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(player) = platform::Player::open(url) else {
            return false;
        };
        self.stop_playback(cx);
        self.playback.provider = Some(Session {
            folder: folder.clone(),
            entry: entry.to_owned(),
            player,
            status: Status::Loading,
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
        let mut status = session.player.status();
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
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.playback.provider.as_ref()?;
        if session.folder != *folder || session.entry != entry {
            return None;
        }
        let visible = !self.library_chooser_visible && self.search_palette.is_none();
        Some(
            div()
                .id("playlist-provider-player")
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .border_1()
                .border_color(rgb(LINE))
                .bg(rgb(NAV))
                .when(session.status != Status::Failed, |container| {
                    container.child(
                        div()
                            .h(px(260.))
                            .flex_none()
                            .bg(rgb(0x000000))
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
                .child(div().child(
                    player_button("playlist-provider-close", "Close player").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.stop_playback(cx);
                            cx.notify();
                        },
                    )),
                ))
                .into_any_element(),
        )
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

    use super::Status;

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
        fn castle_playlist_web_player_open(url: *const c_char) -> *mut c_void;
        fn castle_playlist_web_player_place(
            player: *mut c_void,
            parent: *mut c_void,
            full: Rect,
            visible: Rect,
        );
        fn castle_playlist_web_player_status(player: *mut c_void) -> u32;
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
        pub(super) fn open(url: &Url) -> Option<Self> {
            let url = CString::new(url.as_str()).ok()?;
            let pointer = NonNull::new(unsafe { castle_playlist_web_player_open(url.as_ptr()) })?;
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

        pub(super) fn status(&self) -> Status {
            match unsafe { castle_playlist_web_player_status(self.0.pointer.as_ptr()) } {
                0 => Status::Loading,
                1 => Status::Ready,
                _ => Status::Failed,
            }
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

    use super::Status;

    pub(super) struct Player;

    impl Player {
        pub(super) fn open(_: &Url) -> Option<Self> {
            None
        }

        pub(super) fn close(&self) {}

        pub(super) fn hide(&self) {}

        pub(super) fn status(&self) -> Status {
            Status::Failed
        }

        pub(super) fn surface(&self) -> AnyElement {
            div().into_any_element()
        }
    }
}
