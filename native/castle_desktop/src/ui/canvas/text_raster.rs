//! Keep the ink of each visual row on one texture. The text system normally
//! hints and snaps every glyph separately at each requested screen size.
use gpui::{
    App, Bounds, Global, Hsla, IsZero, LineLayout, Pixels, PlatformTextSystem, Point,
    RenderGlyphParams, RenderImage, Rgba, Window, WrappedLine, point, px, size,
};
use image::{Frame, Pixel, RgbaImage};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

const MAX_ROW_PIXELS: usize = 2 * 1024 * 1024;
const CACHE_PIXELS: usize = 8 * MAX_ROW_PIXELS;

#[derive(Clone)]
pub(super) struct RowImage {
    image: Arc<RenderImage>,
    offset: Point<Pixels>,
    width: Pixels,
    height: Pixels,
}

/// Baselines of wrapped visual rows in board coordinates.
pub(super) fn row_origins(
    line: &WrappedLine,
    width: Pixels,
    height: Pixels,
    align: gpui::TextAlign,
) -> impl Iterator<Item = Point<Pixels>> + '_ {
    let layout = &line.unwrapped_layout;
    let baseline = (height + line.ascent() - line.descent()) / 2.;
    let mut start = px(0.);
    line.wrap_boundaries
        .iter()
        .map(|b| layout.runs[b.run_ix].glyphs[b.glyph_ix].position.x)
        .chain([layout.width])
        .enumerate()
        .map(move |(row, end)| {
            let free = width - (end - start);
            start = end;
            let x = match align {
                gpui::TextAlign::Left => px(0.),
                gpui::TextAlign::Center => free / 2.,
                gpui::TextAlign::Right => free,
            };
            point(x, baseline + height * row as f32)
        })
}

