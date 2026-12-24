//! Image-capable paste targets share the same clipboard and attachment handling.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::Result;
use gpui::{App, ClipboardEntry, Image, ImageFormat};

use super::NoteAssetKind;

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;

pub(in crate::ui) enum Source {
    File(PathBuf),
    Clipboard(Image),
}

pub(in crate::ui) fn is_image(path: &Path) -> bool {
    path.to_str().and_then(NoteAssetKind::from_path) == Some(NoteAssetKind::Image)
}

impl Source {
    /// Keep a clipboard file alive until the project has copied its contents.
    /// Call on the background executor, as TIFF and bitmap data need encoding.
    pub(in crate::ui) fn import(
        self,
        add: impl FnOnce(PathBuf) -> Result<String>,
    ) -> Result<String> {
        let image = match self {
            Self::File(path) => return add(path),
            Self::Clipboard(image) => image,
        };
        let original = matches!(
            image.format(),
            ImageFormat::Png
                | ImageFormat::Jpeg
                | ImageFormat::Gif
                | ImageFormat::Webp
                | ImageFormat::Svg
        );
        let extension = if original {
            image.format().extension()
        } else {
            "png"
        };
        let mut file = tempfile::Builder::new()
            .prefix("image-")
            .suffix(&format!(".{extension}"))
            .tempfile()?;
        if original {
            file.write_all(image.bytes())?;
        } else {
            image::load_from_memory(image.bytes())?.write_to(&mut file, image::ImageFormat::Png)?;
        }
        add(file.path().to_owned())
    }
}

pub(in crate::ui) enum Paste {
    Images(Vec<Source>),
    Text(String),
}

pub(in crate::ui) fn read(cx: &App, allow_images: bool) -> Option<Paste> {
    // GPUI's Mac backend returns just the string when a browser supplies both
    // a URL and image bytes. Its iOS backend only reads strings. Never consult
    // the system pasteboard when GPUI is using its isolated test clipboard.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    if allow_images
        && !cx.is_test()
        && let Some(image) = apple::image()
    {
        return Some(Paste::Images(vec![Source::Clipboard(image)]));
    }

    let item = cx.read_from_clipboard()?;
    let text = item.text();
    if allow_images {
        for entry in item.into_entries() {
            let sources = match entry {
                ClipboardEntry::Image(image) => vec![Source::Clipboard(image)],
                ClipboardEntry::ExternalPaths(files) => files
                    .paths()
                    .iter()
                    .filter(|path| is_image(path))
                    .cloned()
                    .map(Source::File)
                    .collect(),
                ClipboardEntry::String(_) => continue,
            };
            if !sources.is_empty() {
                return Some(Paste::Images(sources));
            }
        }
    }
    text.map(Paste::Text)
}
