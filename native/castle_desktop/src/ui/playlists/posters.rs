use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

use gpui::{
    AnyElement, Context, Div, ObjectFit, Pixels, StyledImage, canvas, div, img, prelude::*, px, rgb,
};

use super::{CastleApp, PlayableVideo, VideoKind, poster_fetch::PosterSource};
use crate::{
    theme::*,
    ui::{
        icons::icon,
        media::{image_decode::DecodedImage, markdown_image::remote_markdown_image},
    },
};

const MAX_CONCURRENT: usize = 3;
const MAX_PENDING: usize = 96;
const MAX_CACHED: usize = 96;
const MAX_CACHED_BYTES: usize = 96 * 1024 * 1024;

impl PosterSource {
    fn for_video(video: &PlayableVideo) -> Option<Self> {
        match &video.kind {
            VideoKind::YouTube(id) => Some(Self::YouTube(id.clone())),
            VideoKind::Embed(_) => Some(Self::Provider(video.url.clone())),
            VideoKind::Direct => None,
        }
    }
}

#[derive(Default)]
pub(super) struct Posters {
    pending: VecDeque<PosterSource>,
    running: HashSet<PosterSource>,
    cached: HashMap<PosterSource, Option<Arc<DecodedImage>>>,
    order: VecDeque<PosterSource>,
    cached_bytes: usize,
}

impl Posters {
    fn requested(&self, source: &PosterSource) -> bool {
        self.cached.contains_key(source)
            || self.running.contains(source)
            || self.pending.contains(source)
    }

    fn enqueue(&mut self, source: PosterSource) {
        if self.pending.len() < MAX_PENDING && !self.requested(&source) {
            self.pending.push_back(source);
        }
    }

    fn next(&mut self) -> Option<PosterSource> {
        if self.running.len() == MAX_CONCURRENT {
            return None;
        }
        let source = self.pending.pop_front()?;
        self.running.insert(source.clone());
        Some(source)
    }

    fn finish(
        &mut self,
        source: PosterSource,
        image: Option<Arc<DecodedImage>>,
    ) -> Vec<Arc<DecodedImage>> {
        self.running.remove(&source);
        self.order.push_back(source.clone());
        self.cached_bytes += image.as_deref().map_or(0, decoded_image_bytes);
        self.cached.insert(source, image);
        let mut evicted = Vec::new();
        while self.cached.len() > MAX_CACHED || self.cached_bytes > MAX_CACHED_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(image) = self.cached.remove(&oldest).flatten() {
                self.cached_bytes -= decoded_image_bytes(&image);
                evicted.push(image);
            }
        }
        evicted
    }
}

fn decoded_image_bytes(image: &DecodedImage) -> usize {
    image.retained_source_bytes()
        + image
            .render_images()
            .iter()
            .flat_map(|image| (0..image.frame_count()).filter_map(|index| image.as_bytes(index)))
            .map(<[u8]>::len)
            .sum::<usize>()
}

impl CastleApp {
    pub(in crate::ui) fn render_playlist_poster(
        &self,
        video: &PlayableVideo,
        width: Option<Pixels>,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let frame = div()
            .relative()
            .h(px(height))
            .overflow_hidden()
            .rounded_sm()
            .bg(rgb(NAV))
            .when_some(width, |frame, width| frame.w(width).flex_none())
            .when(width.is_none(), |frame| frame.w_full());
        let Some(source) = PosterSource::for_video(video) else {
            return frame.child(poster_placeholder());
        };
        let posters = &self.playlists.posters;
        if let Some(Some(image)) = posters.cached.get(&source) {
            return frame.child(
                img(image.source())
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            );
        }
        frame
            .child(poster_placeholder())
            .children(self.request_image(source, cx))
    }

