//! GPUI snaps each measured height, border and inset to device pixels. Lay out
//! the rows in board units to keep those rounding errors from accumulating.
use crate::theme::LINE;
use gpui::{
    AnyElement, App, AvailableSpace, Div, IntoElement, Pixels, RenderOnce, Window, div, prelude::*,
    px, rgb, size,
};

#[derive(Clone, Copy)]
pub(super) struct MarkdownLayout<'a> {
    pub(super) zoom: f64,
    pub(super) width: Pixels,
    pub(super) measuring: bool,
    pub(super) text: &'a gpui::WindowTextSystem,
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
    pub(super) measure: Option<AnyElement>,
    pub(super) plain: Option<(String, gpui::TextAlign)>,
    content: AnyElement,
}

impl Cell {
    pub(super) fn plain(mut self, text: Option<&str>, align: gpui::TextAlign) -> Self {
        self.plain = text.map(|text| (text.to_owned(), align));
        self
    }

    pub(super) fn new<'a>(
        layout: MarkdownLayout<'a>,
        left: Pixels,
        mut render: impl FnMut(MarkdownLayout<'a>) -> Div,
    ) -> Self {
        let mut build = |layout: MarkdownLayout<'a>| {
            div()
                .w(layout.width * layout.zoom as f32)
                .text_size(px(12. * layout.zoom as f32))
                .line_height(px(18. * layout.zoom as f32))
                .child(render(layout))
                .into_any_element()
        };
        Self {
            left,
            plain: None,
            width: layout.width,
            measure: (!layout.measuring).then(|| {
                build(MarkdownLayout {
                    zoom: 1.,
                    measuring: true,
                    ..layout
                })
            }),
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
                // A nested grid in a measurement pass needs only its height.
                // Its own content is already rendered at one board pixel per pixel.
                let Some(mut measure) = cell.measure else {
                    let mut content = cell.content;
                    height = height.max(content.layout_as_root(space, window, cx).height);
                    continue;
                };
                let extent = window.with_rem_size(Some(unit_rem), |window| {
                    measure.layout_as_root(space, window, cx)
                });
                height = height.max(extent.height);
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
                        .bg(rgb(LINE)),
                );
                height += px(1.);
            }
            block = block.child(row.h(height * zoom));
            top += height;
        }
        block.h(top * zoom)
    }
}
