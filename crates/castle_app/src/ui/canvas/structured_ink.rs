//! Paint passive tables and lists as a single image so the grid, markers and
//! text share the very same screen transform, including at fractional zoom.
use super::{
    structured::{BoardRows, CARD_LINE, CARD_TEXT, RowKind},
    text_raster::{CanvasTextRaster, row_origins},
};
use gpui::{
    App, Div, FontWeight, ObjectFit, Pixels, RenderImage, Window, div, img, point, prelude::*, px,
    rgb,
};
use image::{Frame, RgbaImage};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
};

struct BlockImage {
    image: Arc<RenderImage>,
    height: Pixels,
}

pub(super) fn render(group: &BoardRows, window: &mut Window, cx: &mut App) -> Option<Div> {
    if group.kind == RowKind::Note || !cx.has_global::<CanvasTextRaster>() {
        return None;
    }
    let density = window.scale_factor() * 2.;
    let style = window.text_style();
    let mut hash = DefaultHasher::new();
    style.font().hash(&mut hash);
    u32::from(gpui::Rgba::from(style.color)).hash(&mut hash);
    density.to_bits().hash(&mut hash);
    group.kind.hash(&mut hash);
    group.inks.body.hash(&mut hash);
    for row in &group.rows {
        row.len().hash(&mut hash);
        for cell in row {
            if cell.measuring() {
                return None;
            }
            let (text, align) = cell.plain.as_ref()?;
            text.hash(&mut hash);
            (*align as u8).hash(&mut hash);
            cell.width.hash(&mut hash);
            cell.left.hash(&mut hash);
        }
    }
    let state = window.use_keyed_state(
        ("canvas-structured-ink", hash.finish() as usize),
        cx,
        |window, cx| {
            cx.on_release(|state: &mut Option<BlockImage>, cx| {
                if let Some(block) = state.take() {
                    cx.drop_image(block.image, None);
                }
            })
            .detach();
            build(group, density, window, cx)
        },
    );
    let block = state.read(cx).as_ref()?;
    Some(
        div()
            .debug_selector(|| "canvas-structured-image".into())
            .w_full()
            .h(block.height * group.zoom as f32)
            .child(
                img(block.image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Fill),
            ),
    )
}

fn build(group: &BoardRows, density: f32, window: &mut Window, cx: &mut App) -> Option<BlockImage> {
    let table = group.kind == RowKind::Table;
    let padding = if table { px(4.) } else { px(0.) };
    let width = group
        .rows
        .iter()
        .flatten()
        .map(|c| c.left + c.width + padding)
        .max()?;
    let w = (f32::from(width) * density).ceil() as u32;
    if w == 0 || w > 4096 {
        return None;
    }
    let mut top = px(0.);
    let mut ink = Vec::new();
    let mut rules = Vec::new();
    for (row_index, row) in group.rows.iter().enumerate() {
        let mut height = px(0.);
        for (column, cell) in row.iter().enumerate() {
            let (text, align) = cell.plain.as_ref()?;
            let mut style = window.text_style();
            if table && row_index == 0 {
                style.font_weight = FontWeight::SEMIBOLD;
            }
            if table || column != 0 {
                style.color = rgb(group.inks.body).into();
            }
            let run = style.to_run(text.len());
            let lines = window
                .text_system()
                .shape_text(
                    text.clone().into(),
                    px(CARD_TEXT),
                    &[run],
                    Some(cell.width),
                    None,
                )
                .ok()?;
            let mut y = px(0.);
            for line in lines {
                let sprites = cx.update_global::<CanvasTextRaster, _>(|cache, cx| {
                    cache.rows(&line, style.color, density, window, cx)
                })?;
                let origin = point(cell.left, top + padding + y);
                let offsets = row_origins(&line, cell.width, px(CARD_LINE), *align);
                y += px(CARD_LINE) * sprites.len() as f32;
                for (sprite, offset) in sprites.into_iter().zip(offsets) {
                    if let Some(sprite) = sprite {
                        ink.push((sprite, origin + offset));
                    }
                }
            }
            height = height.max(y);
        }
        top += height + padding * 2.;
        if table {
            rules.push(top);
            top += px(1.);
        }
        if f32::from(top) * density > 4096. || f32::from(top) * density * w as f32 > 2_097_152. {
            return None;
        }
    }
    let h = (f32::from(top) * density).ceil() as u32;
    if h == 0 {
        return None;
    }
    let mut image = RgbaImage::new(w, h);
    for (row, origin) in ink {
        row.overlay(&mut image, origin, density)?;
    }
    let [_, r, g, b] = group.inks.line.to_be_bytes();
    for rule in rules {
        let from = (f32::from(rule) * density).round() as u32;
        let to = ((f32::from(rule) + 1.) * density).round() as u32;
        for y in from..to.min(h) {
            for x in 0..w {
                image.put_pixel(x, y, image::Rgba([b, g, r, 255]));
            }
        }
    }
    Some(BlockImage {
        image: Arc::new(RenderImage::new([Frame::new(image)])),
        height: top,
    })
}
