use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use unicode_normalization::UnicodeNormalization;

use crate::source_storage::{assert_contained, sync_directory};

const MAX_BYTES: u64 = 50 * 1024 * 1024;
const TEMP_PREFIX: &str = ".castle-media-";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasMediaKind {
    Image,
    Pdf,
    Model,
}

#[derive(Clone, Copy)]
enum MediaFormat {
    Png,
    Jpeg,
    Gif,
    Webp,
    Pdf,
    Glb,
    Obj,
}

impl MediaFormat {
    fn from_path(path: &Path) -> Option<(Self, String)> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        let format = match extension.as_str() {
            "png" => Self::Png,
            "jpg" | "jpeg" => Self::Jpeg,
            "gif" => Self::Gif,
            "webp" => Self::Webp,
            "glb" => Self::Glb,
            "obj" => Self::Obj,
            "pdf" => Self::Pdf,
            _ => return None,
        };
        Some((format, extension))
    }

    fn kind(self) -> CanvasMediaKind {
        match self {
            Self::Glb | Self::Obj => CanvasMediaKind::Model,
            Self::Pdf => CanvasMediaKind::Pdf,
            _ => CanvasMediaKind::Image,
        }
    }

    fn matches(self, bytes: &[u8]) -> bool {
        match self {
            Self::Png => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            Self::Jpeg => bytes.starts_with(b"\xff\xd8\xff"),
            Self::Gif => bytes.starts_with(b"GIF8"),
            Self::Webp => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"),
            Self::Glb => {
                bytes.len() >= 28
                    && bytes.starts_with(b"glTF\x02\0\0\0")
                    && bytes[8..12] == (bytes.len() as u32).to_le_bytes()
                    && &bytes[16..20] == b"JSON"
            }
            Self::Obj => std::str::from_utf8(bytes).is_ok_and(|text| {
                let mut vertex = false;
                for line in text.lines() {
                    match line.split_ascii_whitespace().next() {
                        Some("v") => vertex = true,
                        Some("f") if vertex => return true,
                        _ => {}
                    }
                }
                false
            }),
            Self::Pdf => bytes.starts_with(b"%PDF-"),
        }
    }
}

impl CanvasMediaKind {
    pub fn from_path(path: &Path) -> Option<Self> {
        MediaFormat::from_path(path).map(|(format, _)| format.kind())
    }
}

pub fn import_canvas_media(root: &Path, selected: &Path) -> Result<String> {
    let (format, extension) = MediaFormat::from_path(selected)
        .context("Choose a PNG, JPEG, GIF, WebP, PDF, GLB, or OBJ file.")?;
    ensure!(fs::metadata(selected)?.is_file(), "Choose a regular file.");
    let input = File::open(selected).with_context(|| format!("Open {}", selected.display()))?;
    let metadata = input.metadata()?;
    ensure!(metadata.is_file(), "Choose a regular file.");
    ensure!(
        metadata.len() <= MAX_BYTES,
        "Canvas media is limited to 50 MiB."
    );
    let mut bytes = Vec::new();
    input.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_BYTES,
        "Canvas media is limited to 50 MiB."
    );
    ensure!(
        format.matches(&bytes),
        "File contents do not match the .{extension} extension."
    );

    let root = root.canonicalize()?;
    let assets = root.join("assets");
    create_directory(&assets)?;
    let directory = assets.join("canvas");
    create_directory(&directory)?;
    let directory = directory.canonicalize()?;
    assert_contained(&root, &directory)?;

    let mut temp = tempfile::Builder::new()
        .prefix(TEMP_PREFIX)
        .rand_bytes(24)
        .tempfile_in(&directory)?;
    let id = temp
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix(TEMP_PREFIX))
        .context("Invalid temporary media filename")?;
    let stem = selected
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("media");
    let slug = stem
        .nfkd()
        .filter(|character| !unicode_normalization::char::is_combining_mark(*character))
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect::<String>();
    let stem = slug
        .split('_')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("_");
    let stem = stem
        .get(..stem.len().min(80))
        .unwrap_or_default()
        .trim_end_matches('_');
    let stem = if stem.is_empty() { "media" } else { stem };
    let filename = format!("{id}_{stem}.{extension}");
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(directory.join(&filename))?;
    sync_directory(&directory);
    Ok(format!("assets/canvas/{filename}"))
}

