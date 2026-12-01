//! Text is shaped in board coordinates. Projecting the existing glyphs preserves
//! both their advances and the break chosen between two adjacent words.
use super::text_raster::{CanvasTextRaster, RowImage};
use gpui::{
    App, AvailableSpace, BorrowAppContext, Bounds, Element, ElementId, GlobalElementId, Hsla,
    InspectorElementId, LayoutId, LineLayout, Pixels, SharedString, Size, Style, TextAlign,
    TextOverflow, TruncateFrom, WhiteSpace, Window, WrappedLine, WrappedLineLayout, px,
};
use std::{cell::RefCell, rc::Rc, sync::Arc};

pub(in crate::ui) struct CanvasText {
    text: SharedString,
    zoom: f32,
}

impl CanvasText {
    pub(in crate::ui) fn new(text: impl Into<SharedString>, zoom: f64) -> Self {
        Self {
            text: text.into(),
            zoom: zoom as f32,
        }
    }
}

struct Measurement {
    size: Size<Pixels>,
    lines: Vec<WrappedLine>,
}

fn board_pixels(value: Pixels, zoom: f32) -> Pixels {
    // Cancel noise from the f32 multiply/divide round trip at fractional zoom.
    px((f32::from(value) / zoom * 1024.).round() / 1024.)
}

fn project(line: &mut WrappedLine, zoom: f32) {
    let source = &line.unwrapped_layout;
    let mut runs = source.runs.clone();
    for run in &mut runs {
        for glyph in &mut run.glyphs {
            glyph.position *= zoom;
        }
    }
    **line = Arc::new(WrappedLineLayout {
        wrap_boundaries: line.wrap_boundaries.clone(),
        wrap_width: line.wrap_width.map(|width| width * zoom),
        unwrapped_layout: Arc::new(LineLayout {
            font_size: source.font_size * zoom,
            width: source.width * zoom,
            ascent: source.ascent * zoom,
            descent: source.descent * zoom,
            len: source.len,
            runs,
        }),
    });
}

pub(in crate::ui) struct TextMeasurements {
    probes: Rc<RefCell<Vec<Measurement>>>,
    line_height: Pixels,
    align: TextAlign,
    ink: Option<Hsla>,
    sprites: Vec<Option<Vec<Option<RowImage>>>>,
}

