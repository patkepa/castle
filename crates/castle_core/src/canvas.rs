mod element;
pub use element::CanvasElement;

use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, Metadata},
    io::{Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;
use walkdir::WalkDir;

use crate::{
    locale_compare,
    source_storage::{
        assert_contained, assert_revision, atomic_replace, source_revision, sync_directory,
    },
};

pub(crate) const MAXIMUM_CANVAS_BYTES: u64 = 8 * 1024 * 1024;
pub(crate) const MAXIMUM_CANVAS_COUNT: usize = 500;
pub(crate) const MAXIMUM_CANVAS_FOLDER_DEPTH: usize = 8;
const MAXIMUM_CANVAS_ITEMS: usize = 10_000;
const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct JsonCanvas {
    #[serde(default, deserialize_with = "nullable_list")]
    pub nodes: Vec<CanvasNode>,
    #[serde(default, deserialize_with = "nullable_list")]
    pub edges: Vec<CanvasEdge>,
    #[serde(flatten)]
    pub extensions: BTreeMap<String, Value>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CanvasNodeKind {
    Text,
    File,
    Link,
    Group,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct CanvasNode {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: CanvasNodeKind,
    #[serde(deserialize_with = "safe_integer")]
    pub x: i64,
    #[serde(deserialize_with = "safe_integer")]
    pub y: i64,
    #[serde(deserialize_with = "safe_integer")]
    pub width: i64,
    #[serde(deserialize_with = "safe_integer")]
    pub height: i64,
    #[serde(flatten)]
    pub properties: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CanvasEdge {
    pub id: String,
    pub from_node: String,
    pub to_node: String,
    #[serde(flatten)]
    pub properties: BTreeMap<String, Value>,
}

impl CanvasNode {
    pub fn text(&self, key: &str) -> Option<&str> {
        self.properties.get(key).and_then(Value::as_str)
    }

    pub fn set_text(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.properties
            .insert(key.into(), Value::String(value.into()));
    }

    fn valid(&self) -> bool {
        if !identifier(&self.id)
            || [self.x, self.y, self.width, self.height]
                .iter()
                .any(|value| !(-MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER).contains(value))
            || self.width <= 0
            || self.height <= 0
            || !valid_color(&self.properties)
        {
            return false;
        }
        let text = |key| self.text(key).is_some_and(|value| !value.is_empty());
        match self.kind {
            CanvasNodeKind::Text => self.text("text").is_some(),
            CanvasNodeKind::File => {
                text("file")
                    && optional_text(&self.properties, "subpath", |subpath| {
                        subpath.starts_with('#')
                    })
            }
            CanvasNodeKind::Link => text("url"),
            CanvasNodeKind::Group => {
                optional_text(&self.properties, "label", |_| true)
                    && optional_text(&self.properties, "background", |_| true)
                    && optional_text(&self.properties, "backgroundStyle", |value| {
                        matches!(value, "cover" | "ratio" | "repeat")
                    })
            }
        }
    }
}

impl JsonCanvas {
    pub fn parse(source: &str) -> Result<Self> {
        ensure!(
            source.len() as u64 <= MAXIMUM_CANVAS_BYTES,
            "This canvas exceeds the 8 MB limit."
        );
        let object: Value =
            serde_json::from_str(source).context("Could not read the canvas data.")?;
        ensure!(object.is_object(), "Invalid canvas data.");
        let document: Self =
            Self::deserialize(object).context("Invalid canvas cards or connections.")?;
        document.validate()?;
        Ok(document)
    }

    pub fn serialize(&self) -> Result<String> {
        self.validate()?;
        let mut source = serde_json::to_string_pretty(self)?;
        Self::check_size(source.len())?;
        source.push('\n');
        Ok(source)
    }

    /// Validate an edit before adding it to history without allocating a
    /// second copy of the entire board for a string that would be discarded.
    pub fn validate_for_save(&self) -> Result<()> {
        #[derive(Default)]
        struct Count(usize);
        impl Write for Count {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0 += buf.len();
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        self.validate()?;
        let mut bytes = Count::default();
        serde_json::to_writer_pretty(&mut bytes, self)?;
        Self::check_size(bytes.0)
    }

    fn check_size(json_bytes: usize) -> Result<()> {
        // The serialized file also has a trailing newline.
        ensure!(
            json_bytes < MAXIMUM_CANVAS_BYTES as usize,
            "This canvas exceeds the 8 MB limit."
        );
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.nodes.len() + self.edges.len() <= MAXIMUM_CANVAS_ITEMS,
            "This canvas exceeds Castle's 10,000 item limit."
        );
        let mut nodes = HashSet::new();
        for (index, node) in self.nodes.iter().enumerate() {
            ensure!(node.valid(), "Canvas card {} is invalid.", index + 1);
            ensure!(
                nodes.insert(node.id.as_str()),
                "Two canvas cards have the same ID “{}”.",
                node.id
            );
        }
        let mut edges = HashSet::new();
        for (index, edge) in self.edges.iter().enumerate() {
            let properties = &edge.properties;
            let is_side = |value: &str| matches!(value, "top" | "right" | "bottom" | "left");
            let is_end = |value: &str| matches!(value, "none" | "arrow");
            let valid = identifier(&edge.id)
                && identifier(&edge.from_node)
                && identifier(&edge.to_node)
                && valid_color(properties)
                && optional_text(properties, "label", |_| true)
                && optional_text(properties, "fromSide", is_side)
                && optional_text(properties, "toSide", is_side)
                && optional_text(properties, "fromEnd", is_end)
                && optional_text(properties, "toEnd", is_end);
            ensure!(valid, "Canvas connection {} is invalid.", index + 1);
            ensure!(
                edges.insert(edge.id.as_str()),
                "Two canvas connections have the same ID “{}”.",
                edge.id
            );
            ensure!(
                nodes.contains(edge.from_node.as_str()) && nodes.contains(edge.to_node.as_str()),
                "Connection “{}” references a missing card.",
                edge.id
            );
        }
        Ok(())
    }
}

fn nullable_list<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<Vec<T>>::deserialize(deserializer).map(Option::unwrap_or_default)
}

fn safe_integer<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let value = value
        .as_f64()
        .filter(|value| value.fract() == 0. && value.abs() <= MAX_SAFE_INTEGER as f64)
        .ok_or_else(|| serde::de::Error::custom("Canvas dimensions must be safe integers"))?;
    Ok(value as i64)
}

fn identifier(value: &str) -> bool {
    !value.is_empty() && value.encode_utf16().count() <= 512
}

fn optional_text(
    properties: &BTreeMap<String, Value>,
    key: &str,
    valid: impl FnOnce(&str) -> bool,
) -> bool {
    properties
        .get(key)
        .is_none_or(|value| value.as_str().is_some_and(valid))
}

fn valid_color(properties: &BTreeMap<String, Value>) -> bool {
    optional_text(properties, "color", |value| {
        matches!(value, "1" | "2" | "3" | "4" | "5" | "6")
            || value.strip_prefix('#').is_some_and(|hex| {
                hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
    })
}

#[derive(Clone, Debug)]
pub struct ManagedCanvas {
    pub relative_path: String,
    pub name: String,
    pub size: u64,
    pub modified_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Clone, Debug)]
pub struct CanvasDocument {
    pub file: ManagedCanvas,
    pub revision: String,
    pub data: JsonCanvas,
}

fn write_new_canvas(path: &Path, directory: &Path, source: &str) -> Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(directory)?;
    temp.write_all(source.as_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path)
        .context("Could not create the canvas. Check whether the title already exists.")?;
    sync_directory(directory);
    Ok(())
}

/// Creation and rename use the same spelling, including capitals, accents and spaces.
pub fn canvas_title_file_name(title: &str) -> Result<String> {
    let title = title.trim().nfc().collect::<String>();
    let stem = title
        .len()
        .checked_sub(".canvas".len())
        .and_then(|at| title.split_at_checked(at))
        .filter(|(_, extension)| extension.eq_ignore_ascii_case(".canvas"))
        .map_or(title.as_str(), |(stem, _)| stem.trim_end());
    ensure!(!stem.is_empty(), "Enter a title for this canvas.");
    ensure!(
        !stem.starts_with('.'),
        "A canvas title cannot start with a period."
    );
    ensure!(
        !stem.contains(['/', '\\', ':']) && !stem.chars().any(char::is_control),
        "A canvas title cannot contain /, \\ or :."
    );
    ensure!(stem.len() <= 240, "This canvas title is too long.");
    Ok(format!("{stem}.canvas"))
}

/// Where a link inside the project points to open the canvas at `relative`.
pub fn canvas_address(relative: &str) -> String {
    use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
    const PART: &AsciiSet = &NON_ALPHANUMERIC.remove(b'.').remove(b'-').remove(b'_');
    format!("/canvas?file={}", utf8_percent_encode(relative, PART))
}

/// Points the links to `old` in `text` at `new`. Web addresses that end alike
/// and longer filenames that start alike are left as they are.
pub(crate) fn replace_canvas_address(
    text: &str,
    old: &str,
    new: &str,
    markdown: bool,
) -> Option<String> {
    let literals = std::cell::LazyCell::new(|| crate::markdown_math::literal_ranges(text, false));
    let mut changed = String::new();
    let mut copied = 0;
    for (at, _) in text.match_indices(old) {
        if markdown && crate::markdown_math::contains_offset(&literals, at) {
            continue;
        }
        let end = at + old.len();
        let continues = |ch: char| ch.is_alphanumeric() || matches!(ch, '%' | '-' | '_');
        if text[..at].ends_with(continues)
            || text[end..].trim_start_matches('.').starts_with(continues)
        {
            continue;
        }
        changed.push_str(&text[copied..at]);
        changed.push_str(new);
        copied = end;
    }
    (copied > 0).then(|| changed + &text[copied..])
}

pub struct CanvasLibrary<'a> {
    library_root: &'a Path,
}

impl<'a> CanvasLibrary<'a> {
    pub fn new(library_root: &'a Path) -> Self {
        Self { library_root }
    }

    pub fn list(&self) -> Result<Vec<ManagedCanvas>> {
        let Some(root) = self.root(false)? else {
            return Ok(Vec::new());
        };
        let mut files = Vec::new();
        for entry in WalkDir::new(&root)
            .min_depth(1)
            .max_depth(MAXIMUM_CANVAS_FOLDER_DEPTH + 1)
            .follow_links(false)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        {
            let entry = entry?;
            if !entry.file_type().is_file() || !canvas_extension(entry.path()) {
                continue;
            }
            let relative = entry
                .path()
                .strip_prefix(&root)?
                .to_str()
                .context("Could not read a canvas title.")?;
            files.push(describe(relative, &entry.metadata()?)?);
            if files.len() == MAXIMUM_CANVAS_COUNT {
                break;
            }
        }
        files.sort_by(|left, right| locale_compare(&left.relative_path, &right.relative_path));
        Ok(files)
    }

    pub fn read(&self, relative: &str) -> Result<CanvasDocument> {
        let path = self.resolve(relative)?;
        let source = read_source(&path)?;
        let data = JsonCanvas::parse(&source)?;
        let file = describe(relative, &fs::metadata(path)?)?;
        Ok(CanvasDocument {
            file,
            revision: source_revision(&source),
            data,
        })
    }

    pub fn create(&self, title: &str) -> Result<CanvasDocument> {
        let relative = canvas_title_file_name(title)?;
        let root = self
            .root(true)?
            .context("Canvases are unavailable in this project.")?;
        let path = root.join(&relative);
        let data = JsonCanvas::default();
        let source = data.serialize()?;
        write_new_canvas(&path, &root, &source)?;
        let file = describe(&relative, &fs::metadata(path)?)?;
        Ok(CanvasDocument {
            file,
            revision: source_revision(&source),
            data,
        })
    }

    pub fn save(&self, relative: &str, revision: &str, data: JsonCanvas) -> Result<CanvasDocument> {
        let path = self.resolve(relative)?;
        let source = data.serialize()?;
        let current = read_source(&path)?;
        assert_revision(&current, revision)
            .context("This canvas has changed. Reload it before saving.")?;
        if source != current {
            atomic_replace(&path, source.as_bytes())?;
        }
        let file = describe(relative, &fs::metadata(path)?)?;
        Ok(CanvasDocument {
            file,
            revision: source_revision(&source),
            data,
        })
    }

    /// The current path of a canvas, and its path under a new title in the
    /// same folder with the name the library would list it by.
    pub(crate) fn rename_paths(
        &self,
        relative: &str,
        title: &str,
    ) -> Result<(PathBuf, PathBuf, String)> {
        let from = self.resolve(relative)?;
        let name = canvas_title_file_name(title)?;
        let to = from.with_file_name(&name);
        let renamed = match relative.rsplit_once('/') {
            Some((folder, _)) => format!("{folder}/{name}"),
            None => name,
        };
        Ok((from, to, renamed))
    }

    fn root(&self, create: bool) -> Result<Option<PathBuf>> {
        let root = self.library_root.join("canvas");
        if create {
            match fs::create_dir(&root) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error).context("Could not add a canvas to this project."),
            }
        }
        match fs::symlink_metadata(&root) {
            Ok(metadata) => ensure!(metadata.is_dir(), "This project cannot store canvases."),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        }
        let root = root.canonicalize()?;
        assert_contained(self.library_root, &root)?;
        Ok(Some(root))
    }

    fn resolve(&self, relative: &str) -> Result<PathBuf> {
        let components = relative.split('/').collect::<Vec<_>>();
        let filename = Path::new(relative);
        ensure!(
            !relative.contains(['\\', '\0', ':'])
                && canvas_extension(filename)
                && components.len() <= MAXIMUM_CANVAS_FOLDER_DEPTH + 1
                && components
                    .iter()
                    .all(|segment| !segment.is_empty() && !segment.starts_with('.')),
            "Invalid canvas reference."
        );
        let root = self.root(false)?.context("This project has no canvases.")?;
        let mut path = root.clone();
        for component in components {
            path.push(component);
            ensure!(
                !fs::symlink_metadata(&path)?.file_type().is_symlink(),
                "Castle cannot open a canvas through a symbolic link."
            );
        }
        let canonical = path.canonicalize()?;
        assert_contained(&root, &canonical)?;
        ensure!(canonical.is_file(), "This canvas is unavailable.");
        Ok(canonical)
    }
}

