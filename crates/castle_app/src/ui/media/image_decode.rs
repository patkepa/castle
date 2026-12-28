use std::{
    fs::File,
    io::{BufRead, BufReader, Cursor, Seek},
    path::Path,
    sync::Arc,
    time::Duration,
};

use anyhow::{Result, ensure};
use gpui::{App, Asset, ImageSource, ImgResourceLoader, RenderImage, Resource, Window};
use image::{
    AnimationDecoder, Frame, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage,
    codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder},
    metadata::LoopCount,
};

pub(in crate::ui) const MAX_IMAGE_DIMENSION: u32 = 4096;
const MAX_DECODED_BYTES: usize = 64 * 1024 * 1024;
const MAX_ANIMATION_FRAMES: usize = 2048;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

pub(in crate::ui) struct DecodedImage {
    frames: Vec<Arc<RenderImage>>,
    playback: Option<FinitePlayback>,
    #[cfg(target_os = "macos")]
    pub(super) svg: Option<Arc<[u8]>>,
}

struct FinitePlayback {
    frame_ends: Vec<Duration>,
    plays: u32,
}

impl FinitePlayback {
    fn frame_at(&self, elapsed: Duration) -> (usize, bool) {
        let cycle = self.frame_ends.last().unwrap().as_nanos();
        let elapsed = elapsed.as_nanos();
        if elapsed >= cycle * u128::from(self.plays) {
            return (self.frame_ends.len() - 1, false);
        }
        let phase = elapsed % cycle;
        (
            self.frame_ends
                .partition_point(|end| end.as_nanos() <= phase),
            true,
        )
    }
}

impl DecodedImage {
    pub(in crate::ui) fn buffered(image: Arc<RenderImage>) -> Arc<Self> {
        Arc::new(Self {
            frames: vec![image],
            playback: None,
            #[cfg(target_os = "macos")]
            svg: None,
        })
    }

    pub(in crate::ui) fn first(&self) -> &Arc<RenderImage> {
        &self.frames[0]
    }

    pub(in crate::ui) fn source(self: &Arc<Self>) -> ImageSource {
        if self.playback.is_none() {
            return self.first().clone().into();
        }
        let image = Arc::clone(self);
        ImageSource::from(move |window: &mut Window, cx: &mut App| {
            Some(Ok(image.frame_for_window(window, cx)))
        })
    }

    pub(in crate::ui) fn render_images(&self) -> &[Arc<RenderImage>] {
        &self.frames
    }

    #[cfg(target_os = "macos")]
    pub(super) fn animated_svg(image: Arc<RenderImage>, data: Arc<[u8]>) -> Arc<Self> {
        Arc::new(Self {
            frames: vec![image],
            playback: None,
            svg: Some(data),
        })
    }

    pub(in crate::ui) fn retained_source_bytes(&self) -> usize {
        #[cfg(target_os = "macos")]
        if let Some(svg) = &self.svg {
            return svg.len();
        }
        0
    }

    fn frame_for_window(&self, window: &mut Window, cx: &mut App) -> Arc<RenderImage> {
        let Some(playback) = self.playback.as_ref().filter(|_| !cx.reduce_motion()) else {
            return self.first().clone();
        };
        let first = self.first();
        let now = cx.background_executor().now();
        let started = window.use_keyed_state(("image-started", first.id.0), cx, |_, _| now);
        let (index, playing) = playback.frame_at(now.saturating_duration_since(*started.read(cx)));
        if playing && window.is_window_active() {
            window.request_animation_frame();
        }
        self.frames[index].clone()
    }
}

#[cfg(test)]
impl DecodedImage {
    pub(in crate::ui) fn frame_count(&self) -> usize {
        self.frames.iter().map(|frame| frame.frame_count()).sum()
    }

    fn image_at(&self, index: usize) -> (&RenderImage, usize) {
        if self.playback.is_some() {
            (&self.frames[index], 0)
        } else {
            (self.first(), index)
        }
    }

    pub(in crate::ui) fn as_bytes(&self, index: usize) -> Option<&[u8]> {
        let (image, index) = self.image_at(index);
        image.as_bytes(index)
    }

    pub(in crate::ui) fn size(&self, index: usize) -> gpui::Size<gpui::DevicePixels> {
        let (image, index) = self.image_at(index);
        image.size(index)
    }

    pub(in crate::ui) fn delay(&self, index: usize) -> image::Delay {
        let (image, index) = self.image_at(index);
        image.delay(index)
    }
}

