use std::{
    io::Cursor,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::{Context, Result, ensure};
use gpui::RenderImage;
use image::{Frame, ImageFormat, ImageReader, RgbaImage};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{FontResolver, ImageHrefResolver, ImageKind, Options, Size, Tree, fontdb, roxmltree},
};

use super::image_decode::{DecodedImage, MAX_IMAGE_DIMENSION, image_limits};

const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";
const MAX_SVG_NODES: u32 = 100_000;
#[cfg(target_os = "macos")]
pub(super) const MAX_SVG_BYTES: u64 = 6 * 1024 * 1024;

pub(in crate::ui) fn decode(
    bytes: &[u8],
    thumbnail: Option<(u32, u32)>,
) -> Result<Arc<DecodedImage>> {
    let xml = parse_svg(bytes)?;
    #[cfg(target_os = "macos")]
    let animated = thumbnail.is_none() && has_animation(&xml);
    let pixmap = rasterize(&xml, thumbnail)?;
    let (width, height) = (pixmap.width(), pixmap.height());
    let mut pixels = pixmap.take();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        let alpha = u16::from(pixel[3]);
        if (1..255).contains(&alpha) {
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha) as u8;
            }
        }
    }
    let frame = RgbaImage::from_raw(width, height, pixels).context("Invalid decoded SVG image.")?;
    let image = Arc::new(RenderImage::new([Frame::new(frame)]));
    #[cfg(target_os = "macos")]
    if animated && bytes.len() as u64 <= MAX_SVG_BYTES {
        return Ok(DecodedImage::animated_svg(image, bytes.into()));
    }
    Ok(DecodedImage::buffered(image))
}

/// Render a self-contained diagram with an opaque background for the chat.
pub(in crate::ui) fn diagram_png(svg: &str) -> Result<Vec<u8>> {
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    let pixmap = rasterize(&parse_svg(svg.as_bytes())?, Some((1536, 1536)))?;
    let mut png = Vec::new();
    PngEncoder::new(&mut png).write_image(
        pixmap.data(),
        pixmap.width(),
        pixmap.height(),
        ExtendedColorType::Rgba8,
    )?;
    Ok(png)
}

fn rasterize(xml: &roxmltree::Document<'_>, thumbnail: Option<(u32, u32)>) -> Result<Pixmap> {
    let remaining_raster_bytes =
        Arc::new(AtomicU64::new(image_limits().max_alloc.unwrap_or_default()));
    let tree = Tree::from_xmltree(xml, &options(true, remaining_raster_bytes))?;
    let size = tree.size();
    let (max_width, max_height) = thumbnail.unwrap_or((MAX_IMAGE_DIMENSION, MAX_IMAGE_DIMENSION));
    let scale = 1.0_f32
        .min(max_width as f32 / size.width())
        .min(max_height as f32 / size.height());
    let width = (size.width() * scale).round().clamp(1.0, max_width as f32) as u32;
    let height = (size.height() * scale)
        .round()
        .clamp(1.0, max_height as f32) as u32;
    let mut pixmap = Pixmap::new(width, height).context("Could not allocate the SVG image.")?;
    resvg::render(
        &tree,
        Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Ok(pixmap)
}

fn parse_svg(bytes: &[u8]) -> Result<roxmltree::Document<'_>> {
    let source = std::str::from_utf8(bytes)?;
    let xml = roxmltree::Document::parse_with_options(
        source,
        roxmltree::ParsingOptions {
            nodes_limit: MAX_SVG_NODES,
            ..Default::default()
        },
    )?;
    let root = xml.root_element().tag_name();
    ensure!(
        root.name() == "svg" && root.namespace() == Some(SVG_NAMESPACE),
        "Expected an SVG document."
    );
    Ok(xml)
}

