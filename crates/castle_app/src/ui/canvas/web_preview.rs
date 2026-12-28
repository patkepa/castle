use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

use castle_runtime::{CanvasNode, CanvasNodeKind};
use gpui::{Context, Div, ObjectFit, RenderImage, StyledImage, Task, div, img, prelude::*, rgb};

use super::{CastleApp, cards::canvas_web_url};
use crate::{route::Route, theme::*};

pub(super) const HEADER_HEIGHT: i64 = 22;

// The web document lives in board coordinates. Only resizing the card
// changes this viewport, independent of screen rounding, clipping or zoom.
pub(super) fn page_size(rect: super::geometry::Rect) -> gpui::Size<gpui::Pixels> {
    let edges = 2 * super::frame::CARD_BORDER as i64;
    let inside = |length: i64| gpui::px(length.clamp(1, 16384) as f32);
    gpui::size(
        inside(rect.width.saturating_sub(edges)),
        inside(rect.height.saturating_sub(HEADER_HEIGHT + edges)),
    )
}

const CONCURRENT_PREVIEWS: usize = 3;
const LIVE_PREVIEWS: usize = 6;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct PreviewKey {
    pub(super) url: String,
    pub(super) width: u32,
    pub(super) height: u32,
}

impl PreviewKey {
    pub(super) fn for_card(node: &CanvasNode) -> Option<Self> {
        if node.kind != CanvasNodeKind::Link {
            return None;
        }
        let url = canvas_web_url(node.text("url")?)?;
        let size = page_size(node.into());
        Some(Self {
            url: url.into(),
            width: f32::from(size.width).clamp(80., 1000.) as u32,
            height: f32::from(size.height).clamp(60., 800.) as u32,
        })
    }
}

enum Preview {
    Queued,
    Loading {
        _task: Task<()>,
        #[cfg(target_os = "macos")]
        page: Option<std::rc::Rc<super::browser::Browser>>,
        image: Option<Arc<RenderImage>>,
    },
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

    // A live preview may already have followed a redirect or jumped to a
    // fragment. Use that document's coordinates when drawing on its still.
    #[cfg(target_os = "macos")]
    pub(super) fn drawing_page(&self, key: &PreviewKey) -> Option<super::drawing::Page> {
        let Preview::Loading {
            page: Some(page),
            image: Some(_),
            ..
        } = self.entries.get(key)?
        else {
            return None;
        };
        Some(page.drawing_page(gpui::size(
            gpui::px(key.width as f32),
            gpui::px(key.height as f32),
        )))
    }

    // Transfer ownership even before the first snapshot. Removing the task
    // cancels future captures; duplicates get a separate private page.
    #[cfg(target_os = "macos")]
    pub(super) fn take_browser(
        &mut self,
        key: &PreviewKey,
    ) -> Option<std::rc::Rc<super::browser::Browser>> {
        let Preview::Loading { page, .. } = self.entries.get_mut(key)? else {
            return None;
        };
        let page = page.take()?;
        self.entries.remove(key);
        Some(page)
    }

    pub(super) fn available_slots(&self) -> usize {
        if self.pending.is_empty() {
            return 0;
        }
        let running = self
            .entries
            .values()
            .filter(|preview| matches!(preview, Preview::Loading { image: None, .. }))
            .take(CONCURRENT_PREVIEWS)
            .count();
        (CONCURRENT_PREVIEWS - running).min(self.pending.len())
    }

    pub(super) fn render(&self, key: Option<&PreviewKey>, zoom: f64) -> Div {
        let container = div().relative().min_h_0().flex_1().overflow_hidden();
        let state = match key.and_then(|key| self.entries.get(key)) {
            Some(
                Preview::Ready(image)
                | Preview::Loading {
                    image: Some(image), ..
                },
            ) => {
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
            .p(gpui::px((8. * zoom) as f32))
            .text_size(super::viewport::zoomed_font_size(10., zoom))
            .line_height(gpui::px((14.5 * zoom) as f32))
            .text_color(rgb(MUTED))
            .child(super::CanvasText::new(state, zoom))
    }
}

impl super::OpenCanvas {
    fn visible_web_previews<'a>(
        &'a self,
        nodes: &'a [usize],
    ) -> impl Iterator<Item = PreviewKey> + 'a {
        nodes
            .iter()
            .map(|&i| &self.document.data.nodes[i])
            .filter(|node| {
                #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
                if self.browsers.contains_key(&node.id) {
                    return false;
                }
                node.kind == CanvasNodeKind::Link && self.visible_rect(self.rect_for(node))
            })
            .filter_map(PreviewKey::for_card)
    }

