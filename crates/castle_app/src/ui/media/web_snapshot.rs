use std::{
    ffi::{CString, c_char, c_void},
    slice,
    sync::Arc,
};

use futures_channel::oneshot;
use gpui::{BackgroundExecutor, RenderImage};

type Completion = oneshot::Sender<Option<Vec<u8>>>;
type Callback = unsafe extern "C" fn(*mut c_void, *const u8, usize);

unsafe extern "C" {
    fn castle_canvas_web_preview_start(
        url: *const c_char,
        width: u32,
        height: u32,
        context: *mut c_void,
        callback: Callback,
    ) -> *mut c_void;
    fn castle_canvas_web_preview_borrow(view: *mut c_void) -> *mut c_void;
    fn castle_canvas_web_preview_frame(job: *mut c_void, context: *mut c_void, callback: Callback);
    fn castle_svg_image_preview_start(
        bytes: *const u8,
        length: usize,
        width: u32,
        height: u32,
        context: *mut c_void,
        callback: Callback,
    ) -> *mut c_void;
    fn castle_canvas_web_preview_stop(job: *mut c_void);
}

pub(in crate::ui) struct Job(*mut c_void);

impl Drop for Job {
    fn drop(&mut self) {
        // Foreground tasks are polled and dropped on the AppKit thread.
        unsafe { castle_canvas_web_preview_stop(self.0) };
    }
}

unsafe extern "C" fn complete(context: *mut c_void, bytes: *const u8, len: usize) {
    // The bridge calls back once even when cancelled. It owns this box until then.
    let sender = unsafe { Box::from_raw(context.cast::<Completion>()) };
    let png = if bytes.is_null() || len == 0 {
        None
    } else {
        // NSData owns the buffer until this callback returns.
        Some(unsafe { slice::from_raw_parts(bytes, len) }.to_vec())
    };
    let _ = sender.send(png);
}

#[cfg(test)]
#[test]
fn native_bridge_rejects_local_file_urls_before_loading() {
    let (sender, mut receiver) = oneshot::channel::<Option<Vec<u8>>>();
    let context = Box::into_raw(Box::new(sender)).cast::<c_void>();
    // Rejection occurs before constructing an AppKit view, so this test can run off the UI thread.
    let job = Job(unsafe {
        castle_canvas_web_preview_start(
            c"file:///private/notes.md".as_ptr(),
            240,
            160,
            context,
            complete,
        )
    });
    assert!(job.0.is_null());
    assert_eq!(receiver.try_recv().unwrap(), Some(None));
}

pub(in crate::ui) async fn open_url(
    url: &str,
    width: u32,
    height: u32,
    background: &BackgroundExecutor,
) -> Option<(Job, Arc<RenderImage>)> {
    let url = CString::new(url).ok()?;
    let (sender, receiver) = oneshot::channel::<Option<Vec<u8>>>();
    let context = Box::into_raw(Box::new(sender)).cast::<c_void>();
    // Objective-C reads the URL synchronously and retains its own request.
    let job = Job(unsafe {
        castle_canvas_web_preview_start(url.as_ptr(), width, height, context, complete)
    });
    let image = decode(receiver, background).await?;
    Some((job, image))
}

pub(super) async fn open_svg(
    bytes: &[u8],
    width: u32,
    height: u32,
    background: &BackgroundExecutor,
) -> Option<(Job, Arc<RenderImage>)> {
    let (sender, receiver) = oneshot::channel::<Option<Vec<u8>>>();
    let context = Box::into_raw(Box::new(sender)).cast::<c_void>();
    // The bridge copies the SVG bytes before returning.
    let job = Job(unsafe {
        castle_svg_image_preview_start(
            bytes.as_ptr(),
            bytes.len(),
            width,
            height,
            context,
            complete,
        )
    });
    let image = decode(receiver, background).await?;
    Some((job, image))
}

impl Job {
    pub(in crate::ui) fn browser(view: &wry::WebView) -> Option<Self> {
        use wry::WebViewExtMacOS;
        let native = view.webview();
        // The capture job retains the WKWebView but never replaces its Wry
        // delegates or stops navigation when the card becomes interactive.
        let job = unsafe { castle_canvas_web_preview_borrow(&*native as *const _ as *mut c_void) };
        (!job.is_null()).then_some(Self(job))
    }

    pub(in crate::ui) async fn frame(
        &self,
        background: &BackgroundExecutor,
    ) -> Option<Arc<RenderImage>> {
        let (sender, receiver) = oneshot::channel::<Option<Vec<u8>>>();
        let context = Box::into_raw(Box::new(sender)).cast::<c_void>();
        unsafe { castle_canvas_web_preview_frame(self.0, context, complete) };
        decode(receiver, background).await
    }
}

async fn decode(
    receiver: oneshot::Receiver<Option<Vec<u8>>>,
    background: &BackgroundExecutor,
) -> Option<Arc<RenderImage>> {
    let png = receiver.await.ok()??;
    background
        .spawn(async move {
            let mut pixels = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
                .ok()?
                .into_rgba8();
            crate::ui::media::image_decode::convert_to_bgra(&mut pixels);
            Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
        })
        .await
}