fn create_directory(path: &Path) -> Result<()> {
    match fs::create_dir(path) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    ensure!(
        fs::symlink_metadata(path)?.is_dir(),
        "Invalid Canvas media directory."
    );
    Ok(())
}

pub fn resolve_canvas_media(root: &Path, relative: &str) -> Result<PathBuf> {
    ensure!(
        CanvasMediaKind::from_path(Path::new(relative)).is_some(),
        "Unsupported Canvas media format."
    );
    let root = root.canonicalize()?;
    let mut path = root.clone();
    for component in relative.split('/') {
        if component.is_empty()
            || component.starts_with('.')
            || component.contains(['\\', ':', '\0'])
        {
            bail!("Invalid Canvas media path.");
        }
        path.push(component);
        ensure!(
            !fs::symlink_metadata(&path)?.file_type().is_symlink(),
            "Canvas media paths cannot contain symbolic links."
        );
    }
    let path = path.canonicalize()?;
    assert_contained(&root, &path)?;
    ensure!(path.is_file(), "Canvas media must be a regular file.");
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_model_files_and_rejects_mislabeled_data() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("Chair.OBJ");
        let mesh = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3";
        fs::write(&source, mesh).unwrap();
        let relative = import_canvas_media(root.path(), &source).unwrap();
        let path = resolve_canvas_media(root.path(), &relative).unwrap();
        assert_eq!(
            CanvasMediaKind::from_path(&path),
            Some(CanvasMediaKind::Model)
        );
        assert_eq!(fs::read(path).unwrap(), mesh);
        let bad = root.path().join("bad.glb");
        fs::write(&bad, mesh).unwrap();
        assert!(import_canvas_media(root.path(), &bad).is_err());
    }

    #[test]
    fn imports_distinct_assets_and_preserves_bytes() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("Résumé 2026.PDF");
        fs::write(&source, b"%PDF-1.7").unwrap();
        let first = import_canvas_media(root.path(), &source).unwrap();
        let second = import_canvas_media(root.path(), &source).unwrap();
        assert_ne!(first, second);
        assert!(first.ends_with("_resume_2026.pdf"));
        let resolved = resolve_canvas_media(root.path(), &first).unwrap();
        assert_eq!(fs::read(resolved).unwrap(), b"%PDF-1.7");
    }

    #[test]
    fn rejects_bad_signatures_oversized_files_and_unsafe_references() {
        let root = tempfile::tempdir().unwrap();
        let invalid = root.path().join("bad.png");
        fs::write(&invalid, b"%PDF-1.7").unwrap();
        assert!(import_canvas_media(root.path(), &invalid).is_err());
        File::options()
            .write(true)
            .open(&invalid)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert!(import_canvas_media(root.path(), &invalid).is_err());
        assert!(!root.path().join("assets").exists());
        for path in [
            "../bad.png",
            "/bad.png",
            "assets//bad.png",
            "file:bad.png",
            "a\\bad.png",
        ] {
            assert!(resolve_canvas_media(root.path(), path).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_media_directories_and_files() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let source = outside.path().join("source.gif");
        fs::write(&source, b"GIF89a").unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("assets")).unwrap();
        assert!(import_canvas_media(root.path(), &source).is_err());
        assert!(resolve_canvas_media(root.path(), "assets/source.gif").is_err());
        std::os::unix::fs::symlink(source, root.path().join("link.gif")).unwrap();
        assert!(resolve_canvas_media(root.path(), "link.gif").is_err());
    }
}