    pub(super) fn previews_changed(&self, nodes: &[usize]) -> bool {
        if !cfg!(all(target_os = "macos", not(test))) {
            return false;
        }
        let keys: HashSet<_> = self.visible_web_previews(nodes).collect();
        keys.len() != self.web_previews.entries.len()
            || keys
                .iter()
                .any(|k| !self.web_previews.entries.contains_key(k))
    }
}
impl CastleApp {
    pub(in crate::ui) fn refresh_canvas_web_previews(&mut self, cx: &mut Context<Self>) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
        active.browsers.retain(|id, page| {
            self.route == Route::Canvas
                && active.document.data.nodes.iter().any(|node| {
                    node.id == *id
                        && node.kind == CanvasNodeKind::Link
                        && node
                            .text("url")
                            .and_then(canvas_web_url)
                            .is_some_and(|url| url.as_str() == page.source)
                })
        });
        if self.route == Route::Canvas && cfg!(all(target_os = "macos", not(test))) {
            let (nodes, _) = active.spatial.borrow_mut().candidates(active);
            let keys = active.visible_web_previews(&nodes).collect::<Vec<_>>();
            active.web_previews.reconcile(keys.into_iter());
            if active.web_previews.available_slots() > 0 {
                cx.notify();
            }
        } else {
            active.web_previews = WebPreviews::default();
        }
    }

    pub(super) fn load_canvas_web_previews(
        &mut self,
        _window: &gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active) = &mut self.canvas.active else {
            return;
        };
        let previews = &mut active.web_previews;
        for _ in 0..previews.available_slots() {
            let Some(key) = previews.pending.pop_front() else {
                break;
            };
            let request = key.clone();
            let background = cx.background_executor().clone();
            let live = previews
                .entries
                .values()
                .filter(|p| matches!(p, Preview::Loading { .. }))
                .count()
                < LIVE_PREVIEWS;
            #[cfg(target_os = "macos")]
            let page = if live {
                super::browser::Browser::open(&key, _window, cx)
                    .ok()
                    .map(std::rc::Rc::new)
            } else {
                None
            };
            #[cfg(target_os = "macos")]
            let capture_page = page.clone();
            let task = cx.spawn(async move |this, cx| {
                #[cfg(target_os = "macos")]
                let mut next = match capture_page {
                    Some(page) => platform::capture(&page, &background).await,
                    None => platform::open(&request, &background).await,
                };
                #[cfg(not(target_os = "macos"))]
                let mut next = platform::open(&request, &background).await;
                loop {
                    let Some((job, image)) = next.take() else {
                        let _ = this.update(cx, |this, cx| {
                            if let Some(active) = &mut this.canvas.active {
                                let previews = &mut active.web_previews;
                                if let Some(state @ Preview::Loading { .. }) =
                                    previews.entries.get_mut(&request)
                                {
                                    *state = Preview::Failed;
                                }
                                cx.notify();
                            }
                        });
                        break;
                    };
                    let keep = this
                        .update(cx, |this, cx| {
                            let Some(active) = &mut this.canvas.active else {
                                return false;
                            };
                            let Some(state @ Preview::Loading { .. }) =
                                active.web_previews.entries.get_mut(&request)
                            else {
                                return false;
                            };
                            if live {
                                if let Preview::Loading { image: frame, .. } = state {
                                    *frame = Some(image);
                                }
                            } else {
                                *state = Preview::Ready(image);
                            }
                            cx.notify();
                            live
                        })
                        .unwrap_or(false);
                    if !keep {
                        break;
                    }
                    background.timer(std::time::Duration::from_secs(1)).await;
                    next = job.frame(&background).await.map(|frame| (job, frame));
                }
            });
            previews.entries.insert(
                key,
                Preview::Loading {
                    _task: task,
                    #[cfg(target_os = "macos")]
                    page,
                    image: None,
                },
            );
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::PreviewKey;
    use crate::ui::media::web_snapshot::{Job, open_url};
    use gpui::{BackgroundExecutor, RenderImage};
    use std::sync::Arc;

    pub(super) async fn capture(
        page: &super::super::browser::Browser,
        background: &BackgroundExecutor,
    ) -> Option<(Job, Arc<RenderImage>)> {
        // Snapshot after the main response commits, without waiting for all
        // third-party resources. The view can be promoted during this wait.
        let start = std::time::Instant::now();
        while !page.committed.get() {
            if start.elapsed() >= std::time::Duration::from_secs(15) {
                return None;
            }
            background
                .timer(std::time::Duration::from_millis(100))
                .await;
        }
        background
            .timer(std::time::Duration::from_millis(200))
            .await;
        let job = Job::browser(&page.view)?;
        let image = job.frame(background).await?;
        Some((job, image))
    }

    pub(super) async fn open(
        key: &PreviewKey,
        background: &BackgroundExecutor,
    ) -> Option<(Job, Arc<RenderImage>)> {
        open_url(&key.url, key.width, key.height, background).await
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::PreviewKey;
    use gpui::{BackgroundExecutor, RenderImage};
    use std::sync::Arc;

    pub(super) struct Job;
    impl Job {
        pub(super) async fn frame(&self, _: &BackgroundExecutor) -> Option<Arc<RenderImage>> {
            None
        }
    }
    pub(super) async fn open(
        _: &PreviewKey,
        _: &BackgroundExecutor,
    ) -> Option<(Job, Arc<RenderImage>)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_layout_tracks_card_resize_but_not_board_position() {
        let mut rect = super::super::geometry::Rect {
            x: 30,
            y: 60,
            width: 840,
            height: 560,
        };
        let size = page_size(rect);
        assert_eq!(size, gpui::size(gpui::px(834.), gpui::px(532.)));
        rect.x = -1500;
        rect.y = 730;
        assert_eq!(page_size(rect), size);
        rect.width += 40;
        assert_eq!(page_size(rect).width, size.width + gpui::px(40.));
        assert_eq!(page_size(rect).height, size.height);
    }

    fn key(host: &str) -> PreviewKey {
        PreviewKey {
            url: format!("https://{host}/"),
            width: 250,
            height: 150,
        }
    }

    #[test]
    fn claiming_an_inflight_preview_frees_a_slot_and_requeues_only_visible_duplicates() {
        let keys = (0..5)
            .map(|i| key(&format!("{i}.example.com")))
            .collect::<Vec<_>>();
        let mut previews = WebPreviews::default();
        previews.reconcile(keys.iter().cloned());
        assert_eq!(previews.available_slots(), CONCURRENT_PREVIEWS);
        for _ in 0..CONCURRENT_PREVIEWS {
            let key = previews.pending.pop_front().unwrap();
            previews.entries.insert(
                key,
                Preview::Loading {
                    _task: Task::ready(()),
                    image: None,
                    #[cfg(target_os = "macos")]
                    page: None,
                },
            );
        }
        assert_eq!(previews.available_slots(), 0);
        previews.entries.remove(&keys[0]);
        previews.reconcile(keys[1..].iter().cloned());
        assert_eq!(previews.available_slots(), 1);
        assert!(!previews.pending.contains(&keys[0]));
        previews.reconcile(keys.iter().cloned());
        assert_eq!(previews.pending.back(), Some(&keys[0]));
        assert_eq!(previews.available_slots(), 1);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn queued_or_static_previews_are_not_claimed_as_browsers() {
        let key = key("example.com");
        let mut previews = WebPreviews::default();
        previews.reconcile([key.clone()].into_iter());
        assert!(previews.take_browser(&key).is_none());
        assert_eq!(previews.pending.front(), Some(&key));
        assert!(matches!(previews.entries.get(&key), Some(Preview::Queued)));
        previews.entries.insert(key.clone(), Preview::Failed);
        assert!(previews.take_browser(&key).is_none());
        assert!(matches!(previews.entries.get(&key), Some(Preview::Failed)));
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