impl Element for CanvasText {
    type RequestLayoutState = TextMeasurements;
    type PrepaintState = Vec<WrappedLine>;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, TextMeasurements) {
        let style = window.text_style();
        let zoom = self.zoom;
        let font = style.font_size.to_pixels(window.rem_size());
        let line_height = board_pixels(
            style.line_height.to_pixels(font.into(), window.rem_size()),
            zoom,
        );
        let font = board_pixels(font, zoom);
        let text = self.text.clone();
        let probes = Rc::new(RefCell::new(Vec::new()));
        let state = TextMeasurements {
            probes: Rc::clone(&probes),
            line_height: line_height * zoom,
            align: style.text_align,
            ink: (style.underline.is_none()
                && style.strikethrough.is_none()
                && style.background_color.is_none())
            .then_some(style.color),
            sprites: Vec::new(),
        };
        let id = window.request_measured_layout(
            Style::default(),
            move |known, available, window, cx| {
                let width = known
                    .width
                    .or(match available.width {
                        AvailableSpace::Definite(width) => Some(width),
                        _ => None,
                    })
                    .map(|width| board_pixels(width, zoom));
                let runs = [style.to_run(text.len())];
                let (text, runs) = match (&style.text_overflow, width) {
                    (Some(TextOverflow::Truncate(affix)), Some(width)) => cx
                        .text_system()
                        .line_wrapper(style.font(), font)
                        .truncate_line(text.clone(), width, affix, &runs, TruncateFrom::End),
                    _ => (text.clone(), std::borrow::Cow::Borrowed(runs.as_slice())),
                };
                let wrap = width.filter(|_| style.white_space == WhiteSpace::Normal);
                let lines = window
                    .text_system()
                    .shape_text(text, font, &runs, wrap, style.line_clamp)
                    .unwrap_or_default();
                let mut size = Size::<Pixels>::default();
                for line in &lines {
                    let extent = line.size(line_height);
                    size.width = size.width.max(extent.width);
                    size.height += extent.height;
                }
                let size = gpui::size(size.width * zoom, size.height * zoom);
                probes.borrow_mut().push(Measurement {
                    size,
                    lines: lines.into_vec(),
                });
                size
            },
        );
        (id, state)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut TextMeasurements,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<WrappedLine> {
        // Flex layout can probe several widths before assigning the final box.
        // Pick its measured lines before GPUI's screen-pixel snapping can
        // introduce an extra wrap at the right edge.
        let mut probes = state.probes.borrow_mut();
        let Some(index) = probes
            .iter()
            .enumerate()
            .rev()
            .min_by_key(|(_, m)| {
                (
                    (m.size.height - bounds.size.height).abs(),
                    (m.size.width - bounds.size.width).abs(),
                )
            })
            .map(|(index, _)| index)
        else {
            return Vec::new();
        };
        let mut lines = probes.swap_remove(index).lines;
        for line in &mut lines {
            let sprites = state
                .ink
                .filter(|_| cx.has_global::<CanvasTextRaster>())
                .and_then(|color| {
                    let density = 2. * window.scale_factor();
                    cx.update_global::<CanvasTextRaster, _>(|cache, cx| {
                        cache.rows(line, color, density, window, cx)
                    })
                });
            if sprites.is_none() {
                project(line, self.zoom);
            }
            state.sprites.push(sprites);
        }
        lines
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut TextMeasurements,
        lines: &mut Vec<WrappedLine>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut origin = bounds.origin;
        for (line, sprites) in lines.iter().zip(&state.sprites) {
            if let Some(rows) = sprites {
                let baseline =
                    (state.line_height + (line.ascent() - line.descent()) * self.zoom) / 2.;
                let layout = &line.unwrapped_layout;
                let ends = line
                    .wrap_boundaries
                    .iter()
                    .map(|b| layout.runs[b.run_ix].glyphs[b.glyph_ix].position.x)
                    .chain([layout.width]);
                let mut start = px(0.);
                for (row, end) in rows.iter().zip(ends) {
                    if let Some(image) = row {
                        let space = bounds.size.width - (end - start) * self.zoom;
                        let offset = match state.align {
                            TextAlign::Left => px(0.),
                            TextAlign::Center => space / 2.,
                            TextAlign::Right => space,
                        };
                        image.paint(origin + gpui::point(offset, baseline), self.zoom, window);
                    }
                    origin.y += state.line_height;
                    start = end;
                }
                continue;
            }
            let _ = line.paint_background(
                origin,
                state.line_height,
                state.align,
                Some(bounds),
                window,
                cx,
            );
            let _ = line.paint(
                origin,
                state.line_height,
                state.align,
                Some(bounds),
                window,
                cx,
            );
            origin.y += line.size(state.line_height).height;
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
#[gpui::test]
fn fractional_zooms_paint_the_same_core_text_row_images(cx: &mut gpui::TestAppContext) {
    let fonts = Arc::new(gpui_apple::AppleTextSystem::new());
    let mut native =
        gpui::TestAppContext::build_with_text_system(cx.dispatcher.clone(), None, fonts.clone());
    native.update(|cx| cx.set_global(CanvasTextRaster::new(fonts)));
    let window = native.add_empty_window();
    let mut first = None;
    for zoom in [1.0_f32, 0.713, 0.717, 0.721, 1.021, 1.93] {
        let (state, _) = window.draw(
            gpui::point(px(7.5), px(19.25)),
            gpui::size(
                AvailableSpace::Definite(px(158.) * zoom),
                AvailableSpace::MaxContent,
            ),
            |window, _| {
                window.set_rem_size(px(14.) * zoom);
                CanvasText::new(
                    "Pinch slowly to inspect a wrapped line of café text 👀",
                    f64::from(zoom),
                )
            },
        );
        let rows = state.sprites[0]
            .as_ref()
            .expect("native text should use row images");
        assert!(rows.len() > 1);
        let ids: Vec<_> = rows
            .iter()
            .map(|row| {
                let image = row.as_ref().unwrap().image();
                assert!(
                    image
                        .as_bytes(0)
                        .unwrap()
                        .chunks_exact(4)
                        .any(|pixel| pixel[3] > 0)
                );
                image.id
            })
            .collect();
        assert_eq!(&ids, first.get_or_insert_with(|| ids.clone()));
    }
}
