use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

use castle_runtime::{CanvasNode, CanvasNodeKind};
use gpui::{Context, Div, ObjectFit, RenderImage, StyledImage, Task, div, img, prelude::*, rgb};

use super::{CastleApp, cards::canvas_web_url};
use crate::{route::Route, theme::*};

const CONCURRENT_PREVIEWS: usize = 3;
const LIVE_PREVIEWS: usize = 6;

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
    Loading {
        _task: Task<()>,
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

    pub(super) fn render(&self, key: Option<&PreviewKey>, zoom: f64) -> Div {
        let container = div()
            .relative()
            .min_h_0()
            .flex_1()
            .overflow_hidden()
            .border_t(gpui::px(zoom as f32))
            .border_color(rgb(LINE));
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
        if self.route == Route::Canvas && cfg!(all(target_os = "macos", not(test))) {
            let (nodes, _) = active.spatial.borrow_mut().candidates(active);
            let keys = active.visible_web_previews(&nodes).collect::<Vec<_>>();
            active.web_previews.reconcile(keys.into_iter());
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
            .filter(|preview| matches!(preview, Preview::Loading { image: None, .. }))
            .count();
        for _ in running..CONCURRENT_PREVIEWS {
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
            let task = cx.spawn(async move |this, cx| {
                let mut next = platform::open(&request, &background).await;
                loop {
                    let Some((job, image)) = next.take() else {
                        let _ = this.update(cx, |this, cx| {
                            if let Some(active) = &mut this.canvas.active {
                                active
                                    .web_previews
                                    .entries
                                    .insert(request.clone(), Preview::Failed);
                                this.load_canvas_web_previews(cx);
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
                            this.load_canvas_web_previews(cx);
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
