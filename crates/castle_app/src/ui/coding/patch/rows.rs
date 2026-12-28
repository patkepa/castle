//! A patch flows with its parent scroll view. Cache the line positions at
//! the available width, then lay out and highlight only the visible rows.
use std::{cell::RefCell, rc::Rc};

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, SharedString, Style, TextStyle, Window, point,
    prelude::*, px, size,
};

use super::{
    CODE_SIZE, FILE_GAP, FILE_INSET, LINE_HEIGHT, Line, SIGN_WIDTH, gutter, language, row, scan,
};

pub(super) struct Rows {
    id: ElementId,
    source: String,
    named: bool,
}

impl Rows {
    pub(super) fn new(id: ElementId, patch: &str, named: bool) -> Self {
        Self {
            id,
            source: patch.to_owned(),
            named,
        }
    }
}

pub(super) struct Patch {
    source: String,
    named: bool,
    lines: Vec<(Line<SharedString>, SharedString)>,
    gutter: Option<Pixels>,
    style: TextStyle,
    rem: Pixels,
    scale: f32,
    /// Top of each row, plus the bottom of the patch.
    offsets: RefCell<Option<(Pixels, Rc<[Pixels]>)>>,
}

impl Patch {
    fn new(source: String, named: bool, window: &Window) -> Self {
        let mut lines = Vec::new();
        let mut files = 0;
        let mut widest = None;
        let mut extension = SharedString::default();
        scan(&source, |line| {
            let line = match line {
                Line::File(path) => {
                    files += 1;
                    extension = language(path).to_owned().into();
                    Line::File(path.to_owned().into())
                }
                Line::Gap => Line::Gap,
                Line::Code(change, number, text) => {
                    widest = widest.max(number);
                    Line::Code(change, number, text.to_owned().into())
                }
            };
            lines.push((line, extension.clone()));
        });
        if !named && files == 1 {
            lines.retain(|(line, _)| !matches!(line, Line::File(_)));
        }
        Self {
            source,
            named,
            lines,
            gutter: widest.map(gutter),
            style: window.text_style(),
            rem: window.rem_size(),
            scale: window.scale_factor(),
            offsets: RefCell::default(),
        }
    }

    fn offsets(&self, width: Pixels, window: &Window) -> Rc<[Pixels]> {
        let width = window.pixel_snap(width);
        if let Some((old, offsets)) = &*self.offsets.borrow()
            && *old == width
        {
            return offsets.clone();
        }
        // The highlight colors don't affect wrapping. Use the same text
        // shaper and space for the gutter, sign and padding as the painted row.
        let line_height = window.pixel_snap(LINE_HEIGHT);
        let padding = self.rem * 0.75;
        let code_width = width - self.gutter.unwrap_or_default() - SIGN_WIDTH - padding;
        // A short ASCII line in the code font fits without shaping. Leave
        // tabs, fallback fonts and lines near the wrap point to GPUI.
        let text_system = window.text_system();
        let font = text_system.resolve_font(&self.style.font());
        let cell = text_system.layout_width(font, CODE_SIZE, 'M');
        let measure = |text: &SharedString, font, width: Pixels| {
            window
                .text_system()
                .shape_text(
                    text.clone(),
                    font,
                    &[self.style.to_run(text.len())],
                    Some(width.max(px(1.))),
                    None,
                )
                .unwrap_or_default()
                .iter()
                .map(|line| line.size(line_height).height)
                .sum::<Pixels>()
                .max(line_height)
        };
        let mut top = px(0.);
        let mut offsets = Vec::with_capacity(self.lines.len() + 1);
        for (line, _) in &self.lines {
            offsets.push(top);
            top += match line {
                Line::File(path) => {
                    measure(path, px(13.), width - padding * 2.)
                        + FILE_INSET * 2.
                        + if top == px(0.) { px(0.) } else { FILE_GAP }
                }
                Line::Gap => line_height,
                Line::Code(_, _, text)
                    if cell * text.len() as f32 + px(1.) < code_width
                        && text.is_ascii()
                        && !text.contains('\t') =>
                {
                    line_height
                }
                Line::Code(_, _, text) => measure(text, CODE_SIZE, code_width),
            };
        }
        offsets.push(top);
        let offsets: Rc<[_]> = offsets.into();
        self.offsets.replace(Some((width, offsets.clone())));
        offsets
    }
}

impl Element for Rows {
    type RequestLayoutState = Rc<Patch>;
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, Rc<Patch>) {
        let patch = window.with_element_state(id.unwrap(), |old: Option<Rc<Patch>>, window| {
            let patch = old
                .filter(|old| {
                    old.named == self.named
                        && old.source == self.source
                        && old.style == window.text_style()
                        && old.rem == window.rem_size()
                        && old.scale == window.scale_factor()
                })
                .unwrap_or_else(|| {
                    Rc::new(Patch::new(
                        std::mem::take(&mut self.source),
                        self.named,
                        window,
                    ))
                });
            (patch.clone(), patch)
        });
        let data = patch.clone();
        let layout =
            window.request_measured_layout(Style::default(), move |known, available, window, _| {
                let width = known.width.or(match available.width {
                    AvailableSpace::Definite(width) => Some(width),
                    _ => None,
                });
                let Some(width) = width else {
                    return size(px(0.), LINE_HEIGHT * data.lines.len() as f32);
                };
                let offsets = data.offsets(width, window);
                size(width, offsets[data.lines.len()])
            });
        (layout, patch)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        patch: &mut Rc<Patch>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let clip = window.content_mask().bounds;
        if !clip.intersects(&bounds) {
            return Vec::new();
        }
        let offsets = patch.offsets(bounds.size.width, window);
        let start = offsets
            .partition_point(|y| *y <= clip.top() - bounds.top())
            .saturating_sub(1);
        let end =
            offsets[..patch.lines.len()].partition_point(|y| *y < clip.bottom() - bounds.top());
        let space = size(
            AvailableSpace::Definite(bounds.size.width),
            AvailableSpace::MinContent,
        );
        (start..end)
            .map(|i| {
                let (line, extension) = &patch.lines[i];
                let mut element = row(line, extension, patch.gutter, i == 0)
                    .debug_selector(move || format!("code-patch-line-{i}"))
                    .w_full()
                    .into_any_element();
                element.prepaint_as_root(
                    point(bounds.left(), bounds.top() + offsets[i]),
                    space,
                    window,
                    cx,
                );
                element
            })
            .collect()
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Rc<Patch>,
        visible: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for row in visible {
            row.paint(window, cx);
        }
    }
}
