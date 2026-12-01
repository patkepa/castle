use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

use gpui::{
    Context, Div, ObjectFit, Pixels, RenderImage, StyledImage, canvas, div, img, prelude::*, px,
    rgb,
};

use super::{CastleApp, PlayableVideo, VideoKind, poster_fetch::PosterSource};
use crate::{theme::*, ui::icons::icon};

const MAX_CONCURRENT: usize = 3;
const MAX_PENDING: usize = 96;
const MAX_CACHED: usize = 96;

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
    cached: HashMap<PosterSource, Option<Arc<RenderImage>>>,
    order: VecDeque<PosterSource>,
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
        image: Option<Arc<RenderImage>>,
    ) -> Option<Arc<RenderImage>> {
        self.running.remove(&source);
        self.order.push_back(source.clone());
        self.cached.insert(source, image);
        if self.cached.len() > MAX_CACHED
            && let Some(oldest) = self.order.pop_front()
        {
            return self.cached.remove(&oldest).flatten();
        }
        None
    }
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
                img(image.clone())
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            );
        }
        if posters.requested(&source) {
            return frame.child(poster_placeholder());
        }
        let handle = cx.entity().downgrade();
        let route = self.route.clone();
        let request = canvas(
            move |bounds, window, cx| {
                if window.content_mask().bounds.intersects(&bounds) {
                    cx.defer(move |cx| {
                        let _ = handle.update(cx, |this, cx| {
                            if this.route == route {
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
        .size_full();
        frame.child(poster_placeholder()).child(request)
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
                    if let Some(evicted) = this.playlists.posters.finish(source, image) {
                        cx.drop_image(evicted, None);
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
            cx.drop_image(image, None);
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
}
