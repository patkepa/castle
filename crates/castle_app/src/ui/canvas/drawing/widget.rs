//! A card owns its ink. Locations inside a card are relative to its content,
//! so moving a card, scrolling a note or panning a map needs no ink edits.
use super::super::{
    CanvasViewport,
    frame::CARD_BORDER,
    pdf,
    web_preview::{HEADER_HEIGHT, PreviewKey},
};
use super::{Drawing, Mark, OpenCanvas, Rect, Stored};
use crate::ui::ink::Position;
use castle_runtime::{CanvasNode, CanvasNodeKind};
use gpui::{Bounds, Pixels, ScrollHandle, canvas, point, prelude::*, px};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

/// Web Mercator world pixels at tile level 19. Keep a continuous x axis
/// across the dateline, shifting the whole path when the world wraps.
const WORLD: f64 = 256. * (1 << 19) as f64;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(super) enum Anchor {
    #[default]
    Card,
    Block {
        index: usize,
    },
    Map,
    Page {
        key: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Clip {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl From<Rect> for Clip {
    fn from(rect: Rect) -> Self {
        Self {
            left: rect.x as f64,
            top: rect.y as f64,
            right: (rect.x + rect.width) as f64,
            bottom: (rect.y + rect.height) as f64,
        }
    }
}

impl Clip {
    fn contains(self, (x, y): Position) -> bool {
        (self.left..=self.right).contains(&x) && (self.top..=self.bottom).contains(&y)
    }

    pub(super) fn screen(
        self,
        view: CanvasViewport,
        origin: gpui::Point<Pixels>,
    ) -> Bounds<Pixels> {
        let map = |x, y| {
            origin
                + point(
                    px(((x - view.x) * view.zoom) as f32),
                    px(((y - view.y) * view.zoom) as f32),
                )
        };
        Bounds::from_corners(map(self.left, self.top), map(self.right, self.bottom))
    }

    // Only the visible part of a stroke is eligible for erasing.
    pub(super) fn interval(self, a: Position, b: Position) -> Option<(f64, f64)> {
        let (mut lo, mut hi) = (0_f64, 1_f64);
        for (start, delta, min, max) in [
            (a.0, b.0 - a.0, self.left, self.right),
            (a.1, b.1 - a.1, self.top, self.bottom),
        ] {
            if delta == 0. {
                if !(min..=max).contains(&start) {
                    return None;
                }
            } else {
                let t = (min - start) / delta;
                let u = (max - start) / delta;
                lo = lo.max(t.min(u));
                hi = hi.min(t.max(u));
            }
        }
        (lo <= hi).then_some((lo, hi))
    }
}

#[derive(Clone, Copy)]
struct Block {
    bounds: Bounds<Pixels>,
    clip: Bounds<Pixels>,
}

/// The actual laid-out rows also work for virtual lists and footnote jumps.
#[derive(Clone, Default)]
pub(in crate::ui::canvas) struct NoteLayout(Rc<RefCell<BTreeMap<usize, Block>>>);

impl NoteLayout {
    pub(in crate::ui::canvas) fn track<T: Styled + ParentElement>(
        &self,
        row: T,
        index: usize,
    ) -> T {
        let positions = self.0.clone();
        row.relative().child(
            canvas(
                move |bounds, window, _| {
                    let clip = window.content_mask().bounds;
                    positions.borrow_mut().insert(index, Block { bounds, clip });
                },
                |_, (), _, _| (),
            )
            .absolute()
            .inset_0(),
        )
    }
}

impl Drawing {
    pub(in crate::ui::canvas) fn begin_frame(&self) {
        self.notes.borrow_mut().clear();
    }

    pub(in crate::ui::canvas) fn note_layout(&self, node: &CanvasNode) -> Option<NoteLayout> {
        if self.tool.is_none() && !self.widgets.contains_key(&node.id) {
            return None;
        }
        let layout = NoteLayout::default();
        self.notes
            .borrow_mut()
            .insert(node.id.clone(), layout.clone());
        Some(layout)
    }
}

/// A viewport in document coordinates. Only the document identity is stored
/// with the ink, so scrolling never edits the board.
#[derive(Clone)]
pub(in crate::ui::canvas) struct Page {
    pub(in crate::ui::canvas) key: String,
    pub(in crate::ui::canvas) offset: Position,
    pub(in crate::ui::canvas) size: Position,
    header_height: f64,
}

impl Page {
    pub(in crate::ui::canvas) fn new(address: &str, offset: Position, size: Position) -> Self {
        let address = address.split('#').next().unwrap_or(address);
        let key = format!("{:x}", Sha256::digest(address.as_bytes()));
        Self {
            key,
            offset,
            size,
            header_height: HEADER_HEIGHT as f64,
        }
    }

    fn for_node(board: &OpenCanvas, node: &CanvasNode) -> Option<Self> {
        if let Some(reading) = board.pdf_reading(node) {
            let (top, height) = reading.position();
            return Some(Self {
                key: format!("{:x}", Sha256::digest(node.text("file")?.as_bytes())),
                offset: (0., top),
                size: (pdf::PAGE_WIDTH, height),
                header_height: pdf::HEADER,
            });
        }
        let key = PreviewKey::for_card(node)?;
        #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
        if let Some(page) = board.browsers.get(&node.id) {
            let size = super::super::web_preview::page_size(board.rect_for(node));
            return Some(page.drawing_page(size));
        }
        #[cfg(target_os = "macos")]
        if let Some(page) = board.web_previews.drawing_page(&key) {
            return Some(page);
        }
        Some(Self::new(
            &key.url,
            (0., 0.),
            (key.width as f64, key.height as f64),
        ))
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Projection {
    origin: Position,
    scale: Position,
    pub(super) clip: Clip,
}

impl Projection {
    fn restore(self, mark: &Mark) -> Mark {
        mark.mapped(|(x, y)| {
            (
                self.origin.0 + x * self.scale.0,
                self.origin.1 + y * self.scale.1,
            )
        })
    }

    pub(super) fn store(self, mark: &Mark) -> Mark {
        mark.mapped(|(x, y)| {
            (
                ((x - self.origin.0) / self.scale.0 * 100.).round() / 100.,
                ((y - self.origin.1) / self.scale.1 * 100.).round() / 100.,
            )
        })
    }
}

pub(super) struct Widget {
    rect: Rect,
    map: Option<(Position, f64)>,
    page: Option<Page>,
    note: Option<NoteLayout>,
    view: CanvasViewport,
    scroll: ScrollHandle,
}

impl Widget {
    pub(super) fn new(board: &OpenCanvas, node: &CanvasNode) -> Self {
        Self {
            rect: board.rect_for(node),
            map: board.drawing_map(node),
            page: Page::for_node(board, node),
            note: board.drawing.notes.borrow().get(&node.id).cloned(),
            view: board.viewport,
            scroll: board.scroll.clone(),
        }
    }

    fn block(&self, index: usize) -> Option<Projection> {
        let block = *self.note.as_ref()?.0.borrow().get(&index)?;
        let origin = self.scroll.bounds().origin + self.scroll.offset();
        let pos = self.view.world_at(block.bounds.origin - origin);
        let (left, top) = self.view.world_at(block.clip.origin - origin);
        let (right, bottom) = self.view.world_at(block.clip.bottom_right() - origin);
        Some(Projection {
            origin: pos,
            scale: (1., 1.),
            clip: Clip {
                left,
                top,
                right,
                bottom,
            },
        })
    }

    fn projection(&self, anchor: &Anchor, reference_x: Option<f64>) -> Option<Projection> {
        let clip = Clip::from(self.rect);
        let mut frame = Projection {
            origin: (clip.left, clip.top),
            scale: (1., 1.),
            clip,
        };
        match anchor {
            Anchor::Card => {}
            Anchor::Block { index } => return self.block(*index),
            Anchor::Map => {
                let ((x, y), world) = self.map?;
                let wrap = reference_x.map_or(0., |start| (x - start / WORLD).round());
                frame.origin = (
                    (clip.left + clip.right) / 2. + (wrap - x) * world,
                    (clip.top + clip.bottom) / 2. - y * world,
                );
                frame.scale = (world / WORLD, world / WORLD);
            }
            Anchor::Page { key } => {
                let page = self.page.as_ref().filter(|page| page.key == *key)?;
                let clip = Clip {
                    left: clip.left + CARD_BORDER,
                    top: clip.top + CARD_BORDER + page.header_height,
                    right: clip.right - CARD_BORDER,
                    bottom: clip.bottom - CARD_BORDER,
                };
                if clip.right <= clip.left || clip.bottom <= clip.top {
                    return None;
                }
                let sx = (clip.right - clip.left) / page.size.0;
                let sy = (clip.bottom - clip.top) / page.size.1;
                frame = Projection {
                    origin: (
                        clip.left - page.offset.0 * sx,
                        clip.top - page.offset.1 * sy,
                    ),
                    scale: (sx, sy),
                    clip,
                };
            }
        }
        Some(frame)
    }

    pub(super) fn store(&self, mark: &Mark) -> (Anchor, Mark) {
        let (start, end) = mark.endpoints();
        let mut anchor = Anchor::Card;
        if self.map.is_some() {
            anchor = Anchor::Map;
        } else if let Some(page) = &self.page {
            let body = Anchor::Page {
                key: page.key.clone(),
            };
            if self
                .projection(&body, None)
                .is_some_and(|p| p.clip.contains(start) && p.clip.contains(end))
            {
                anchor = body;
            }
        } else if let Some(layout) = &self.note {
            let positions = layout.0.borrow();
            // The underline just below a line belongs to that paragraph too.
            for &index in positions.keys().rev() {
                let Some(p) = self.block(index) else {
                    continue;
                };
                if p.clip.contains(start)
                    && p.origin.1 <= start.1
                    && start.1
                        <= p.origin.1
                            + f64::from(f32::from(positions[&index].bounds.size.height))
                                / self.view.zoom
                            + 6.
                {
                    anchor = Anchor::Block { index };
                    break;
                }
            }
        }
        let saved = self.projection(&anchor, None).unwrap().store(mark);
        (anchor, saved)
    }

    pub(super) fn project(&self, stroke: &Stored) -> Option<(Projection, Rc<Mark>)> {
        let frame = self.projection(&stroke.anchor, Some(stroke.mark.endpoints().0.0))?;
        // Skip distant map and page strokes before mapping their points.
        // Width and arrowheads stay in board units as the content scales.
        let bounds = stroke.bounds;
        let pad = stroke.mark.reach();
        let (x, y) = frame.origin;
        let (sx, sy) = frame.scale;
        if x + (bounds.x + bounds.width) as f64 * sx < frame.clip.left - pad
            || x + bounds.x as f64 * sx > frame.clip.right + pad
            || y + (bounds.y + bounds.height) as f64 * sy < frame.clip.top - pad
            || y + bounds.y as f64 * sy > frame.clip.bottom + pad
        {
            return None;
        }
        // Keep the already tessellated path while drawing the next stroke.
        // Panning the map, moving a card or scrolling a page invalidates it.
        if let Some((previous, mark)) = &*stroke.projected.borrow()
            && *previous == frame
        {
            return Some((frame, mark.clone()));
        }
        let mark = Rc::new(frame.restore(&stroke.mark));
        stroke.projected.replace(Some((frame, mark.clone())));
        Some((frame, mark))
    }
}

impl OpenCanvas {
    /// Match the surface paint order. Groups sit behind every other node.
    pub(in crate::ui::canvas) fn widget_at(&self, at: Position) -> Option<&CanvasNode> {
        self.document
            .data
            .nodes
            .iter()
            .filter(|node| Clip::from(self.rect_for(node)).contains(at))
            .max_by_key(|node| node.kind != CanvasNodeKind::Group)
    }
}

#[cfg(target_os = "macos")]
#[derive(Default)]
pub(in crate::ui::canvas) struct PageInk {
    strokes: Vec<Rc<Stored>>,
    pending: Option<Vec<u8>>,
}

#[cfg(target_os = "macos")]
impl Drawing {
    pub(in crate::ui::canvas) fn has_widget_ink(&self, id: &str) -> bool {
        self.widgets.contains_key(id)
    }
}

#[cfg(target_os = "macos")]
impl PageInk {
    pub(in crate::ui::canvas) fn is_empty(&self) -> bool {
        self.strokes.is_empty() && self.pending.is_none()
    }

    pub(in crate::ui::canvas) fn update(&mut self, drawing: &Drawing, id: &str, page: &Page) {
        let strokes = drawing
            .widgets
            .get(id)
            .into_iter()
            .flatten()
            .filter(|s| matches!(&s.anchor, Anchor::Page { key } if *key == page.key))
            .cloned()
            .collect::<Vec<_>>();
        // Scrolling only moves the overlay. Rebuild paths after an ink edit
        // or navigation to a different document.
        if self.strokes.len() == strokes.len()
            && self
                .strokes
                .iter()
                .zip(&strokes)
                .all(|(a, b)| Rc::ptr_eq(a, b))
        {
            return;
        }
        let paths = strokes
            .iter()
            .map(|stroke| stroke.mark.web_path())
            .collect::<Vec<_>>();
        self.pending = serde_json::to_vec(&paths).ok();
        self.strokes = strokes;
    }

    pub(in crate::ui::canvas) fn take_update(&mut self) -> Option<Vec<u8>> {
        self.pending.take()
    }
}

#[cfg(test)]
mod tests {
    use super::super::Kind;
    use super::*;

    fn widget() -> Widget {
        Widget {
            rect: Rect {
                x: 28,
                y: 114,
                width: 406,
                height: 328,
            },
            map: None,
            page: None,
            note: None,
            view: CanvasViewport {
                x: 0.,
                y: 0.,
                zoom: 1.,
            },
            scroll: ScrollHandle::new(),
        }
    }

    #[test]
    fn page_ink_follows_document_scroll_but_never_another_url_or_the_header() {
        let mut card = widget();
        let size = (400., 300.);
        let url = "https://example.test/article?edition=2";
        card.page = Some(Page::new(url, (30., 740.), size));
        let pen = Mark::new(Kind::Pen, 0, 4., (91., 239.));
        let (anchor, local) = card.store(&pen);
        assert!(matches!(anchor, Anchor::Page { .. }));
        assert_eq!(local.endpoints().0, (90., 840.));
        assert!(!serde_json::to_string(&anchor).unwrap().contains("edition"));
        let stroke = Stored::new(0, local, anchor);
        card.page = Some(Page::new(&format!("{url}#reading"), (50., 800.), size));
        let (frame, shown) = card.project(&stroke).unwrap();
        assert_eq!(shown.endpoints().0, (71., 179.));
        assert!(!frame.clip.contains((71., 130.)));
        card.page = Some(Page::new(url, (50., 800.), (200., 150.)));
        assert_eq!(card.project(&stroke).unwrap().1.endpoints().0, (111., 219.));
        card.page = Some(Page::new("https://example.test/other", (50., 800.), size));
        assert!(card.project(&stroke).is_none());
        let header = Mark::new(Kind::Pen, 0, 3., (125., 130.));
        assert_eq!(card.store(&header).0, Anchor::Card);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_browser_reuses_paths_on_scroll_and_replaces_them_on_navigation() {
        let mut drawing = Drawing::new(&Default::default());
        let mut ink = PageInk::default();
        let size = (400., 300.);
        let mut page = Page::new("https://example.test/one", (0., 700.), size);
        let mut card = widget();
        card.page = Some(page.clone());
        let pen = Mark::new(Kind::Highlighter, 0x55ff66, 12., (91., 239.));
        let (anchor, local) = card.store(&pen);
        let stroke = Stored::new(0, local, anchor);
        drawing.widgets.insert("web".into(), vec![stroke.clone()]);
        ink.update(&drawing, "web", &page);
        let first = ink.take_update().unwrap();
        let paths: serde_json::Value = serde_json::from_slice(&first).unwrap();
        assert_eq!(paths[0]["points"][0], serde_json::json!([60., 800.]));
        assert_eq!(paths[0]["alpha"], 0.4);
        page.offset.1 += 600.;
        ink.update(&drawing, "web", &page);
        assert!(ink.take_update().is_none());
        card.page = Some(page.clone());
        assert!(card.project(&stroke).is_none());
        let other = Page::new("https://example.test/two", (0., 0.), size);
        ink.update(&drawing, "web", &other);
        assert_eq!(ink.take_update().unwrap(), b"[]");
        ink.update(&drawing, "web", &page);
        assert_eq!(ink.take_update().unwrap(), first);
        drawing.widgets.clear();
        ink.update(&drawing, "web", &page);
        assert_eq!(ink.take_update().unwrap(), b"[]");
    }

    #[test]
    fn crossing_the_dateline_moves_the_entire_stroke_without_tearing_it() {
        let mut card = widget();
        card.map = Some(((0.999, 0.5), 4096.));
        let mut pen = Mark::new(Kind::Pen, 0, 4., (224., 280.));
        pen.extend((250., 280.), 1., true);
        let (anchor, saved) = card.store(&pen);
        assert_eq!(anchor, Anchor::Map);
        card.map = Some(((0.001, 0.5), 4096.));
        let stroke = Stored::new(0, saved, anchor);
        let (a, b) = card.project(&stroke).unwrap().1.endpoints();
        assert!((a.0 - (224. - 8.192)).abs() < 0.001);
        assert!((b.0 - a.0 - 26.).abs() < 0.001);
    }
}
