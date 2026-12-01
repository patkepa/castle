//! Text is shaped in board coordinates. Projecting the existing glyphs preserves
//! both their advances and the break chosen between two adjacent words.
use gpui::{
    App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    LineLayout, Pixels, SharedString, Size, Style, TextAlign, TextOverflow, TruncateFrom,
    WhiteSpace, Window, WrappedLine, WrappedLineLayout, px,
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
        _: &mut Window,
        _: &mut App,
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
            project(line, self.zoom);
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
        for line in lines {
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
