//! Native math shared by the reader, Canvas and the editable text flow.
//! See assets/latex-rust-LICENSE for the renderer and STIX Two Math notices.

use std::{
    collections::VecDeque,
    sync::{Arc, LazyLock},
};

use gpui::{
    App, Div, Global, Pixels, RenderImage, RenderOnce, SharedString, Window, div, img, prelude::*,
};
use gpui_kit::base::text::InlineElement;
use latex_rust::{Color, Dim, MathFont, MathStyle, SvgOptions, layout, parse, render_svg};

use crate::{
    theme::{CODE_FONT, TEXT_SECONDARY},
    ui::media::svg,
};

/// Dimensions in ems, so Canvas zoom and headings can reuse the same image.
#[derive(Clone)]
struct Equation {
    image: Arc<RenderImage>,
    width: f32,
    height: f32,
    baseline: f32,
}

fn typeset(latex: &str, display: bool) -> Option<Equation> {
    static FONT: LazyLock<Option<MathFont>> = LazyLock::new(|| MathFont::stix_two_math().ok());
    let font = FONT.as_ref()?;
    let style = if display {
        MathStyle::Display
    } else {
        MathStyle::Text
    };
    let tree = layout(&parse(latex).ok()?, font, style).ok()?;
    let em = |dim: &Dim| f32::from_bits(dim.to_ieee32_bits());
    let width = em(&tree.width);
    let baseline = em(&tree.height);
    let height = baseline + em(&tree.depth);
    if !(width > 0. && height > 0. && width.is_finite() && height.is_finite()) {
        return None;
    }
    let [_, r, g, b] = TEXT_SECONDARY.to_be_bytes();
    let options = SvgOptions {
        // 48 pixels per em at the SVG decoder's 96 dpi.
        font_size_pt: Dim::from_i64(36),
        color: Color::rgb(r, g, b),
        display,
    };
    let paths = render_svg(&tree, font, &options).ok()?;
    let decoded = svg::decode(paths.as_bytes(), Some((4096, 1024))).ok()?;
    Some(Equation {
        image: decoded.first().clone(),
        width,
        height,
        baseline,
    })
}

/// Keep both failures and successes out of the per-frame typesetting path.
#[derive(Default)]
struct Cache {
    entries: VecDeque<(SharedString, bool, Option<Equation>)>,
    bytes: usize,
}

impl Global for Cache {}

fn cached(latex: &SharedString, display: bool, cx: &mut App) -> Option<Equation> {
    if latex.len() > 4096 {
        return None;
    }
    let cache = cx.default_global::<Cache>();
    if let Some(at) = cache
        .entries
        .iter()
        .position(|(key, mode, _)| key == latex && *mode == display)
    {
        let entry = cache.entries.remove(at)?;
        let hit = entry.2.clone();
        cache.entries.push_front(entry);
        return hit;
    }
    let equation = typeset(latex, display);
    let bytes = |eq: &Equation| eq.image.as_bytes(0).map_or(0, <[u8]>::len);
    cache.bytes += equation.as_ref().map_or(0, bytes);
    cache
        .entries
        .push_front((latex.clone(), display, equation.clone()));
    let mut evicted = Vec::new();
    while cache.entries.len() > 128 || cache.bytes > 16 * 1024 * 1024 {
        if let (_, _, Some(old)) = cache.entries.pop_back()? {
            cache.bytes -= bytes(&old);
            evicted.push(old.image);
        }
    }
    for image in evicted {
        cx.drop_image(image, None);
    }
    equation
}

fn draw(
    latex: &SharedString,
    display: bool,
    size: Pixels,
    width: Option<Pixels>,
    cx: &mut App,
) -> (Div, Option<Pixels>) {
    let Some(eq) = cached(latex, display, cx) else {
        let fence = if display { "$$" } else { "$" };
        let literal = div()
            .font_family(CODE_FONT)
            .max_w_full()
            .when_some(width, |el, w| el.max_w(w))
            .child(format!("{fence}{latex}{fence}"));
        return (literal, None);
    };
    let em = size * if display { 1.25 } else { 1.08 };
    let em = width.map_or(em, |limit| em.min(limit / eq.width));
    let view = div()
        .debug_selector(|| "markdown-equation".into())
        .max_w_full()
        .w(em * eq.width)
        .h(em * eq.height)
        .child(
            img(eq.image)
                .size_full()
                .object_fit(gpui::ObjectFit::Contain),
        );
    (view, Some(em * eq.baseline))
}

pub(in crate::ui) fn inline(
    latex: &SharedString,
    display: bool,
    alone: bool,
    size: Pixels,
    width: Pixels,
    cx: &mut App,
) -> InlineElement {
    let (view, baseline) = draw(latex, display, size, Some(width), cx);
    if display && alone {
        return InlineElement::new(div().w(width).flex().justify_center().child(view));
    }
    let inline = InlineElement::new(view);
    match baseline {
        Some(baseline) => inline.with_baseline(baseline),
        None => inline,
    }
}

#[derive(IntoElement)]
pub(in crate::ui) struct Formula {
    pub(in crate::ui) latex: SharedString,
    pub(in crate::ui) display: bool,
}

impl RenderOnce for Formula {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let size = window.text_style().font_size.to_pixels(window.rem_size());
        draw(&self.latex, self.display, size, None, cx).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_renders_glyphs_fractions_radicals_and_limits() {
        let inline = typeset(r"E=mc^2", false).unwrap();
        let display = typeset(r"\sum_{i=1}^{n} \frac{\sqrt{x_i}}{2}", true).unwrap();
        assert!(inline.width > 2. && inline.baseline > 0.);
        assert!(display.height > inline.height * 2.);
        let pixels = display.image.as_bytes(0).unwrap().as_chunks::<4>().0;
        assert!(pixels.iter().any(|p| p[3] == 255));
        assert!(pixels.iter().any(|p| p[3] == 0));
        assert!(typeset(r"\frac{", false).is_none());
        assert!(typeset(r"\unrecognizedcommand", false).is_none());
    }
}