pub(in crate::ui) fn decode_image(
    bytes: Vec<u8>,
    thumbnail: Option<(u32, u32)>,
) -> Result<Arc<DecodedImage>> {
    let Ok(format) = image::guess_format(&bytes) else {
        return super::svg::decode(&bytes, thumbnail);
    };
    let input = || Cursor::new(bytes.as_slice());
    if thumbnail.is_none() {
        match format {
            ImageFormat::Gif => return decode_gif(input()),
            ImageFormat::Png => {
                if let Some(image) = decode_png_animation(input(), image_limits())? {
                    return Ok(image);
                }
            }
            ImageFormat::WebP => {
                if let Some(image) = decode_webp_animation(input())? {
                    return Ok(image);
                }
            }
            _ => {}
        }
    }

    let mut reader = ImageReader::with_format(input(), format);
    reader.limits(image_limits());
    let decoded = reader.decode()?;
    let decoded = if let Some((width, height)) = thumbnail
        && (decoded.width() > width || decoded.height() > height)
    {
        decoded.thumbnail(width, height)
    } else {
        decoded
    };
    let mut pixels = decoded.into_rgba8();
    convert_to_bgra(&mut pixels);
    Ok(DecodedImage::buffered(Arc::new(RenderImage::new([
        Frame::new(pixels),
    ]))))
}

pub(in crate::ui) fn local_image_source(path: Arc<Path>) -> ImageSource {
    let animated_extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["png", "apng", "gif", "webp"]
                .iter()
                .any(|kind| extension.eq_ignore_ascii_case(kind))
        });
    if !animated_extension {
        return path.into();
    }

    let fallback = Resource::Path(path.clone());
    ImageSource::from(move |window: &mut Window, cx: &mut App| {
        match window.use_asset::<LocalAnimation>(&path, cx)? {
            Some(image) => Some(Ok(image.frame_for_window(window, cx))),
            None => window.use_asset::<ImgResourceLoader>(&fallback, cx),
        }
    })
}

struct LocalAnimation;

impl Asset for LocalAnimation {
    type Source = Arc<Path>;
    type Output = Option<Arc<DecodedImage>>;

    #[expect(
        clippy::manual_async_fn,
        reason = "The Send future cannot capture the app context"
    )]
    fn load(
        path: Self::Source,
        _: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        async move { read_local_animation(&path).ok().flatten() }
    }
}

fn read_local_animation(path: &Path) -> Result<Option<Arc<DecodedImage>>> {
    let mut file = BufReader::new(File::open(path)?);
    let header = file.fill_buf()?;
    if header.starts_with(PNG_SIGNATURE) {
        return decode_png_animation(file, image_limits());
    }
    if header.starts_with(b"GIF") {
        return decode_gif(file).map(Some);
    }
    if header.get(8..12) == Some(b"WEBP") {
        return decode_webp_animation(file);
    }
    Ok(None)
}

pub(in crate::ui) fn decode_png_animation<R: BufRead + Seek>(
    input: R,
    limits: Limits,
) -> Result<Option<Arc<DecodedImage>>> {
    let mut decoder = PngDecoder::with_limits(input, limits)?;
    if !decoder.is_apng()? {
        return Ok(None);
    }
    decoder.set_limits(image_limits())?;
    let decoder = decoder.apng()?;
    decode_counted_animation(decoder).map(Some)
}

pub(in crate::ui) fn decode_gif<R: BufRead + Seek>(mut input: R) -> Result<Arc<DecodedImage>> {
    let plays = match gif::DecodeOptions::new().read_info(&mut input)?.repeat() {
        gif::Repeat::Infinite => None,
        gif::Repeat::Finite(count) => Some(u32::from(count) + 1),
    };
    input.rewind()?;
    let mut decoder = GifDecoder::new(input)?;
    decoder.set_limits(image_limits())?;
    decode_animation(decoder.into_frames(), plays)
}

pub(in crate::ui) fn decode_webp_animation<R: BufRead + Seek>(
    input: R,
) -> Result<Option<Arc<DecodedImage>>> {
    let mut decoder = WebPDecoder::new(input)?;
    if !decoder.has_animation() {
        return Ok(None);
    }
    decoder.set_limits(image_limits())?;
    decode_counted_animation(decoder).map(Some)
}

fn decode_counted_animation<'a>(decoder: impl AnimationDecoder<'a>) -> Result<Arc<DecodedImage>> {
    let plays = match decoder.loop_count() {
        LoopCount::Infinite => None,
        LoopCount::Finite(plays) => Some(plays.get()),
    };
    decode_animation(decoder.into_frames(), plays)
}

pub(in crate::ui) fn image_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODED_BYTES as u64);
    limits
}

