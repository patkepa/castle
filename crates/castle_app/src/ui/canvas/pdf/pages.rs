use super::{PAGE_WIDTH, render::Document};
use castle_runtime::resolve_canvas_media;
use gpui::{App, Context, RenderImage};
use std::{collections::HashMap, ops::Range, path::PathBuf, sync::Arc};

// Measure in document coordinates so resizing the card and zooming the
// board don't change the reading position. Only page metadata scales with
// the number of pages.
const GAP: f64 = 16.;

pub(super) struct Page {
    pub top: f64,
    pub height: f64,
}

#[derive(Default)]
pub(super) struct Layout {
    pub pages: Vec<Page>,
    pub height: f64,
}

impl Layout {
    pub(super) fn new(ratios: impl Iterator<Item = Option<f64>>) -> Self {
        let mut layout = Self::default();
        for ratio in ratios {
            // Reserve a row even for a broken page so later pages remain accessible.
            let height = ratio
                .map(|r| r * PAGE_WIDTH)
                .filter(|height| height.is_finite() && *height > 0.)
                .unwrap_or(PAGE_WIDTH);
            let top = if layout.pages.is_empty() {
                0.
            } else {
                layout.height + GAP
            };
            layout.pages.push(Page { top, height });
            layout.height = top + height;
        }
        layout
    }

    pub fn visible(&self, top: f64, bottom: f64) -> Range<usize> {
        let first = self
            .pages
            .partition_point(|page| page.top + page.height <= top);
        let end = self.pages.partition_point(|page| page.top < bottom);
        first..end
    }

    // At the end, several short pages may share the same (clamped) jump
    // destination. Previous must still take the reader back up the document.
    pub fn navigation(&self, top: f64, limit: f64) -> (usize, Option<f64>, Option<f64>) {
        let current = if top >= limit && limit > 0. {
            self.pages.len() - 1
        } else {
            self.pages
                .partition_point(|page| page.top <= top + GAP)
                .saturating_sub(1)
        };
        let previous = self.pages[..current]
            .iter()
            .rev()
            .find(|page| page.top < top);
        let next = self.pages.get(current + 1).filter(|_| top < limit);
        (
            current + 1,
            previous.map(|p| p.top),
            next.map(|p| p.top.min(limit)),
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct RasterSize {
    pub width: u32,
    pub height: u32,
}

impl RasterSize {
    fn new(width: f64, ratio: f64) -> Self {
        // Round up in small steps to reuse the current image during zoom.
        // Bound both the longest edge and the memory cost of a single page.
        let width = ((width / 128.).ceil() * 128.)
            .min(3072. / ratio.max(1.))
            .min((4_000_000. / ratio).sqrt());
        Self {
            width: width.round().max(1.) as u32,
            height: (width * ratio).round().max(1.) as u32,
        }
    }
}

pub(super) struct Frame {
    size: RasterSize,
    pub image: Option<Arc<RenderImage>>,
}

#[derive(Default)]
pub(super) struct Pages {
    pub layout: Layout,
    pub error: Option<&'static str>,
    pub frames: HashMap<usize, Frame>,
    document: Option<Document>,
}

impl Pages {
    pub fn load(root: PathBuf, path: String, cx: &mut Context<Self>) -> Self {
        let pending = cx.background_executor().spawn(async move {
            let path = resolve_canvas_media(&root, &path).map_err(|_| "PDF unavailable")?;
            Document::open(&path)
        });
        cx.spawn(async move |state, cx| {
            let result = pending.await;
            let _ = state.update(cx, |pages, cx| {
                match result {
                    Ok((document, layout)) => {
                        pages.layout = layout;
                        pages.document = Some(document);
                    }
                    Err(error) => pages.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.on_release(|pages, cx| pages.evict_except(0..0, cx))
            .detach();
        Self::default()
    }

    fn evict_except(&mut self, keep: Range<usize>, cx: &mut App) {
        self.frames.retain(|index, frame| {
            if keep.contains(index) {
                return true;
            }
            if let Some(image) = frame.image.take() {
                cx.drop_image(image, None);
            }
            false
        });
    }

    pub fn request(&mut self, visible: Range<usize>, width: f64, cx: &mut Context<Self>) {
        if visible.is_empty() {
            self.evict_except(0..0, cx);
            return;
        }
        let near = visible.start.saturating_sub(1)..(visible.end + 1).min(self.layout.pages.len());
        self.evict_except(near.clone(), cx);
        if self.document.is_none() {
            return;
        }

        // Fill holes before sharpening a previous zoom level. Warm one page
        // in each direction only after the visible pages are ready.
        let size = |i: usize| RasterSize::new(width, self.layout.pages[i].height / PAGE_WIDTH);
        let Some(index) = visible
            .clone()
            .find(|i| !self.frames.contains_key(i))
            .or_else(|| {
                visible.chain(near).find(|i| {
                    self.frames
                        .get(i)
                        .is_none_or(|frame| frame.size != size(*i))
                })
            })
        else {
            return;
        };
        let size = size(index);
        let mut document = self.document.take().unwrap();
        let pending = cx.background_executor().spawn(async move {
            let image = document.render(index, size).map(Arc::new);
            (document, Frame { size, image })
        });
        cx.spawn(async move |state, cx| {
            let (document, frame) = pending.await;
            let _ = state.update(cx, |pages, cx| {
                pages.document = Some(document);
                if let Some(old) = pages
                    .frames
                    .insert(index, frame)
                    .and_then(|frame| frame.image)
                {
                    cx.drop_image(old, None);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_buttons_skip_destinations_already_in_view_at_the_bottom() {
        let layout = Layout::new(std::iter::repeat_n(Some(0.5), 4));
        let limit = layout.height - 1350.;
        assert_eq!(layout.navigation(0., limit), (1, None, Some(516.)));
        assert_eq!(layout.navigation(516., limit), (2, Some(0.), Some(limit)));
        assert_eq!(layout.navigation(limit, limit), (4, Some(516.), None));
        assert_eq!(layout.navigation(0., 0.), (1, None, None));
    }

    #[test]
    fn locates_visible_pages_in_long_documents_and_limits_raster_size() {
        let layout = Layout::new(std::iter::repeat_n(Some(1.5), 10_000));
        assert_eq!(layout.visible(0., 1500.), 0..1);
        assert_eq!(layout.visible(1499., 1600.), 0..2);
        assert_eq!(layout.visible(1500., 1516.), 1..1);
        assert_eq!(
            layout.visible(layout.height - 100., layout.height),
            9999..10000
        );
        for ratio in [0.01, 1., 1.5, 50.] {
            let frame = RasterSize::new(1_000_000., ratio);
            assert!(frame.width.max(frame.height) <= 3072);
            assert!(frame.width * frame.height < 4_010_000);
        }
    }
}
