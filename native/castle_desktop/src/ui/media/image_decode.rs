use std::{
    fs::File,
    io::{BufRead, BufReader, Seek},
    path::Path,
    sync::Arc,
};

use anyhow::{Result, ensure};
use gpui::{App, Asset, ImageSource, ImgResourceLoader, RenderImage, Resource, Window};
use image::{AnimationDecoder, ImageDecoder, Limits, RgbaImage, codecs::png::PngDecoder};

pub(in crate::ui) const MAX_IMAGE_DIMENSION: u32 = 4096;
const MAX_DECODED_BYTES: usize = 64 * 1024 * 1024;
const MAX_ANIMATION_FRAMES: usize = 2048;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

pub(in crate::ui) fn local_image_source(path: Arc<Path>) -> ImageSource {
    let png_extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("png") || extension.eq_ignore_ascii_case("apng")
        });
    if !png_extension {
        return path.into();
    }

    let fallback = Resource::Path(path.clone());
    ImageSource::from(move |window: &mut Window, cx: &mut App| {
        match window.use_asset::<LocalPngAnimation>(&path, cx)? {
            Some(image) => Some(Ok(image)),
            None => window.use_asset::<ImgResourceLoader>(&fallback, cx),
        }
    })
}

struct LocalPngAnimation;

impl Asset for LocalPngAnimation {
    type Source = Arc<Path>;
    type Output = Option<Arc<RenderImage>>;

    #[expect(
        clippy::manual_async_fn,
        reason = "The Send future cannot capture the app context"
    )]
    fn load(
        path: Self::Source,
        _: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        async move { read_local_png_animation(&path).ok().flatten() }
    }
}

fn read_local_png_animation(path: &Path) -> Result<Option<Arc<RenderImage>>> {
    let mut file = BufReader::new(File::open(path)?);
    if !file.fill_buf()?.starts_with(PNG_SIGNATURE) {
        return Ok(None);
    }
    decode_png_animation(file, Limits::default())
}

pub(in crate::ui) fn decode_png_animation<R: BufRead + Seek>(
    input: R,
    limits: Limits,
) -> Result<Option<Arc<RenderImage>>> {
    let mut decoder = PngDecoder::with_limits(input, limits)?;
    if !decoder.is_apng()? {
        return Ok(None);
    }
    decoder.set_limits(image_limits())?;
    Ok(Some(decode_animation(decoder.apng()?.into_frames())?))
}

pub(in crate::ui) fn image_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODED_BYTES as u64);
    limits
}

pub(in crate::ui) fn decode_animation(frames: image::Frames<'_>) -> Result<Arc<RenderImage>> {
    let mut decoded = Vec::new();
    let mut bytes = 0;
    for frame in frames {
        let mut frame = frame?;
        bytes += frame.buffer().as_raw().len();
        if bytes > MAX_DECODED_BYTES || decoded.len() == MAX_ANIMATION_FRAMES {
            decoded.truncate(1);
            break;
        }
        convert_to_bgra(frame.buffer_mut());
        decoded.push(frame);
    }
    ensure!(
        !decoded.is_empty(),
        "The image contains no decodable frames."
    );
    Ok(Arc::new(RenderImage::new(decoded)))
}

pub(in crate::ui) fn convert_to_bgra(pixels: &mut RgbaImage) {
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::Duration};

    #[test]
    fn reads_library_apng_frames_and_preserves_static_png_loading() {
        let dir = tempfile::tempdir().unwrap();
        let apng = include_bytes!("../../../tests/fixtures/two-frames.apng");
        for name in ["motion.apng", "motion.PNG"] {
            let path = dir.path().join(name);
            fs::write(&path, apng).unwrap();
            let image = read_local_png_animation(&path).unwrap().unwrap();
            assert_eq!(image.frame_count(), 2);
            assert_eq!(&image.as_bytes(1).unwrap()[..4], &[255, 0, 0, 255]);
            assert_eq!(Duration::from(image.delay(1)), Duration::from_millis(100));
        }
        let still = dir.path().join("still.png");
        image::RgbImage::new(1, 1).save(&still).unwrap();
        assert!(read_local_png_animation(&still).unwrap().is_none());
        fs::write(&still, b"not a PNG").unwrap();
        assert!(read_local_png_animation(&still).unwrap().is_none());
    }

    #[test]
    fn falls_back_to_a_still_when_an_animation_exceeds_the_frame_budget() {
        let frame = image::Frame::new(RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255])));
        let frames = image::Frames::new(Box::new(
            (0..=MAX_ANIMATION_FRAMES).map(move |_| Ok(frame.clone())),
        ));
        let image = decode_animation(frames).unwrap();
        assert_eq!(image.frame_count(), 1);
        assert_eq!(image.as_bytes(0), Some([3, 2, 1, 255].as_slice()));
    }
}