impl RowImage {
    pub(super) fn overlay(
        &self,
        dst: &mut RgbaImage,
        origin: Point<Pixels>,
        density: f32,
    ) -> Option<()> {
        let size = self.image.size(0);
        let src = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
            size.width.0 as u32,
            size.height.0 as u32,
            self.image.as_bytes(0)?,
        )?;
        let pos = origin + self.offset;
        image::imageops::overlay(
            dst,
            &src,
            (f32::from(pos.x) * density).round() as i64,
            (f32::from(pos.y) * density).round() as i64,
        );
        Some(())
    }

    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn image(&self) -> &RenderImage {
        &self.image
    }
    pub(super) fn paint(&self, origin: Point<Pixels>, zoom: f32, window: &mut Window) {
        let bounds = Bounds::new(
            origin + self.offset * zoom,
            size(self.width * zoom, self.height * zoom),
        );
        let _ = window.paint_image(
            bounds,
            bounds,
            Default::default(),
            self.image.clone(),
            0,
            false,
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    layout: usize,
    start: (usize, usize),
    end: (usize, usize),
    density: u32,
    color: u32,
}

struct Entry {
    // Pin the shaped layout while its address is used as a cache key.
    _layout: Arc<LineLayout>,
    image: Option<RowImage>,
    pixels: usize,
}

pub(crate) struct CanvasTextRaster {
    fonts: Arc<dyn PlatformTextSystem>,
    entries: HashMap<Key, Entry>,
    order: VecDeque<Key>,
    pixels: usize,
}

impl Global for CanvasTextRaster {}

impl CanvasTextRaster {
    pub(crate) fn new(fonts: Arc<dyn PlatformTextSystem>) -> Self {
        Self {
            fonts,
            entries: Default::default(),
            order: Default::default(),
            pixels: 0,
        }
    }

    pub(super) fn rows(
        &mut self,
        line: &WrappedLine,
        color: Hsla,
        density: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Vec<Option<RowImage>>> {
        let layout = &line.unwrapped_layout;
        let mut images = Vec::new();
        let mut start = (0, 0);
        for end in line
            .wrap_boundaries
            .iter()
            .map(|b| (b.run_ix, b.glyph_ix))
            .chain([(layout.runs.len(), 0)])
        {
            let key = Key {
                layout: Arc::as_ptr(layout) as usize,
                start,
                end,
                density: density.to_bits(),
                color: u32::from(Rgba::from(color)),
            };
            if let Some(entry) = self.entries.get(&key) {
                images.push(entry.image.clone());
                start = end;
                continue;
            }
            let glyphs = layout
                .runs
                .iter()
                .enumerate()
                .skip(start.0)
                .take(end.0 - start.0 + 1)
                .flat_map(|(index, run)| {
                    let from = if index == start.0 { start.1 } else { 0 };
                    let to = if index == end.0 {
                        end.1
                    } else {
                        run.glyphs.len()
                    };
                    run.glyphs[from..to]
                        .iter()
                        .map(move |glyph| (run.font_id, glyph))
                });
            let image = raster_row(&*self.fonts, glyphs, layout.font_size, density, color)?;
            start = end;
            let pixels = image.as_ref().map_or(0, |row| {
                row.image.as_bytes(0).map_or(0, |bytes| bytes.len() / 4)
            });
            while self.pixels + pixels > CACHE_PIXELS || self.entries.len() >= 2048 {
                let oldest = self.order.pop_front()?;
                let entry = self.entries.remove(&oldest)?;
                self.pixels -= entry.pixels;
                if let Some(row) = entry.image {
                    cx.drop_image(row.image, Some(window));
                }
            }
            self.pixels += pixels;
            self.order.push_back(key);
            self.entries.insert(
                key,
                Entry {
                    _layout: layout.clone(),
                    image: image.clone(),
                    pixels,
                },
            );
            images.push(image);
        }
        Some(images)
    }
}

// The returned offset is relative to the row baseline. Tight bounds preserve
// italic overhangs, descenders and combining marks.
fn raster_row<'a>(
    fonts: &dyn PlatformTextSystem,
    glyphs: impl Iterator<Item = (gpui::FontId, &'a gpui::ShapedGlyph)>,
    font_size: Pixels,
    density: f32,
    color: Hsla,
) -> Option<Option<RowImage>> {
    let mut glyphs = glyphs.peekable();
    let first = glyphs.peek().map_or(px(0.), |(_, glyph)| glyph.position.x);
    let mut ink = Vec::new();
    let mut left = i32::MAX;
    let mut top = i32::MAX;
    let mut right = i32::MIN;
    let mut bottom = i32::MIN;
    for (font_id, glyph) in glyphs {
        let params = RenderGlyphParams {
            font_id,
            glyph_id: glyph.id,
            font_size,
            scale_factor: density,
            subpixel_variant: Default::default(),
            is_emoji: glyph.is_emoji,
            subpixel_rendering: false,
            dilation: fonts.glyph_dilation_for_color(color),
        };
        let bounds = fonts.glyph_raster_bounds(&params).ok()?;
        if bounds.is_zero() {
            continue;
        }
        let x = ((f32::from(glyph.position.x - first) * density).round() as i32)
            .checked_add(bounds.origin.x.0)?;
        let y = ((f32::from(glyph.position.y) * density).round() as i32)
            .checked_add(bounds.origin.y.0)?;
        left = left.min(x);
        top = top.min(y);
        right = right.max(x.checked_add(bounds.size.width.0)?);
        bottom = bottom.max(y.checked_add(bounds.size.height.0)?);
        ink.push((params, bounds, x, y));
    }
    if ink.is_empty() {
        return Some(None);
    }
    let width = u32::try_from(right.checked_sub(left)?).ok()?;
    let height = u32::try_from(bottom.checked_sub(top)?).ok()?;
    if width > 4096 || height > 4096 || width as usize * height as usize > MAX_ROW_PIXELS {
        return None;
    }
    let mut image = RgbaImage::new(width, height);
    let rgba = Rgba::from(color);
    let channels = [rgba.b, rgba.g, rgba.r].map(|v| (v * 255.).round() as u8);
    for (params, bounds, x, y) in ink {
        let (extent, bytes) = fonts.rasterize_glyph(&params, bounds).ok()?;
        let w = extent.width.0 as usize;
        let stride = if params.is_emoji { 4 } else { 1 };
        if extent != bounds.size || bytes.len() != w * extent.height.0 as usize * stride {
            return None;
        }
        for (i, sample) in bytes.chunks_exact(stride).enumerate() {
            let pixel = if params.is_emoji {
                image::Rgba([sample[0], sample[1], sample[2], sample[3]])
            } else {
                image::Rgba([
                    channels[0],
                    channels[1],
                    channels[2],
                    (sample[0] as f32 * rgba.a).round() as u8,
                ])
            };
            image
                .get_pixel_mut(
                    (x - left) as u32 + (i % w) as u32,
                    (y - top) as u32 + (i / w) as u32,
                )
                .blend(&pixel);
        }
    }
    Some(Some(RowImage {
        image: Arc::new(RenderImage::new([Frame::new(image)])),
        offset: point(px(left as f32 / density), px(top as f32 / density)),
        width: px(width as f32 / density),
        height: px(height as f32 / density),
    }))
}
