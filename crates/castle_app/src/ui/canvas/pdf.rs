//! A continuous, fit-to-width PDF reader. Page images live only while the
//! card is on screen. The board keeps a separate reading position per card.
mod pages;
#[cfg(target_vendor = "apple")]
mod render;

use super::{CanvasText, CastleApp, OpenCanvas, frame::CARD_BORDER, view::control};
use crate::{theme::*, ui::icons::icon};
use castle_runtime::{AppSnapshot, CanvasNode, CanvasNodeKind};
use gpui::{
    Bounds, Context, Div, MouseButton, ObjectFit, Pixels, Point, ScrollEvent, SharedString, Size,
    StyledImage, Window, div, img, point, prelude::*, px, rgb, rgba, size,
};
use gpui_kit::base::{Scrollbar, ScrollbarHandle, ScrollbarMode};
use pages::{Layout, Pages, RasterSize};
use std::{cell::Cell, path::Path, rc::Rc};

pub(super) const HEADER: f64 = 26.;
pub(super) const PAGE_WIDTH: f64 = 1000.;

#[cfg(not(target_vendor = "apple"))]
mod render {
    pub(super) struct Document;
    impl Document {
        pub(super) fn open(_: &std::path::Path) -> Result<(Self, super::Layout), &'static str> {
            Err("Double-click to open PDF")
        }

        pub(super) fn render(
            &mut self,
            _: usize,
            _: super::RasterSize,
        ) -> Option<gpui::RenderImage> {
            None
        }
    }
}

#[derive(Clone)]
pub(super) struct Reading {
    file: SharedString,
    top: Rc<Cell<f64>>,
    bounds: Bounds<Pixels>,
    scale: f64,
    height: f64,
    limit: f64,
}

impl Reading {
    fn new(board: &OpenCanvas, node: &CanvasNode, file: &str, total: f64) -> Self {
        let rect = board.rect_for(node);
        let zoom = board.viewport.zoom;
        let width = (rect.width as f64 - 2. * CARD_BORDER).max(1.);
        let height = (rect.height as f64 - 2. * CARD_BORDER - HEADER).max(1.);
        let origin = board.scroll.bounds().origin
            + board.viewport.position(rect.x, rect.y)
            + point(
                px((CARD_BORDER * zoom) as f32),
                px(((CARD_BORDER + HEADER) * zoom) as f32),
            );
        let bounds = Bounds::new(
            origin,
            size(px((width * zoom) as f32), px((height * zoom) as f32)),
        );
        let height = height / width * PAGE_WIDTH;
        let limit = (total - height).max(0.);
        let top = board
            .pdf_reading(node)
            .map(|reading| reading.top)
            .unwrap_or_default();
        top.set(top.get().min(limit));
        let reading = Self {
            file: file.to_owned().into(),
            top,
            bounds,
            scale: width * zoom / PAGE_WIDTH,
            height,
            limit,
        };
        board
            .pdfs
            .borrow_mut()
            .insert(node.id.clone(), reading.clone());
        reading
    }

    fn go_to(&self, top: f64) {
        self.top.set(top.clamp(0., self.limit));
    }

    fn pixels(&self, value: f64) -> Pixels {
        px((value * self.scale) as f32)
    }

    pub(super) fn position(&self) -> (f64, f64) {
        (self.top.get(), self.height)
    }
}

impl ScrollbarHandle for Reading {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    fn offset(&self) -> Point<Pixels> {
        point(px(0.), self.pixels(-self.top.get()))
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.go_to(-f64::from(f32::from(offset.y)) / self.scale);
    }

    fn content_size(&self) -> Size<Pixels> {
        size(
            self.bounds.size.width,
            self.pixels(self.height + self.limit),
        )
    }
}

impl OpenCanvas {
    pub(super) fn pdf_reading(&self, node: &CanvasNode) -> Option<Reading> {
        if node.kind != CanvasNodeKind::File {
            return None;
        }
        let file = node.text("file")?;
        self.pdfs
            .borrow()
            .get(&node.id)
            .filter(|reading| reading.file == file)
            .cloned()
    }

    pub(super) fn pdf_at(&self, pointer: Point<Pixels>, option: bool) -> Option<Reading> {
        if self.pdfs.borrow().is_empty()
            || self.space_pan
            || self.tool.is_some()
            || !self.connection.idle()
            || self.drag.is_some()
            || self.gesture.is_some()
            || !option && (self.selected.len() != 1 || self.drawing.tool.is_some())
        {
            return None;
        }
        let node = self.widget_at(self.canvas_world_point(Some(pointer)))?;
        if !option && !self.selected.contains(&node.id) {
            return None;
        }
        self.pdf_reading(node)
            .filter(|reading| reading.bounds.contains(&pointer))
    }

    pub(super) fn scroll_pdf(&self, event: &ScrollEvent) -> bool {
        let Some(reading) = self.pdf_at(event.position, event.modifiers.alt) else {
            return false;
        };
        let delta = event.delta.pixel_delta(px(32.)).y;
        reading.go_to(reading.top.get() - f64::from(f32::from(delta)) / reading.scale);
        // Keep momentum at the ends of the document from zooming the board.
        true
    }

    pub(super) fn pdf_key(&self, key: &str) -> bool {
        if self.tool.is_some()
            || self.drag.is_some()
            || self.gesture.is_some()
            || !self.connection.idle()
            || self.drawing.tool.is_some()
        {
            return false;
        }
        let Some(reading) = self.selected_node().and_then(|node| self.pdf_reading(node)) else {
            return false;
        };
        let step = reading.height * 0.9;
        reading.go_to(match key {
            "home" => 0.,
            "end" => reading.limit,
            "pageup" => reading.top.get() - step,
            "pagedown" => reading.top.get() + step,
            _ => return false,
        });
        true
    }
}