    pub(in crate::ui) fn render_markdown_web_image(
        &self,
        source: &str,
        alt: &str,
        max_height: Option<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let caption = if alt.is_empty() { source } else { alt };
        let source = PosterSource::for_picture(source)?;
        let frame = div().relative().min_w_0().max_w_full();
        if let Some(Some(image)) = self.playlists.posters.cached.get(&source) {
            return Some(frame.child(remote_markdown_image(image.clone(), max_height)));
        }
        Some(
            frame
                .min_h(px(24.))
                .child(div().text_color(rgb(MUTED)).child(caption.to_owned()))
                .children(self.request_image(source, cx)),
        )
    }

    fn request_image(&self, source: PosterSource, cx: &mut Context<Self>) -> Option<AnyElement> {
        let epoch = self.library_state.active_epoch()?;
        if self.playlists.posters.requested(&source) {
            return None;
        }
        let handle = cx.entity().downgrade();
        let route = self.route.clone();
        Some(
            canvas(
                move |bounds, window, cx| {
                    if window.content_mask().bounds.intersects(&bounds) {
                        cx.defer(move |cx| {
                            let _ = handle.update(cx, |this, cx| {
                                if this.route == route
                                    && this.library_state.active_epoch() == Some(epoch)
                                {
                                    this.playlists.posters.enqueue(source);
                                    this.load_playlist_posters(cx);
                                }
                            });
                        });
                    }
                },
                |_, (), _, _| (),
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
        )
    }

    fn load_playlist_posters(&mut self, cx: &mut Context<Self>) {
        let Some(epoch) = self.library_state.active_epoch() else {
            return;
        };
        while let Some(source) = self.playlists.posters.next() {
            let request = source.clone();
            let background = cx.background_executor().clone();
            cx.spawn(async move |this, cx| {
                let image = background
                    .spawn(async move { request.load().ok().flatten() })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.library_state.active_epoch() != Some(epoch) {
                        return;
                    }
                    for evicted in this.playlists.posters.finish(source, image) {
                        for image in evicted.render_images() {
                            cx.drop_image(image.clone(), None);
                        }
                    }
                    this.load_playlist_posters(cx);
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub(in crate::ui) fn clear_playlist_poster_queue(&mut self) {
        self.playlists.posters.pending.clear();
    }

    pub(in crate::ui) fn drop_playlist_posters(&mut self, cx: &mut Context<Self>) {
        let queue = std::mem::take(&mut self.playlists.posters);
        for image in queue.cached.into_values().flatten() {
            for frame in image.render_images() {
                cx.drop_image(frame.clone(), None);
            }
        }
    }
}

fn poster_placeholder() -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(icon("play", 18, MUTED))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_limits_concurrency_and_caches_missing_posters() {
        let mut posters = Posters::default();
        for key in ["a", "a", "b", "c", "d"] {
            posters.enqueue(PosterSource::YouTube(key.into()));
        }
        assert_eq!(posters.pending.len(), 4);
        let first = posters.next().unwrap();
        posters.next().unwrap();
        posters.next().unwrap();
        assert!(posters.next().is_none());
        posters.finish(first.clone(), None);
        posters.enqueue(first.clone());
        assert_eq!(posters.pending.len(), 1);
        assert!(posters.cached.get(&first).is_some_and(Option::is_none));
        assert!(posters.next().is_some());
    }

    #[test]
    fn evicts_old_images_when_the_decoded_byte_budget_is_full() {
        let mut posters = Posters::default();
        let frame = image::Frame::new(image::RgbaImage::new(2048, 2048));
        let image =
            DecodedImage::buffered(Arc::new(gpui::RenderImage::new(vec![frame.clone(), frame])));
        let image_bytes = 2 * image.as_bytes(0).unwrap().len();
        let capacity = MAX_CACHED_BYTES / image_bytes;
        for index in 0..=capacity {
            posters.enqueue(PosterSource::YouTube(index.to_string()));
            let source = posters.next().unwrap();
            let evicted = posters.finish(source, Some(image.clone()));
            assert_eq!(evicted.len(), usize::from(index == capacity));
        }
        assert_eq!(posters.cached_bytes, capacity * image_bytes);
        assert!(!posters.requested(&PosterSource::YouTube("0".into())));
    }
}
