use std::sync::{Arc, LazyLock};

use anyhow::{Context, Result, ensure};
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::{FontResolver, ImageHrefResolver, ImageKind, Options, Size, Tree, fontdb, roxmltree},
};

use crate::ui::media::image_decode::MAX_IMAGE_DIMENSION;

const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";
const MAX_SVG_NODES: u32 = 100_000;

pub(super) fn decode(bytes: &[u8], thumbnail: Option<(u32, u32)>) -> Result<Arc<RenderImage>> {
    let tree = parse(bytes, &options(true))?;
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
    Ok(Arc::new(RenderImage::new([Frame::new(frame)])))
}

fn parse(bytes: &[u8], options: &Options<'_>) -> Result<Tree> {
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
    Ok(Tree::from_xmltree(&xml, options)?)
}

fn options(allow_embedded_svg: bool) -> Options<'static> {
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
                    parse(&data, &options(false)).ok().map(ImageKind::SVG)
                } else {
                    None
                }
            }),
        },
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::DevicePixels;
    use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};

    #[test]
    fn renders_intrinsic_size_and_preserves_translucent_color() {
        let source = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="2">
            <rect width="2" height="2" fill="blue" fill-opacity="0.5"/>
        </svg>"#;
        let image = super::super::decode_image(source.to_vec(), None).unwrap();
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
    fn rejects_other_documents_and_svg_with_a_dtd() {
        assert!(decode(b"<html><body></body></html>", None).is_err());
        let with_dtd = br#"<!DOCTYPE svg [<!ENTITY size "8">]>
            <svg xmlns="http://www.w3.org/2000/svg" width="&size;" height="8"/>"#;
        assert!(decode(with_dtd, None).is_err());
    }
}