#[cfg(any(target_os = "macos", test))]
fn has_animation(xml: &roxmltree::Document<'_>) -> bool {
    fn animation_style(css: &str) -> bool {
        let css = css.to_ascii_lowercase();
        css.contains("animation") || css.contains("@keyframes")
    }
    xml.descendants()
        .filter(|node| node.is_element() && node.tag_name().namespace() == Some(SVG_NAMESPACE))
        .any(|node| {
            matches!(
                node.tag_name().name(),
                "animate" | "animateColor" | "animateMotion" | "animateTransform" | "set"
            ) || node.attribute("style").is_some_and(animation_style)
                || (node.tag_name().name() == "style" && node.text().is_some_and(animation_style))
        })
}

fn options(allow_embedded_svg: bool, remaining_raster_bytes: Arc<AtomicU64>) -> Options<'static> {
    static SYSTEM_FONTS: LazyLock<Arc<fontdb::Database>> = LazyLock::new(|| {
        let mut fonts = fontdb::Database::new();
        fonts.load_system_fonts();
        Arc::new(fonts)
    });
    let select_font = FontResolver::default_font_selector();
    Options {
        default_size: Size::from_wh(300.0, 150.0).unwrap(),
        font_resolver: FontResolver {
            select_font: Box::new(move |font, fonts| {
                if fonts.is_empty() {
                    *fonts = SYSTEM_FONTS.clone();
                }
                select_font(font, fonts)
            }),
            select_fallback: FontResolver::default_fallback_selector(),
        },
        image_href_resolver: ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(move |mime, data, _| {
                if allow_embedded_svg && mime == "image/svg+xml" {
                    let xml = parse_svg(&data).ok()?;
                    Tree::from_xmltree(&xml, &options(false, remaining_raster_bytes.clone()))
                        .ok()
                        .map(ImageKind::SVG)
                } else {
                    embedded_raster(mime, data, &remaining_raster_bytes)
                }
            }),
        },
        ..Default::default()
    }
}