fn canvas_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("canvas"))
}

fn describe(relative: &str, metadata: &Metadata) -> Result<ManagedCanvas> {
    Ok(ManagedCanvas {
        relative_path: relative.to_owned(),
        name: relative.rsplit('/').next().unwrap_or(relative).to_owned(),
        size: metadata.len(),
        modified_at: metadata.modified()?.into(),
    })
}

fn read_source(path: &Path) -> Result<String> {
    let mut source = String::new();
    File::open(path)?
        .take(MAXIMUM_CANVAS_BYTES + 1)
        .read_to_string(&mut source)
        .context("Could not read the canvas as UTF-8.")?;
    if source.len() as u64 > MAXIMUM_CANVAS_BYTES {
        bail!("This canvas exceeds the 8 MB limit.");
    }
    Ok(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_round_trips_extensions_and_checks_graph_references() {
        let input = r##"{
          "theme": {"grid": true},
          "nodes": [
            {"id":"a","type":"text","x":-3.0,"y":0,"width":150,"height":120,"text":"Before","extension":7},
            {"id":"b","type":"file","x":170,"y":0,"width":150,"height":120,"file":"notes/example.md","subpath":"#header"}
          ],
          "edges": [{"id":"edge","fromNode":"a","toNode":"b","strokeExtension":{"weight":3},"toEnd":"arrow"}]
        }"##;
        let mut canvas = JsonCanvas::parse(input).unwrap();
        canvas.nodes[0].set_text("text", "After");
        let saved = canvas.serialize().unwrap();
        assert_eq!(JsonCanvas::parse(&saved).unwrap(), canvas);
        assert!(saved.contains("strokeExtension"));
        assert!(saved.contains("theme"));
        assert_eq!(canvas.nodes[0].properties["extension"], 7);
        assert!(
            JsonCanvas::parse(&input.replace("\"toNode\":\"b\"", "\"toNode\":\"missing\""))
                .is_err()
        );
    }

    #[test]
    fn managed_canvas_saves_atomically_without_overwriting_external_edits() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().canonicalize().unwrap();
        let library = CanvasLibrary::new(&root);
        assert!(library.list().unwrap().is_empty());
        assert!(library.create("   ").is_err());
        let created = library.create("  Résumé before summer  ").unwrap();
        assert_eq!(created.file.name, "Résumé before summer.canvas");
        assert!(library.create("Résumé before summer").is_err());
        let filename = created.file.relative_path;
        let read = library.read(&filename).unwrap();
        assert_eq!(read.revision, created.revision);
        let mut document = read.data;
        document.extensions.insert("example".into(), true.into());
        let saved = library
            .save(&filename, &created.revision, document.clone())
            .unwrap();
        assert_eq!(library.read(&filename).unwrap().data, document);
        let file = root.join("canvas").join(&filename);
        let external = b"{\"nodes\":[],\"edges\":[],\"external\":true}\n";
        fs::write(&file, external).unwrap();
        assert!(library.save(&filename, &saved.revision, document).is_err());
        assert_eq!(fs::read(&file).unwrap(), external);
        assert!(library.read("../outside.canvas").is_err());
    }

    #[test]
    fn a_typed_title_becomes_a_filename_as_written() {
        for (title, name) in [
            ("  Q3 OKRs ", "Q3 OKRs.canvas"),
            ("Résumé: no", ""),
            ("Re\u{301}sume\u{301}", "Résumé.canvas"),
            ("Pre-launch (v2)", "Pre-launch (v2).canvas"),
            ("Roadmap.Canvas", "Roadmap.canvas"),
            ("プラン", "プラン.canvas"),
            ("a/b", ""),
            ("a\\b", ""),
            ("two\nlines", ""),
            (".hidden", ""),
            (".canvas", ""),
            (" ", ""),
            (&"é".repeat(121), ""),
        ] {
            let result = canvas_title_file_name(title);
            assert_eq!(result.unwrap_or_default(), name, "{title:?}");
        }
    }

    #[test]
    fn renaming_canvas_preserves_markdown_examples() {
        let old = canvas_address("sample.canvas");
        let examples = format!("`{old}`\n\n~~~md\n[demo]({old})\n~~~\n\n${old}$");
        let text = format!("{examples}\n\n[plan]({old}) and {old}.");
        assert_eq!(
            replace_canvas_address(&text, &old, "/new", true).unwrap(),
            format!("{examples}\n\n[plan](/new) and /new.")
        );
    }

    #[test]
    fn only_links_to_the_renamed_canvas_change() {
        let old = canvas_address("plans/road map.canvas");
        assert_eq!(old, "/canvas?file=plans%2Froad%20map.canvas");
        let text = format!("[a]({old}), {old}. https://x.test{old} {old}.canvas {old}-2");
        assert_eq!(
            replace_canvas_address(&text, &old, "/new", true).unwrap(),
            format!("[a](/new), /new. https://x.test{old} {old}.canvas {old}-2")
        );
        assert!(replace_canvas_address("[a](/canvas?file=b.canvas)", &old, "/new", true).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn managed_canvas_rejects_symlinked_paths() {
        let temporary = tempfile::tempdir().unwrap();
        let root = temporary.path().canonicalize().unwrap();
        let canvas = root.join("canvas");
        fs::create_dir(&canvas).unwrap();
        fs::create_dir(root.join("elsewhere")).unwrap();
        fs::write(root.join("elsewhere/plain.canvas"), "{}").unwrap();
        std::os::unix::fs::symlink(root.join("elsewhere"), canvas.join("linked")).unwrap();
        let library = CanvasLibrary::new(&root);
        assert!(library.list().unwrap().is_empty());
        assert!(library.read("linked/plain.canvas").is_err());
    }
}