fn decode_animation(frames: image::Frames<'_>, plays: Option<u32>) -> Result<Arc<DecodedImage>> {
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
    let Some(plays) = plays.filter(|_| decoded.len() > 1) else {
        return Ok(DecodedImage::buffered(Arc::new(RenderImage::new(decoded))));
    };
    let mut end = Duration::ZERO;
    let frame_ends = decoded
        .iter()
        .map(|frame| {
            end += Duration::from(frame.delay()).max(Duration::from_millis(10));
            end
        })
        .collect();
    let frames = decoded
        .into_iter()
        .map(|frame| Arc::new(RenderImage::new([frame])))
        .collect();
    Ok(Arc::new(DecodedImage {
        frames,
        playback: Some(FinitePlayback { frame_ends, plays }),
        #[cfg(target_os = "macos")]
        svg: None,
    }))
}

pub(in crate::ui) fn convert_to_bgra(pixels: &mut RgbaImage) {
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, fs, io::Cursor, rc::Rc};

    #[test]
    fn reads_library_apng_frames_and_preserves_static_png_loading() {
        let dir = tempfile::tempdir().unwrap();
        let apng = include_bytes!("../../../tests/fixtures/two-frames.apng");
        for name in ["motion.apng", "motion.PNG"] {
            let path = dir.path().join(name);
            fs::write(&path, apng).unwrap();
            let image = read_local_animation(&path).unwrap().unwrap();
            assert_eq!(image.frame_count(), 2);
            assert_eq!(&image.as_bytes(1).unwrap()[..4], &[255, 0, 0, 255]);
            assert_eq!(Duration::from(image.delay(1)), Duration::from_millis(100));
        }
        let still = dir.path().join("still.png");
        image::RgbImage::new(1, 1).save(&still).unwrap();
        assert!(read_local_animation(&still).unwrap().is_none());
        fs::write(&still, b"not a PNG").unwrap();
        assert!(read_local_animation(&still).unwrap().is_none());
    }

    #[test]
    fn falls_back_to_a_still_when_an_animation_exceeds_the_frame_budget() {
        let frame = image::Frame::new(RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255])));
        let frames = image::Frames::new(Box::new(
            (0..=MAX_ANIMATION_FRAMES).map(move |_| Ok(frame.clone())),
        ));
        let image = decode_animation(frames, None).unwrap();
        assert_eq!(image.frame_count(), 1);
        assert_eq!(image.as_bytes(0), Some([3, 2, 1, 255].as_slice()));
    }

    #[gpui::test]
    fn finite_gif_repeats_once_then_holds_its_last_frame(cx: &mut gpui::TestAppContext) {
        use gpui::{Context, Render, img};
        use gpui_kit::test::TestWindowExt;
        use image::{
            Delay, Frame, Rgba,
            codecs::gif::{GifEncoder, Repeat},
        };

        struct TestImage {
            image: Arc<DecodedImage>,
            rendered: Rc<Cell<usize>>,
        }

        impl Render for TestImage {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl gpui::IntoElement {
                let image = self.image.clone();
                let rendered = self.rendered.clone();
                img(ImageSource::from(
                    move |window: &mut Window, cx: &mut App| {
                        let frame = image.frame_for_window(window, cx);
                        rendered.set(frame.id.0);
                        Some(Ok(frame))
                    },
                ))
            }
        }

        let frame = |color| {
            Frame::from_parts(
                RgbaImage::from_pixel(1, 1, Rgba(color)),
                0,
                0,
                Delay::from_numer_denom_ms(100, 1),
            )
        };
        let mut encoded = Vec::new();
        {
            let mut gif = GifEncoder::new(&mut encoded);
            gif.set_repeat(Repeat::Finite(1)).unwrap();
            gif.encode_frames([frame([255, 0, 0, 255]), frame([0, 0, 255, 255])])
                .unwrap();
        }
        let image = decode_gif(Cursor::new(encoded)).unwrap();
        let first = image.first().id.0;
        let last = image.render_images()[1].id.0;
        let playback = image.playback.as_ref().unwrap();
        assert_eq!(playback.plays, 2);
        assert_eq!(playback.frame_at(Duration::from_millis(450)), (1, false));

        let rendered = Rc::new(Cell::new(0));
        let clock = cx.executor().clone();
        let (_, cx) = cx.add_window_view(|_, _| TestImage {
            image,
            rendered: rendered.clone(),
        });
        for expected in [first, last, first, last, last, last] {
            cx.update(|window, cx| window.render_frame(cx));
            assert_eq!(rendered.get(), expected);
            clock.advance_clock(Duration::from_millis(100));
        }
    }
}
