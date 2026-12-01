mod svg;

use std::{
    collections::HashMap,
    io::{Cursor, Read},
    net::IpAddr,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use gpui::RenderImage;
use image::{
    AnimationDecoder, Frame, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage,
    codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder},
};
use regex::Regex;
use ureq::{
    Agent, Body,
    config::Config,
    http::{Response, Uri, header},
    unversioned::{
        resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
        transport::{DefaultConnector, NextTimeout},
    },
};
use url::{Host, Url};

const MAX_HTML: usize = 512 * 1024;
const MAX_IMAGE: u64 = 6 * 1024 * 1024;
const MAX_IMAGE_DIMENSION: u32 = 4096;
const MAX_DECODED_BYTES: usize = 64 * 1024 * 1024;
const MAX_ANIMATION_FRAMES: usize = 2048;
const POSTER_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_REDIRECTS: usize = 4;
const POSTER_KEYS: [&str; 4] = [
    "og:image",
    "og:image:secure_url",
    "twitter:image",
    "twitter:image:src",
];

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) enum PosterSource {
    YouTube(String),
    Provider(Url),
    Picture(Url),
}

impl PosterSource {
    pub(super) fn for_picture(source: &str) -> Option<Self> {
        let mut url = Url::parse(source).ok()?;
        if !allowed_url(&url) {
            return None;
        }
        url.set_fragment(None);
        Some(Self::Picture(url))
    }

    pub(super) fn load(self) -> Result<Option<Arc<RenderImage>>> {
        let deadline = Instant::now() + POSTER_TIMEOUT;
        let (url, thumbnail) = match self {
            Self::Picture(url) => (url, None),
            Self::YouTube(id) => (
                Url::parse(&format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"))?,
                Some((720, 432)),
            ),
            Self::Provider(url) => {
                let (url, mut response) =
                    fetch_public(url, "text/html,application/xhtml+xml", deadline)?;
                let content_type = response
                    .headers()
                    .get(header::CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or_default();
                if !content_type.to_ascii_lowercase().starts_with("text/html") {
                    return Ok(None);
                }
                let html = read_head(response.body_mut().as_reader())?;
                let Some(image) = extract_poster(&String::from_utf8_lossy(&html), &url) else {
                    return Ok(None);
                };
                (image, Some((720, 432)))
            }
        };
        let (_, mut response) = fetch_public(
            url,
            "image/png,image/jpeg,image/webp,image/svg+xml,image/*;q=0.8",
            deadline,
        )?;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_IMAGE)
            .read_to_vec()?;
        decode_image(bytes, thumbnail).map(Some)
    }
}

fn read_head(mut reader: impl Read) -> Result<Vec<u8>> {
    let mut html = Vec::new();
    let mut buffer = [0; 4096];
    while html.len() < MAX_HTML {
        let remaining = (MAX_HTML - html.len()).min(buffer.len());
        let read = reader.read(&mut buffer[..remaining])?;
        if read == 0 {
            break;
        }
        let from = html.len().saturating_sub(6);
        html.extend_from_slice(&buffer[..read]);
        if let Some(position) = html[from..]
            .windows(6)
            .position(|part| part.eq_ignore_ascii_case(b"</head"))
        {
            html.truncate(from + position);
            break;
        }
    }
    Ok(html)
}

fn extract_poster(html: &str, page: &Url) -> Option<Url> {
    static METAS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?is)<meta\b(?:[^>"']|"[^"]*"|'[^']*')*>"#).unwrap());
    static ATTRIBUTES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?s)([^\s=/>]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#).unwrap()
    });
    let mut candidates = HashMap::new();
    for tag in METAS.find_iter(html) {
        let attributes: HashMap<_, _> = ATTRIBUTES
            .captures_iter(tag.as_str())
            .filter_map(|attribute| {
                let key = attribute[1].to_ascii_lowercase();
                let value = (2..=4).find_map(|index| attribute.get(index))?.as_str();
                Some((key, decode_entities(value)))
            })
            .collect();
        if let Some(key) = attributes
            .get("property")
            .or_else(|| attributes.get("name"))
            && let Some(content) = attributes.get("content").filter(|value| !value.is_empty())
        {
            let key = key.to_ascii_lowercase();
            if POSTER_KEYS.contains(&key.as_str()) {
                candidates.entry(key).or_insert_with(|| content.clone());
            }
        }
    }
    POSTER_KEYS.iter().find_map(|key| {
        let value = candidates.get(*key)?;
        let url = page.join(value).ok()?;
        allowed_url(&url).then_some(url)
    })
}

