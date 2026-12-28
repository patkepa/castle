//! GPUI snaps each measured height, border and inset to device pixels. Lay out
//! the rows in board units to keep those rounding errors from accumulating.
use crate::ui::brick::Inks;
use gpui::{
    AnyElement, App, AvailableSpace, Div, IntoElement, Pixels, RenderOnce, Window, div, prelude::*,
    px, rgb, size,
};
use std::{cell::OnceCell, rc::Rc};

pub(super) type Height = Rc<OnceCell<Pixels>>;

// Text on a card, in board units. The editor that opens on a card uses the
// same sizes, so its text stays in place.
pub(in crate::ui) const CARD_TEXT: f32 = 13.;
pub(in crate::ui) const CARD_LINE: f32 = 19.;
/// Between a card's text and the edge of what lies in its stone.
pub(in crate::ui) const CARD_SIDES: f32 = 13.;
pub(in crate::ui) const CARD_TOP: f32 = 11.;

pub(in crate::ui) fn card_heading(level: usize) -> f32 {
    match level {
        1 => 17.,
        2 => 15.,
        _ => 13.5,
    }
}

#[derive(Clone, Copy)]
pub(super) struct MarkdownLayout<'a> {
    pub(super) zoom: f64,
    pub(super) width: Pixels,
    pub(super) measuring: bool,
    pub(super) inks: Inks,
    pub(super) text: &'a gpui::WindowTextSystem,
    pub(super) heights: Option<&'a super::markdown::BlockHeights>,
}

impl MarkdownLayout<'_> {
    pub(super) fn inset(self, inset: Pixels) -> Self {
        Self {
            width: (self.width - inset).max(px(0.)),
            ..self
        }
    }
}

pub(super) struct Cell {
    pub(super) left: Pixels,
    pub(super) width: Pixels,
    measure: Measurement,
    pub(super) plain: Option<(String, gpui::TextAlign)>,
    content: AnyElement,
}

enum Measurement {
    Nested,
    Cached(Pixels),
    Measure(AnyElement, Option<Height>),
}

impl Cell {
    pub(super) fn measuring(&self) -> bool {
        matches!(self.measure, Measurement::Nested)
    }

    pub(super) fn plain(mut self, text: Option<&str>, align: gpui::TextAlign) -> Self {
        self.plain = text.map(|text| (text.to_owned(), align));
        self
    }

    pub(super) fn new<'a>(
        layout: MarkdownLayout<'a>,
        left: Pixels,
        height: Option<&Height>,
        mut render: impl FnMut(MarkdownLayout<'a>) -> Div,
    ) -> Self {
        let mut build = |layout: MarkdownLayout<'a>| {
            div()
                .w(layout.width * layout.zoom as f32)
                .text_size(px(CARD_TEXT * layout.zoom as f32))
                .line_height(px(CARD_LINE * layout.zoom as f32))
                .child(render(layout))
                .into_any_element()
        };
        Self {
            left,
            plain: None,
            width: layout.width,
            measure: if layout.measuring {
                Measurement::Nested
            } else if let Some(&height) = height.and_then(|slot| slot.get()) {
                Measurement::Cached(height)
            } else {
                Measurement::Measure(
                    build(MarkdownLayout {
                        zoom: 1.,
                        measuring: true,
                        heights: None,
                        ..layout
                    }),
                    height.cloned(),
                )
            },
            content: build(layout),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum RowKind {
    Table,
    List,
    Note,
}

#[derive(IntoElement)]
pub(super) struct BoardRows {
    pub(super) kind: RowKind,
    pub(super) inks: Inks,
    pub(super) zoom: f64,
    pub(super) rows: Vec<Vec<Cell>>,
}

impl RenderOnce for BoardRows {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if let Some(image) = super::structured_ink::render(&self, window, cx) {
            return image;
        }
        let zoom = self.zoom as f32;
        let mut block = div().relative().flex_none().w_full();
        let mut top = px(0.);
        let padding = if self.kind == RowKind::Table {
            px(4.)
        } else {
            px(0.)
        };
        let unit_rem = window.rem_size() / zoom;
        for (index, cells) in self.rows.into_iter().enumerate() {
            if self.kind == RowKind::Note && index > 0 {
                top += px(6.);
            }
            let kind = self.kind;
            let mut height = px(0.);
            let mut row = div()
                .id(("canvas-structured-row", index))
                .absolute()
                .left_0()
                .top(top * zoom)
                .w_full()
                .debug_selector(move || match kind {
                    RowKind::Note => format!("canvas-markdown-block-{index}"),
                    _ => format!("canvas-structured-row-{index}"),
                });
            for (column, cell) in cells.into_iter().enumerate() {
                let space = size(
                    AvailableSpace::Definite(cell.width),
                    AvailableSpace::MaxContent,
                );
                let cell_height = match cell.measure {
                    // This content is already rendered at one board pixel per pixel.
                    Measurement::Nested => {
                        let mut content = cell.content;
                        height = height.max(content.layout_as_root(space, window, cx).height);
                        continue;
                    }
                    Measurement::Cached(height) => height,
                    Measurement::Measure(mut measure, slot) => {
                        let mut measure_height = || {
                            window.with_rem_size(Some(unit_rem), |window| {
                                measure.layout_as_root(space, window, cx).height
                            })
                        };
                        match slot {
                            Some(slot) => *slot.get_or_init(measure_height),
                            None => measure_height(),
                        }
                    }
                };
                height = height.max(cell_height);
                row = row.child(
                    div()
                        .id(("canvas-structured-cell", column))
                        .absolute()
                        .left(cell.left * zoom)
                        .top(padding * zoom)
                        .child(cell.content),
                );
            }
            height += padding * 2.;
            if self.kind == RowKind::Table {
                row = row.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(height * zoom)
                        .w_full()
                        .h(px(zoom))
                        .bg(rgb(self.inks.line)),
                );
                height += px(1.);
            }
            block = block.child(row.h(height * zoom));
            top += height;
        }
        block.h(top * zoom)
    }
}