fn embedded_raster(mime: &str, data: Arc<Vec<u8>>, remaining: &AtomicU64) -> Option<ImageKind> {
    let expected = match mime {
        "image/png" => ImageFormat::Png,
        "image/jpeg" | "image/jpg" => ImageFormat::Jpeg,
        "image/gif" => ImageFormat::Gif,
        "image/webp" => ImageFormat::WebP,
        _ => return None,
    };
    if image::guess_format(&data).ok()? != expected {
        return None;
    }
    let mut reader = ImageReader::with_format(Cursor::new(data.as_slice()), expected);
    reader.limits(image_limits());
    let (width, height) = reader.into_dimensions().ok()?;
    let decoded_bytes = u64::from(width) * u64::from(height) * 4;
    remaining
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |bytes| {
            bytes.checked_sub(decoded_bytes)
        })
        .ok()?;
    Some(match expected {
        ImageFormat::Png => ImageKind::PNG(data),
        ImageFormat::Jpeg => ImageKind::JPEG(data),
        ImageFormat::Gif => ImageKind::GIF(data),
        ImageFormat::WebP => ImageKind::WEBP(data),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::DevicePixels;
    use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
    use percent_encoding::{NON_ALPHANUMERIC, percent_encode, utf8_percent_encode};

    #[test]
    fn identifies_css_and_smil_animation_in_images() {
        let svg = |contents: &str| {
            format!(r#"<svg xmlns="{SVG_NAMESPACE}" width="10" height="10">{contents}</svg>"#)
        };
        for contents in [
            r#"<rect width="10" height="10"><animate attributeName="fill" values="red;blue" dur="1s"/></rect>"#,
            r#"<style>@keyframes tint { to { fill: blue; } } rect { animation: tint 1s; }</style><rect width="10" height="10"/>"#,
            r#"<rect width="10" height="10" style="ANIMATION-NAME:tint"/>"#,
        ] {
            let source = svg(contents);
            assert!(has_animation(&parse_svg(source.as_bytes()).unwrap()));
            let full = decode(source.as_bytes(), None).unwrap();
            #[cfg(target_os = "macos")]
            assert_eq!(full.retained_source_bytes(), source.len());
            #[cfg(not(target_os = "macos"))]
            assert_eq!(full.retained_source_bytes(), 0);
            let thumb = decode(source.as_bytes(), Some((5, 5))).unwrap();
            assert_eq!(thumb.retained_source_bytes(), 0);
        }
        let source =
            svg(r#"<title>Animation diagram</title><rect width="10" height="10" fill="red"/>"#);
        assert!(!has_animation(&parse_svg(source.as_bytes()).unwrap()));
        assert_eq!(
            decode(source.as_bytes(), None)
                .unwrap()
                .retained_source_bytes(),
            0
        );
    }

    #[test]
    fn renders_intrinsic_size_and_preserves_translucent_color() {
        let source = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="2">
            <rect width="2" height="2" fill="blue" fill-opacity="0.5"/>
        </svg>"#;
        let image = decode(source, None).unwrap();
        assert_eq!(image.size(0).width, DevicePixels::from(4));
        assert_eq!(image.size(0).height, DevicePixels::from(2));
        let pixels = image.as_bytes(0).unwrap();
        assert_eq!(&pixels[..4], &[255, 0, 0, 128]);
        assert_eq!(&pixels[8..12], &[0, 0, 0, 0]);

        let wide = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8192" height="8">
            <rect width="8192" height="8" fill="red"/>
        </svg>"#;
        let image = decode(wide, None).unwrap();
        assert_eq!(image.size(0).width, DevicePixels::from(MAX_IMAGE_DIMENSION));
        assert_eq!(image.size(0).height, DevicePixels::from(4));
        assert_eq!(
            decode(source, Some((2, 1)))
                .unwrap()
                .as_bytes(0)
                .unwrap()
                .len(),
            8
        );
    }

    #[test]
    fn keeps_embedded_vectors_and_ignores_external_image_references() {
        let child = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1">
            <rect width="1" height="1" fill="blue"/>
        </svg>"#;
        let fixture = tempfile::Builder::new().suffix(".svg").tempfile().unwrap();
        std::fs::write(fixture.path(), child).unwrap();
        let payload = utf8_percent_encode(child, NON_ALPHANUMERIC);
        let source = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="3" height="1">
            <image x="0" width="1" height="1" href="{}"/>
            <image x="1" width="1" height="1" href="https://example.test/blue.svg"/>
            <image x="2" width="1" height="1" href="data:image/svg+xml,{payload}"/>
        </svg>"#,
            fixture.path().display()
        );
        let image = decode(source.as_bytes(), None).unwrap();
        assert_eq!(
            image.as_bytes(0),
            Some([0, 0, 0, 0, 0, 0, 0, 0, 255, 0, 0, 255].as_slice())
        );
    }

    #[test]
    fn renders_a_self_contained_raster_and_rejects_mismatched_mime() {
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(&[0, 255, 0, 255], 1, 1, ExtendedColorType::Rgba8)
            .unwrap();
        let data = percent_encode(&png, NON_ALPHANUMERIC);
        let source = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="1">
            <image width="1" height="1" href="data:image/png,{data}"/>
            <image x="1" width="1" height="1" href="data:image/jpeg,{data}"/>
        </svg>"#,
        );
        let image = decode(source.as_bytes(), None).unwrap();
        assert_eq!(
            image.as_bytes(0),
            Some([0, 255, 0, 255, 0, 0, 0, 0].as_slice())
        );
    }

    #[test]
    fn rejects_other_documents_and_svg_with_a_dtd() {
        assert!(decode(b"<html><body></body></html>", None).is_err());
        let with_dtd = br#"<!DOCTYPE svg [<!ENTITY size "8">]>
            <svg xmlns="http://www.w3.org/2000/svg" width="&size;" height="8"/>"#;
        assert!(decode(with_dtd, None).is_err());
    }
}
