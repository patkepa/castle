use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

use castle_runtime::{CanvasNode, CanvasNodeKind};
use gpui::{Context, Div, ObjectFit, RenderImage, StyledImage, Task, div, img, prelude::*, rgb};

use super::{CastleApp, view::canvas_web_url};
use crate::{route::Route, theme::*};

const CONCURRENT_PREVIEWS: usize = 3;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct PreviewKey {
    url: String,
    width: u32,
    height: u32,
}

impl PreviewKey {
    pub(super) fn for_card(node: &CanvasNode) -> Option<Self> {
        if node.kind != CanvasNodeKind::Link {
            return None;
        }
        let url = canvas_web_url(node.text("url")?)?;
        Some(Self {
            url: url.into(),
            width: node.width.clamp(80, 1000) as u32,
            height: node.height.saturating_sub(52).clamp(60, 800) as u32,
        })
    }
}

enum Preview {
    Queued,
    Loading { _task: Task<()> },
    Ready(Arc<RenderImage>),
    Failed,
}

#[derive(Default)]
pub(super) struct WebPreviews {
    entries: HashMap<PreviewKey, Preview>,
    pending: VecDeque<PreviewKey>,
}

impl WebPreviews {
    fn reconcile(&mut self, keys: impl Iterator<Item = PreviewKey>) {
        let mut wanted = HashSet::new();
        for key in keys {
            if wanted.insert(key.clone()) && !self.entries.contains_key(&key) {
                self.entries.insert(key.clone(), Preview::Queued);
                self.pending.push_back(key);
            }
        }
        self.entries.retain(|key, _| wanted.contains(key));
        self.pending.retain(|key| wanted.contains(key));
    }

    pub(super) fn render(&self, key: Option<&PreviewKey>) -> Div {
        let container = div()
            .relative()
            .min_h_0()
            .flex_1()
            .overflow_hidden()
            .border_t_1()
            .border_color(rgb(LINE));
        let state = match key.and_then(|key| self.entries.get(key)) {
            Some(Preview::Ready(image)) => {
                return container.bg(rgb(0xffffff)).child(
                    img(image.clone())
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .object_fit(ObjectFit::Fill),
                );
            }
            _ if key.is_none() => "Enter a web address to show its preview.",
            _ if !cfg!(target_os = "macos") => "Inline previews are available on macOS.",
            Some(Preview::Failed) => "Preview unavailable. Double-click to open the page.",
            _ => "Loading page preview…",
        };
        container
            .flex()
            .items_center()
            .justify_center()
            .p_2()
            .text_xs()
            .text_color(rgb(MUTED))
            .child(state)
    }
}

impl CastleApp {
    pub(in crate::ui) fn refresh_canvas_web_previews(&mut self, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        if self.route == Route::Canvas && cfg!(target_os = "macos") {
            active.web_previews.reconcile(
                active
                    .document
                    .data
                    .nodes
                    .iter()
                    .filter_map(PreviewKey::for_card),
            );
            self.load_canvas_web_previews(cx);
        } else {
            active.web_previews = WebPreviews::default();
        }
    }

    fn load_canvas_web_previews(&mut self, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let previews = &mut active.web_previews;
        let running = previews
            .entries
            .values()
            .filter(|preview| matches!(preview, Preview::Loading { .. }))
            .count();
        for _ in running..CONCURRENT_PREVIEWS {
            let Some(key) = previews.pending.pop_front() else {
                break;
            };
            let request = key.clone();
            let background = cx.background_executor().clone();
            let task = cx.spawn(async move |this, cx| {
                let image = platform::capture(&request, background).await;
                let _ = this.update(cx, |this, cx| {
                    let Some(active) = &mut this.canvas.active else {
                        return;
                    };
                    if let Some(preview @ Preview::Loading { .. }) =
                        active.web_previews.entries.get_mut(&request)
                    {
                        *preview = image.map_or(Preview::Failed, Preview::Ready);
                    }
                    this.load_canvas_web_previews(cx);
                    cx.notify();
                });
            });
            previews
                .entries
                .insert(key, Preview::Loading { _task: task });
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::{
        ffi::{CString, c_char, c_void},
        slice,
        sync::Arc,
    };

    use futures_channel::oneshot;
    use gpui::{BackgroundExecutor, RenderImage};

    use super::PreviewKey;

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
        fn castle_canvas_web_preview_stop(job: *mut c_void);
    }

    struct Job(*mut c_void);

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

    pub(super) async fn capture(
        key: &PreviewKey,
        background: BackgroundExecutor,
    ) -> Option<Arc<RenderImage>> {
        let url = CString::new(key.url.as_str()).ok()?;
        let (sender, receiver) = oneshot::channel::<Option<Vec<u8>>>();
        let context = Box::into_raw(Box::new(sender)).cast::<c_void>();
        // Objective-C reads the URL synchronously and retains its own request.
        let job = Job(unsafe {
            castle_canvas_web_preview_start(url.as_ptr(), key.width, key.height, context, complete)
        });
        let result = receiver.await;
        drop(job);
        let png = result.ok()??;
        background
            .spawn(async move {
                let mut pixels = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
                    .ok()?
                    .into_rgba8();
                for pixel in pixels.chunks_exact_mut(4) {
                    pixel.swap(0, 2);
                }
                Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
            })
            .await
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::PreviewKey;
    use gpui::{BackgroundExecutor, RenderImage};
    use std::sync::Arc;

    pub(super) async fn capture(_: &PreviewKey, _: BackgroundExecutor) -> Option<Arc<RenderImage>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(host: &str) -> PreviewKey {
        PreviewKey {
            url: format!("https://{host}/"),
            width: 250,
            height: 150,
        }
    }

    #[test]
    fn previews_dedupe_and_drop_removed_cards() {
        let first = key("example.com");
        let retired = key("example.net");
        let next = key("example.org");
        let mut previews = WebPreviews::default();
        previews.reconcile([first.clone(), retired.clone(), first.clone()].into_iter());
        assert_eq!(previews.pending.len(), 2);
        previews.pending.pop_front();
        previews.entries.insert(first.clone(), Preview::Failed);

        previews.reconcile([next.clone(), first.clone()].into_iter());
        assert_eq!(previews.pending, [next]);
        assert!(!previews.entries.contains_key(&retired));
        assert!(matches!(
            previews.entries.get(&first),
            Some(Preview::Failed)
        ));
    }
}