pub(super) fn card(
    library: &AppSnapshot,
    board: &OpenCanvas,
    node: &CanvasNode,
    path: &str,
    window: &mut Window,
    cx: &mut Context<CastleApp>,
) -> Div {
    let zoom = board.viewport.zoom;
    let scale = |units: f64| px((units * zoom) as f32);
    let root = library.library_root();
    let key = SharedString::from(format!("pdf-{}-{}-{path}", root.display(), node.id));
    let state = window.use_keyed_state(key, cx, |_, cx| {
        Pages::load(root.to_owned(), path.to_owned(), cx)
    });
    let container = div()
        .size_full()
        .flex()
        .flex_col()
        .bg(rgb(HOVER))
        .text_size(scale(11.))
        .line_height(scale(15.))
        .text_color(rgb(TEXT_SECONDARY));
    let pages = state.read(cx);
    if pages.layout.pages.is_empty() {
        return container
            .items_center()
            .justify_center()
            .debug_selector(|| "canvas-pdf-status".into())
            .child(
                div()
                    .max_w_full()
                    .truncate()
                    .child(CanvasText::new(title(path), zoom)),
            )
            .child(
                div()
                    .text_color(rgb(MUTED))
                    .child(CanvasText::new(pages.error.unwrap_or("Loading PDF…"), zoom)),
            );
    }
    let reading = Reading::new(board, node, path, pages.layout.height);
    let (top, height) = reading.position();
    // A very tall card can extend far beyond the board's viewport.
    let room = board.scroll.bounds();
    let at = |y: Pixels| {
        top + (f64::from(f32::from(y - reading.bounds.top())) / reading.scale).clamp(0., height)
    };
    let visible = pages.layout.visible(at(room.top()), at(room.bottom()));
    let width = f64::from(f32::from(reading.bounds.size.width) * window.scale_factor());
    state.update(cx, |pages, cx| pages.request(visible.clone(), width, cx));
    let pages = state.read(cx);
    let interactive = board.tool.is_none()
        && board.connection.idle()
        && !board.space_pan
        && board.drawing.tool.is_none();
    let header = header(&reading, &pages.layout, zoom, interactive, cx);
    let body = div()
        .debug_selector(|| "canvas-pdf-body".into())
        .relative()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .children(visible.map(|index| {
            let page = &pages.layout.pages[index];
            let paper = div()
                .debug_selector(move || format!("canvas-pdf-page-{index}"))
                .absolute()
                .top(reading.pixels(page.top - top))
                .left_0()
                .w_full()
                .h(reading.pixels(page.height))
                .bg(rgb(0xffffff));
            match pages.frames.get(&index) {
                Some(frame) => match &frame.image {
                    Some(image) => paper.child(
                        img(image.clone())
                            .debug_selector(move || format!("canvas-pdf-image-{index}"))
                            .size_full()
                            .object_fit(ObjectFit::Fill),
                    ),
                    None => paper
                        .text_color(rgb(MUTED))
                        .child(CanvasText::new("Page unavailable", zoom)),
                },
                None => paper.bg(rgb(0xe4e4e4)),
            }
        }))
        .when(
            interactive && board.selected.contains(&node.id) && reading.limit > 0.,
            |body| {
                body.child(
                    Scrollbar::vertical(&reading)
                        .viewport_from_layout()
                        .mode(ScrollbarMode::Always)
                        .styles(|s| {
                            s.track(|s| s.bg(rgba(0x0000000c).into()))
                                .thumb(|s| s.bg(rgba(0x25252588)))
                                .thumb_hover(|s| s.bg(rgba(0x000000aa)))
                                .thumb_active(|s| s.bg(rgba(0x000000cc)))
                        }),
                )
            },
        );
    container.child(header).child(body)
}

fn title(path: &str) -> String {
    let stem = Path::new(path)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("PDF");
    stem.split_once('_')
        .filter(|(prefix, _)| prefix.len() == 24)
        .map_or(stem, |(_, name)| name)
        .replace('_', " ")
}

fn header(
    reading: &Reading,
    layout: &Layout,
    zoom: f64,
    interactive: bool,
    cx: &Context<CastleApp>,
) -> Div {
    let scale = |units: f64| px((units * zoom) as f32);
    let count = layout.pages.len();
    let (number, previous, next) = layout.navigation(reading.top.get(), reading.limit);
    let mut bar = div()
        .flex_none()
        .flex()
        .items_center()
        .h(scale(HEADER))
        .pl(scale(7.))
        .pr(scale(3.))
        .gap(scale(4.))
        .overflow_hidden()
        .child(icon("document", 16, MUTED).size(scale(13.)))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .child(CanvasText::new(title(&reading.file), zoom)),
        )
        .child(
            div()
                .flex_none()
                .text_color(rgb(MUTED))
                .child(CanvasText::new(format!("{number} of {count}"), zoom)),
        );
    if count > 1 && interactive && reading.limit > 0. {
        for (id, label, glyph, target) in [
            ("pdf-previous", "Previous page", "chevron-left", previous),
            ("pdf-next", "Next page", "chevron-right", next),
        ] {
            let reading = reading.clone();
            bar = bar.child(
                control(id, label, false, f32::from(scale(22.)))
                    .debug_selector(move || id.into())
                    .child(icon(glyph, 16, TEXT_SECONDARY).size(scale(13.)))
                    .when(target.is_none(), |button| {
                        button.opacity(0.3).cursor_default()
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(target) = target {
                            reading.go_to(target);
                            cx.notify();
                        }
                    })),
            );
        }
    }
    bar
}

#[cfg(all(test, target_vendor = "apple"))]
mod tests;
