pub(super) mod clipboard;
pub(super) mod image_decode;
pub(super) mod markdown_image;
pub(super) mod svg;
#[cfg(target_os = "macos")]
mod svg_animation;
#[cfg(target_os = "macos")]
pub(super) mod web_snapshot;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
pub(super) mod webview;

use std::{collections::HashMap, path::Path, sync::LazyLock};

use regex::Regex;
use url::Url;

static INLINE_URLS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)https?://[^\s<>"']+"#).unwrap());

pub(super) fn web_url(candidate: &str) -> Option<Url> {
    let candidate = candidate.trim();
    if candidate.contains(char::is_whitespace) {
        return None;
    }
    let url = Url::parse(candidate).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.has_host()).then_some(url)
}

fn youtube_video_id(url: &Url) -> Option<String> {
    let host = url.host_str()?;
    let mut segments = url.path_segments()?.filter(|part| !part.is_empty());
    let first = segments.next();
    let video_id = match host {
        "youtu.be" | "www.youtu.be" => first?.to_owned(),
        "youtube.com"
        | "www.youtube.com"
        | "m.youtube.com"
        | "music.youtube.com"
        | "youtube-nocookie.com"
        | "www.youtube-nocookie.com" => {
            if url.path() == "/watch" {
                url.query_pairs()
                    .find(|(key, _)| key == "v")?
                    .1
                    .into_owned()
            } else if matches!(first, Some("embed" | "shorts" | "live")) {
                segments.next()?.to_owned()
            } else {
                return None;
            }
        }
        _ => return None,
    };
    (video_id.len() == 11 && video_id.bytes().all(is_video_key)).then_some(video_id)
}

fn is_video_key(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum VideoKind {
    YouTube(String),
    Direct,
    Embed(Url),
}

impl VideoKind {
    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::YouTube(_) => "YouTube",
            Self::Direct => "Direct video",
            Self::Embed(_) => "Video",
        }
    }

    pub(super) fn provider_url(&self, resume: u64) -> Option<Url> {
        match self {
            Self::YouTube(id) => {
                let mut url = Url::parse("https://www.youtube-nocookie.com/embed/").ok()?;
                url.path_segments_mut().ok()?.pop_if_empty().push(id);
                url.query_pairs_mut()
                    .append_pair("enablejsapi", "1")
                    .append_pair("playsinline", "1");
                if resume > 0 {
                    url.query_pairs_mut()
                        .append_pair("start", &resume.to_string());
                }
                Some(url)
            }
            Self::Embed(url) => Some(url.clone()),
            Self::Direct => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct PlayableVideo {
    pub(super) url: Url,
    pub(super) kind: VideoKind,
}

impl PlayableVideo {
    fn from_url(url: Url) -> Option<Self> {
        let kind = if let Some(video) = youtube_video_id(&url) {
            VideoKind::YouTube(video)
        } else if is_video_path(url.path()) {
            VideoKind::Direct
        } else {
            VideoKind::Embed(embed_url(&url)?)
        };
        Some(Self { url, kind })
    }

    pub(super) fn key(&self) -> String {
        match &self.kind {
            VideoKind::YouTube(id) => format!("youtube:{id}"),
            VideoKind::Direct => format!("file:{}", self.url),
            VideoKind::Embed(_) => format!("embed:{}", self.url),
        }
    }
}

fn embed_url(url: &Url) -> Option<Url> {
    if url.path() == "/view_video.php"
        && let Some((_, key)) = url.query_pairs().find(|(key, _)| key == "viewkey")
        && !key.is_empty()
        && key.bytes().all(is_video_key)
    {
        return url.join(&format!("/embed/{key}")).ok();
    }
    (url.host_str()?.starts_with("player.")
        || url.path_segments()?.any(|segment| segment == "embed"))
    .then(|| url.clone())
}

fn extension(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn is_video_path(path: &str) -> bool {
    matches!(
        extension(path).as_str(),
        "m3u8" | "m4v" | "mov" | "mp4" | "ogg" | "ogv" | "webm" | "mkv"
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum NoteAssetKind {
    Image,
    Audio,
    Video,
    Document,
}

impl NoteAssetKind {
    pub(super) fn from_path(path: &str) -> Option<Self> {
        Some(match extension(path).as_str() {
            "png" | "apng" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "avif" => Self::Image,
            "mp3" | "wav" | "m4a" | "aac" | "opus" | "flac" => Self::Audio,
            "pdf" => Self::Document,
            _ if is_video_path(path) => Self::Video,
            _ => return None,
        })
    }

    pub(super) fn open_label(self) -> &'static str {
        match self {
            Self::Image => "Open image",
            Self::Audio => "Open audio",
            Self::Video => "Open video",
            Self::Document => "Open PDF",
        }
    }
}

pub(super) fn find_playable_videos(text: &str) -> Vec<PlayableVideo> {
    let mut videos = Vec::new();
    let mut indexes = HashMap::new();
    for token in INLINE_URLS.find_iter(text) {
        let source = token
            .as_str()
            .trim_end_matches([')', ',', '.', ';', '!', '?', ']']);
        if let Some(video) = web_url(source).and_then(PlayableVideo::from_url) {
            let key = video.key();
            if let Some(&index) = indexes.get(&key) {
                videos[index] = video;
            } else {
                indexes.insert(key, videos.len());
                videos.push(video);
            }
        }
    }
    videos
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_reference_video_sources_and_deduplicates_by_provider_id() {
        let videos = find_playable_videos(
            "https://youtu.be/fNk_zzaMoSs and https://www.youtube.com/watch?v=fNk_zzaMoSs&t=30, \
             https://cdn.example.com/Talk.MP4?download=1); https://player.example.com/video/1 \
             https://example.com/view_video.php?viewkey=test-value. \
             https://youtube.com.example.org/watch?v=fNk_zzaMoSs",
        );
        assert_eq!(videos.len(), 4);
        assert!(matches!(&videos[0].kind, VideoKind::YouTube(id) if id == "fNk_zzaMoSs"));
        assert_eq!(videos[0].url.host_str(), Some("www.youtube.com"));
        assert_eq!(videos[1].kind, VideoKind::Direct);
        assert_eq!(videos[1].url.path(), "/Talk.MP4");
        assert!(matches!(&videos[2].kind, VideoKind::Embed(url) if url.path() == "/video/1"));
        assert!(
            matches!(&videos[3].kind, VideoKind::Embed(url) if url.path() == "/embed/test-value")
        );
    }

    #[test]
    fn rejects_non_web_and_invalid_provider_sources() {
        assert!(find_playable_videos("file:///private/movie.mp4 javascript:movie.mp4").is_empty());
        assert!(
            find_playable_videos("https://example.com/view_video.php?viewkey=%2Fescape").is_empty()
        );
    }

    #[test]
    fn resolves_inline_provider_urls_without_reusing_the_watch_page() {
        let videos = find_playable_videos(
            "https://youtu.be/fNk_zzaMoSs?t=23 https://player.example.com/video/1?token=abc \
             https://cdn.example.com/video.mp4",
        );
        assert_eq!(
            videos[0].kind.provider_url(23).unwrap().as_str(),
            "https://www.youtube-nocookie.com/embed/fNk_zzaMoSs?enablejsapi=1&playsinline=1&start=23"
        );
        assert_eq!(
            videos[1].kind.provider_url(23).as_ref(),
            Some(&videos[1].url)
        );
        assert!(videos[2].kind.provider_url(23).is_none());
        assert!(
            videos[0]
                .kind
                .provider_url(0)
                .unwrap()
                .query_pairs()
                .all(|(key, _)| key != "start")
        );
    }
}