fn decode_entities(value: &str) -> String {
    static ENTITIES: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)&(?:amp|apos|gt|lt|quot|#39);").unwrap());
    ENTITIES
        .replace_all(value, |entity: &regex::Captures<'_>| {
            match entity[0].to_ascii_lowercase().as_str() {
                "&amp;" => "&",
                "&apos;" | "&#39;" => "'",
                "&gt;" => ">",
                "&lt;" => "<",
                _ => "\"",
            }
        })
        .into_owned()
}

fn decode_image(bytes: Vec<u8>, thumbnail: Option<(u32, u32)>) -> Result<Arc<RenderImage>> {
    let Ok(format) = image::guess_format(&bytes) else {
        return svg::decode(&bytes, thumbnail);
    };
    let input = || Cursor::new(bytes.as_slice());
    if thumbnail.is_none() {
        match format {
            ImageFormat::Gif => {
                let mut decoder = GifDecoder::new(input())?;
                decoder.set_limits(image_limits())?;
                return decode_animation(decoder.into_frames());
            }
            ImageFormat::Png => {
                let decoder = PngDecoder::with_limits(input(), image_limits())?;
                if decoder.is_apng()? {
                    return decode_animation(decoder.apng()?.into_frames());
                }
            }
            ImageFormat::WebP => {
                let mut decoder = WebPDecoder::new(input())?;
                if decoder.has_animation() {
                    decoder.set_limits(image_limits())?;
                    return decode_animation(decoder.into_frames());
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
    Ok(Arc::new(RenderImage::new([Frame::new(pixels)])))
}

fn image_limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODED_BYTES as u64);
    limits
}

fn decode_animation(frames: image::Frames<'_>) -> Result<Arc<RenderImage>> {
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

fn convert_to_bgra(pixels: &mut RgbaImage) {
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
}

fn fetch_public(mut url: Url, accept: &str, deadline: Instant) -> Result<(Url, Response<Body>)> {
    static CLIENT: LazyLock<Agent> = LazyLock::new(|| {
        let config = Config::builder()
            .https_only(true)
            .max_redirects(0)
            .http_status_as_error(false)
            .proxy(None)
            .user_agent(concat!("CastleDesktop/", env!("CARGO_PKG_VERSION")))
            .build();
        Agent::with_parts(
            config,
            DefaultConnector::default(),
            PublicResolver::default(),
        )
    });
    for _ in 0..=MAX_REDIRECTS {
        ensure!(
            allowed_url(&url),
            "Invalid remote image or preview address."
        );
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .context("Remote image or preview request timed out.")?;
        let response = CLIENT
            .get(url.as_str())
            .header(header::ACCEPT, accept)
            .config()
            .timeout_global(Some(remaining))
            .build()
            .call()?;
        if response.status().is_redirection() {
            let target = response
                .headers()
                .get(header::LOCATION)
                .context("The remote image or preview redirect is missing a location.")?
                .to_str()?;
            url = url.join(target)?;
        } else {
            ensure!(
                response.status().is_success(),
                "Remote image or preview request returned {}.",
                response.status()
            );
            return Ok((url, response));
        }
    }
    bail!("Too many remote image or preview redirects.")
}

fn allowed_url(url: &Url) -> bool {
    if url.scheme() != "https"
        || url.as_str().len() > 4096
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return false;
    }
    match url.host() {
        Some(Host::Domain(host)) => {
            let host = host.trim_end_matches('.');
            host.contains('.') && !host.ends_with(".localhost") && !host.ends_with(".local")
        }
        Some(Host::Ipv4(address)) => public_address(IpAddr::V4(address)),
        _ => false,
    }
}

#[derive(Debug, Default)]
struct PublicResolver(DefaultResolver);

impl Resolver for PublicResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let resolved = self.0.resolve(uri, config, timeout)?;
        let mut public = self.empty();
        for address in resolved
            .iter()
            .filter(|address| public_address(address.ip()))
        {
            public.push(*address);
        }
        if public.is_empty() {
            Err(ureq::Error::HostNotFound)
        } else {
            Ok(public)
        }
    }
}

