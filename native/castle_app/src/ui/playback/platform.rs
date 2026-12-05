use std::sync::Arc;

use gpui::RenderImage;
use url::Url;

#[repr(C)]
#[derive(Default)]
pub(super) struct Snapshot {
    pub(super) position: f64,
    pub(super) duration: f64,
    pub(super) status: u32,
    pub(super) playing: u32,
    pub(super) ended: u32,
}

pub(super) const AVAILABLE: bool = cfg!(target_os = "macos");

#[cfg(target_os = "macos")]
mod native {
    use std::{
        ffi::{CString, c_char, c_void},
        ptr::NonNull,
        slice,
    };

    use super::*;

    type FrameCallback = unsafe extern "C" fn(*mut c_void, *const u8, u32, u32, usize);

    unsafe extern "C" {
        fn castle_playback_open(source: *const c_char, video: bool) -> *mut c_void;
        fn castle_playback_close(handle: *mut c_void);
        fn castle_playback_play(handle: *mut c_void, play: bool);
        fn castle_playback_mute(handle: *mut c_void, mute: bool);
        fn castle_playback_seek(handle: *mut c_void, seconds: f64);
        fn castle_playback_resume(handle: *mut c_void, seconds: f64);
        fn castle_playback_poll(
            handle: *mut c_void,
            status: *mut Snapshot,
            context: *mut c_void,
            frame: FrameCallback,
        );
    }

    pub(in crate::ui::playback) struct Player(NonNull<c_void>);

    impl Player {
        pub(in crate::ui::playback) fn open(url: &Url, video: bool) -> Option<Self> {
            let url = CString::new(url.as_str()).ok()?;
            // The bridge reads the URL synchronously and returns an owned player.
            NonNull::new(unsafe { castle_playback_open(url.as_ptr(), video) }).map(Self)
        }

        pub(in crate::ui::playback) fn play(&self, play: bool) {
            unsafe { castle_playback_play(self.0.as_ptr(), play) };
        }

        pub(in crate::ui::playback) fn mute(&self, mute: bool) {
            unsafe { castle_playback_mute(self.0.as_ptr(), mute) };
        }

        pub(in crate::ui::playback) fn seek(&self, position: f64) {
            unsafe { castle_playback_seek(self.0.as_ptr(), position) };
        }

        pub(in crate::ui::playback) fn resume(&self, position: f64) {
            unsafe { castle_playback_resume(self.0.as_ptr(), position) };
        }

        pub(in crate::ui::playback) fn poll(&self) -> (Snapshot, Option<Arc<RenderImage>>) {
            let mut status = Snapshot::default();
            let mut frame: Option<Arc<RenderImage>> = None;
            let context = (&mut frame as *mut Option<Arc<RenderImage>>).cast::<c_void>();
            // The bridge calls back before unlocking its pixel buffer and returning.
            unsafe { castle_playback_poll(self.0.as_ptr(), &mut status, context, receive_frame) };
            (status, frame)
        }
    }

    impl Drop for Player {
        fn drop(&mut self) {
            // Player handles are owned by the UI and released on the same thread.
            unsafe { castle_playback_close(self.0.as_ptr()) };
        }
    }

    unsafe extern "C" fn receive_frame(
        context: *mut c_void,
        bytes: *const u8,
        width: u32,
        height: u32,
        stride: usize,
    ) {
        let row_bytes = width as usize * 4;
        if width == 0
            || height == 0
            || u64::from(width) * u64::from(height) > 3840 * 2160
            || stride < row_bytes
        {
            return;
        }
        let Some(length) = stride.checked_mul(height as usize) else {
            return;
        };
        let source = unsafe { slice::from_raw_parts(bytes, length) };
        let mut pixels = Vec::with_capacity(row_bytes * height as usize);
        for row in source.chunks_exact(stride) {
            pixels.extend_from_slice(&row[..row_bytes]);
        }
        if let Some(image) = image::RgbaImage::from_raw(width, height, pixels) {
            // GPUI expects BGRA frame bytes in the image buffer.
            let frame = Arc::new(RenderImage::new([image::Frame::new(image)]));
            unsafe { *context.cast::<Option<Arc<RenderImage>>>() = Some(frame) };
        }
    }
    #[cfg(test)]
    #[test]
    fn keeps_bgra_pixels_and_discards_native_row_padding() {
        let bytes = [3_u8, 2, 1, 255, 0, 0, 0, 0, 6, 5, 4, 255, 0, 0, 0, 0];
        let mut frame: Option<Arc<RenderImage>> = None;
        let context = (&mut frame as *mut Option<Arc<RenderImage>>).cast::<c_void>();
        // The fixture owns two padded rows for the duration of this synchronous call.
        unsafe { receive_frame(context, bytes.as_ptr(), 1, 2, 8) };
        let frame = frame.unwrap();
        assert_eq!(
            frame.as_bytes(0),
            Some([3, 2, 1, 255, 6, 5, 4, 255].as_slice())
        );
    }
}

#[cfg(target_os = "macos")]
pub(super) use native::Player;

#[cfg(not(target_os = "macos"))]
pub(super) struct Player;

#[cfg(not(target_os = "macos"))]
impl Player {
    pub(super) fn open(_: &Url, _: bool) -> Option<Self> {
        None
    }
    pub(super) fn play(&self, _: bool) {}
    pub(super) fn mute(&self, _: bool) {}
    pub(super) fn seek(&self, _: f64) {}
    pub(super) fn resume(&self, _: f64) {}
    pub(super) fn poll(&self) -> (Snapshot, Option<Arc<RenderImage>>) {
        (Snapshot::default(), None)
    }
}
