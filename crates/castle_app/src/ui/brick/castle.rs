//! The castle on the home screen. While you are there the white block has its
//! shape, and leaves it row by row. In the dark it is only just visible.

use std::{f32::consts::SQRT_2, rc::Rc, sync::LazyLock};

use gpui::{
    App, Bounds, ContentMask, Pixels, ScaledPixels, TransformationMatrix, Window, point, px, rgb,
    size,
};

/// White shapes on nothing.
const ARTWORK: &[u8] = include_bytes!("../../../assets/castle.svg");
/// Its width for every pixel of height.
pub(super) const SHAPE: f32 = 1160. / 842.;
/// How many rows it comes apart into.
pub(super) const ROWS: usize = 87;
/// Gaps narrower than this share of its width don't split a row.
const HAIRLINE: f32 = 0.004;

/// A piece of the castle that is solid from side to side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Part {
    pub(super) row: usize,
    /// Where it is in the castle, as shares of its width.
    pub(super) left: f32,
    pub(super) right: f32,
    /// Where it goes in a plain block, as shares of that block's width.
    pub(super) start: f32,
    pub(super) end: f32,
}

/// Finds the solid pieces in each row of the artwork.
pub(super) fn parts(cx: &App) -> Rc<[Part]> {
    let Ok(image) = cx.svg_renderer().render_single_frame(ARTWORK, 0.25) else {
        return Rc::default();
    };
    let size = image.size(0);
    let (width, height) = (
        i32::from(size.width) as usize,
        i32::from(size.height) as usize,
    );
    let pixels = image.as_bytes(0).unwrap_or_default();
    let mut parts = Vec::new();
    for row in 0..ROWS {
        let y = (row * 2 + 1) * height / (ROWS * 2);
        let solid = |x: usize| pixels[(y * width + x) * 4 + 3] > 120;
        let mut spans: Vec<[f32; 2]> = Vec::new();
        for x in (0..width).filter(|&x| solid(x)) {
            let [left, right] = [x, x + 1].map(|x| x as f32 / width as f32);
            match spans.last_mut() {
                Some(span) if left - span[1] < HAIRLINE => span[1] = right,
                _ => spans.push([left, right]),
            }
        }
        spans.retain(|[left, right]| right - left > HAIRLINE);
        let count = spans.len() as f32;
        parts.extend(
            spans
                .into_iter()
                .enumerate()
                .map(|(i, [left, right])| Part {
                    row,
                    left,
                    right,
                    start: i as f32 / count,
                    end: (i + 1) as f32 / count,
                }),
        );
    }
    parts.into()
}

/// The part of the castle that shines on what is around it.
pub(super) fn lamp(castle: Bounds<Pixels>) -> Bounds<Pixels> {
    let size = castle.size;
    Bounds::from_corners(
        castle.origin + point(size.width * 0.1, size.height * 0.26),
        castle.origin + point(size.width * 0.95, size.height),
    )
}

/// Draws what is visible of the castle within `clip`.
pub(super) fn paint(
    castle: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    color: u32,
    window: &mut Window,
    cx: &App,
) {
    paint_art(castle, clip, color, ("castle", ARTWORK), window, cx);
}

/// The inactive window shows the same paths in outline. Use a separate SVG
/// cache key so switching windows cannot replace the filled artwork.
pub(super) fn outline(castle: Bounds<Pixels>, window: &mut Window, cx: &App) {
    static OUTLINE: LazyLock<String> = LazyLock::new(|| {
        include_str!("../../../assets/castle.svg").replacen(
            "<svg ",
            r#"<svg fill="none" stroke="white" stroke-width="4" stroke-linejoin="round" "#,
            1,
        )
    });
    paint_art(
        castle,
        castle,
        super::WHITE,
        ("castle-outline", OUTLINE.as_bytes()),
        window,
        cx,
    );
}

fn paint_art(
    castle: Bounds<Pixels>,
    clip: Bounds<Pixels>,
    color: u32,
    (key, artwork): (&'static str, &'static [u8]),
    window: &mut Window,
    cx: &App,
) {
    let height = f32::from(castle.size.height);
    if height < 1. {
        return;
    }
    // Every size GPUI draws stays in memory, so only draw some and stretch
    // them. They are drawn at twice the size, which leaves enough detail.
    let drawn = 100. * SQRT_2.powf((height / SQRT_2 / 100.).log(SQRT_2).floor());
    let bounds = Bounds::new(castle.origin, size(px(drawn * SHAPE), px(drawn)));
    let scale = window.scale_factor();
    let device = |pixels: Pixels| ScaledPixels::from(f32::from(pixels) * scale);
    // The drawing is centered in its bounds, so it is stretched from there.
    let center = bounds.center();
    let target = castle.center();
    let stretch = height / drawn;
    let matrix = TransformationMatrix::unit()
        .translate(point(device(target.x), device(target.y)))
        .scale(size(stretch, stretch))
        .translate(point(device(-center.x), device(-center.y)));
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        let _ = window.paint_svg(
            bounds,
            key.into(),
            Some(artwork),
            matrix,
            rgb(color).into(),
            cx,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn its_rows_follow_the_towers_and_walls(cx: &mut gpui::TestAppContext) {
        let parts = cx.update(|cx| parts(cx));
        let row = |row: usize| {
            parts
                .iter()
                .filter(|part| part.row == row)
                .collect::<Vec<_>>()
        };
        // Only the flagpole reaches the top, and the walls fill the foot.
        assert!(row(1).iter().all(|part| part.left > 0.7));
        assert!(row(60).len() > 2);
        assert_eq!(row(60).first().unwrap().start, 0.);
        assert_eq!(row(60).last().unwrap().end, 1.);
        let filled: f32 = row(75).iter().map(|part| part.right - part.left).sum();
        assert!(filled > 0.45, "{filled}");
        assert!(
            (ROWS * 2..ROWS * 5).contains(&parts.len()),
            "{}",
            parts.len()
        );
    }
}