fn public_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            let [first, second, third, _] = address.octets();
            first > 0
                && first < 224
                && !address.is_private()
                && !address.is_loopback()
                && !address.is_link_local()
                && !address.is_documentation()
                && !(first == 100 && (64..=127).contains(&second))
                && !(first == 198 && matches!(second, 18 | 19))
                && !(first == 192 && second == 0 && third == 0)
        }
        IpAddr::V6(address) => {
            if let Some(mapped) = address.to_ipv4_mapped() {
                return public_address(IpAddr::V4(mapped));
            }
            let [prefix, next, ..] = address.segments();
            // The currently assigned public IPv6 unicast space excludes local and transition ranges.
            (prefix & 0xe000) == 0x2000
                && prefix != 0x2002
                && !(prefix == 0x2001 && (next < 0x0200 || next == 0x0db8))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_reference_metadata_and_uses_the_first_safe_preferred_image() {
        let page = Url::parse("https://video.example.com/watch/123").unwrap();
        let html = r#"<html><head>
            <meta content="/images/poster.jpg?size=large&amp;frame=4" property="og:image">
            <meta property='og:image' content='https://cdn.example.com/ignored.jpg'>
            <meta name="twitter:image" content=https://cdn.example.com/fallback.jpg>
            </head></html>"#;
        assert_eq!(
            extract_poster(html, &page).unwrap().as_str(),
            "https://video.example.com/images/poster.jpg?size=large&frame=4"
        );
        let blocked = r#"<meta property="og:image" content="https://127.0.0.1/local.jpg">
            <meta name="twitter:image:src" content="https://cdn.example.com/fallback.jpg">"#;
        assert_eq!(
            extract_poster(blocked, &page).unwrap().as_str(),
            "https://cdn.example.com/fallback.jpg"
        );
    }

    #[test]
    fn accepts_public_https_and_filters_private_dns_answers_and_candidates() {
        for source in [
            "http://video.example.com/poster.jpg",
            "https://localhost./poster.jpg",
            "https://127.1/poster.jpg",
            "https://10.2.3.4/poster.jpg",
            "https://[::1]/poster.jpg",
            "https://user:password@video.example.com/poster.jpg",
            "https://camera.local./poster.png",
        ] {
            assert!(!allowed_url(&Url::parse(source).unwrap()), "{source}");
        }
        for source in [
            "127.0.0.1",
            "169.254.169.254",
            "100.100.100.200",
            "10.0.0.4",
            "::ffff:192.168.10.1",
            "fc00::83",
            "fe80::3",
            "2001:db8::1",
        ] {
            assert!(!public_address(source.parse().unwrap()), "{source}");
        }
        assert!(allowed_url(
            &Url::parse("https://video.example.com/watch/123").unwrap()
        ));
        assert!(public_address("8.8.8.8".parse().unwrap()));
        assert!(public_address("2606:4700:4700::1111".parse().unwrap()));
    }

    #[test]
    fn markdown_images_use_public_https_and_keep_their_intrinsic_size() {
        assert_eq!(
            PosterSource::for_picture("https://cdn.example.com/map.jpg#fragment"),
            Some(PosterSource::Picture(
                "https://cdn.example.com/map.jpg".parse().unwrap()
            )),
        );
        for source in [
            "http://cdn.example.com/map.png",
            "https://127.0.0.1/map.png",
            "https://reader:password@cdn.example.com/map.png",
            "data:image/png;base64,",
        ] {
            assert!(PosterSource::for_picture(source).is_none());
        }

        let fixture = image::RgbaImage::new(900, 2);
        let mut png = Cursor::new(Vec::new());
        fixture.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let bytes = png.into_inner();
        let picture = decode_image(bytes.clone(), None).unwrap();
        let poster = decode_image(bytes, Some((720, 432))).unwrap();
        assert_eq!(picture.as_bytes(0).unwrap().len(), 900 * 2 * 4);
        assert_eq!(poster.size(0).width, gpui::DevicePixels::from(720));
    }

    #[test]
    fn keeps_frame_delays_and_pixels_for_markdown_animations() {
        let mut gif = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut gif);
            encoder
                .set_repeat(image::codecs::gif::Repeat::Infinite)
                .unwrap();
            for (rgba, milliseconds) in [([255, 0, 0, 255], 80), ([0, 0, 255, 255], 140)] {
                encoder
                    .encode_frame(Frame::from_parts(
                        RgbaImage::from_pixel(2, 2, image::Rgba(rgba)),
                        0,
                        0,
                        image::Delay::from_numer_denom_ms(milliseconds, 1),
                    ))
                    .unwrap();
            }
        }
        let apng = include_bytes!("../../../tests/fixtures/two-frames.apng");
        let webp = include_bytes!("../../../tests/fixtures/two-frames.webp");
        for (format, encoded, delays) in [
            ("GIF", gif.as_slice(), [80, 140]),
            ("APNG", apng.as_slice(), [100, 100]),
            ("WebP", webp.as_slice(), [80, 140]),
        ] {
            let image = decode_image(encoded.to_vec(), None).unwrap();
            assert_eq!(image.frame_count(), 2, "{format}");
            assert_eq!(
                &image.as_bytes(0).unwrap()[..4],
                &[0, 0, 255, 255],
                "{format}"
            );
            assert_eq!(
                &image.as_bytes(1).unwrap()[..4],
                &[255, 0, 0, 255],
                "{format}"
            );
            for (index, milliseconds) in delays.into_iter().enumerate() {
                assert_eq!(
                    Duration::from(image.delay(index)),
                    Duration::from_millis(milliseconds),
                    "{format} frame {index}"
                );
            }
            assert_eq!(
                decode_image(encoded.to_vec(), Some((720, 432)))
                    .unwrap()
                    .frame_count(),
                1
            );
        }
    }

    #[test]
    fn falls_back_to_a_still_when_an_animation_exceeds_the_frame_budget() {
        let frame = Frame::new(RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255])));
        let frames = image::Frames::new(Box::new(
            (0..=MAX_ANIMATION_FRAMES).map(move |_| Ok(frame.clone())),
        ));
        let image = decode_animation(frames).unwrap();
        assert_eq!(image.frame_count(), 1);
        assert_eq!(image.as_bytes(0), Some([3, 2, 1, 255].as_slice()));
    }

    #[test]
    fn stops_at_the_head_and_decodes_a_bounded_bgra_image() {
        let mut html = vec![b' '; 4094];
        html.extend_from_slice(b"</HEAD><body>This text is ignored.</body>");
        assert_eq!(read_head(Cursor::new(html)).unwrap().len(), 4094);
        let fixture = image::RgbaImage::from_pixel(1, 1, image::Rgba([1, 2, 3, 255]));
        let mut png = Cursor::new(Vec::new());
        fixture.write_to(&mut png, image::ImageFormat::Png).unwrap();
        assert_eq!(
            decode_image(png.into_inner(), Some((720, 432)))
                .unwrap()
                .as_bytes(0),
            Some([3, 2, 1, 255].as_slice())
        );
        assert!(decode_image(b"<html>not an image</html>".to_vec(), None).is_err());
    }
}
