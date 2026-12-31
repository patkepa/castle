use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use castle_contracts::SourceDocument;
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

use crate::{
    frontmatter::parse_markdown,
    normalization::{first_string, github_slug},
    records::validate_record_frontmatter,
};

const MAXIMUM_MARKDOWN_BYTES: usize = 16 * 1024 * 1024;
static TEMPORARY_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
pub struct SourceConflict;

impl std::fmt::Display for SourceConflict {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("This note changed outside Castle. Reload it before saving your edits.")
    }
}

impl std::error::Error for SourceConflict {}

pub(crate) struct CreatedParents(Vec<PathBuf>);

impl CreatedParents {
    pub(crate) fn keep(mut self) {
        self.0.clear();
    }
}

impl Drop for CreatedParents {
    fn drop(&mut self) {
        for path in self.0.iter().rev() {
            let _ = fs::remove_dir(path);
        }
    }
}

pub(crate) fn prepare_parent(root: &Path, source: &str) -> Result<CreatedParents> {
    validate_new_source_file(source)?;
    prepare_validated_parent(root, source)
}

pub(crate) fn prepare_validated_parent(root: &Path, source: &str) -> Result<CreatedParents> {
    let mut created = CreatedParents(Vec::new());
    let mut path = root.to_owned();
    for component in source
        .rsplit_once('/')
        .context("This source needs a library section")?
        .0
        .split('/')
    {
        path.push(component);
        match fs::create_dir(&path) {
            Ok(()) => created.0.push(path.clone()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error).context("could not create the source folder"),
        }
        ensure!(
            !path.symlink_metadata()?.is_symlink(),
            "Invalid source folder"
        );
        let canonical = path.canonicalize()?;
        assert_contained(root, &canonical)?;
        ensure!(
            canonical.is_dir(),
            "Castle source destination is not a folder."
        );
        path = canonical;
    }
    Ok(created)
}

pub(crate) fn source_document(
    note_id: &str,
    source_file: String,
    markdown: String,
) -> SourceDocument {
    SourceDocument {
        note_id: note_id.to_owned(),
        source_file,
        revision: source_revision(&markdown),
        markdown,
    }
}

pub(crate) fn without_markdown_extension(source_file: &str) -> &str {
    source_file
        .strip_suffix(".mdx")
        .or_else(|| source_file.strip_suffix(".md"))
        .unwrap_or(source_file)
}

pub(crate) fn source_note_id(source_file: &str, frontmatter: &serde_json::Value) -> String {
    let id = first_string(frontmatter.get("id"));
    if id.is_empty() {
        without_markdown_extension(source_file).to_owned()
    } else {
        id
    }
}

pub(crate) fn validate_source_identity(
    note_id: &str,
    source_file: &str,
    markdown: &str,
    library_root: &Path,
) -> Result<()> {
    let parsed =
        parse_markdown(markdown).with_context(|| format!("could not parse {source_file}"))?;
    let derived_id = source_note_id(source_file, &parsed.frontmatter);
    if derived_id != note_id {
        bail!("{source_file}: note id \"{derived_id}\" does not match \"{note_id}\"");
    }
    validate_record_frontmatter(&parsed.frontmatter, source_file, note_id, library_root)
}

pub(crate) fn ensure_explicit_note_id(markdown: &str, note_id: &str) -> Result<String> {
    let parsed = parse_markdown(markdown)?;
    if !first_string(parsed.frontmatter.get("id")).is_empty() {
        return Ok(markdown.to_owned());
    }
    let source = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    let bom = &markdown[..markdown.len() - source.len()];
    let newline = if source
        .split_once('\n')
        .is_some_and(|(first, _)| first.ends_with('\r'))
    {
        "\r\n"
    } else {
        "\n"
    };
    let encoded_id = serde_json::to_string(note_id)?;
    if crate::frontmatter::split_frontmatter(source).is_some() {
        if parsed.frontmatter.get("id").is_some() {
            return replace_note_id(markdown, note_id);
        }
        let (_, rest) = source.split_once('\n').unwrap();
        return Ok(format!("{bom}---{newline}id: {encoded_id}{newline}{rest}"));
    }
    Ok(format!(
        "{bom}---{newline}id: {encoded_id}{newline}---{newline}{newline}{source}"
    ))
}

/// Gives a note that names its id another one.
pub(crate) fn replace_note_id(markdown: &str, note_id: &str) -> Result<String> {
    let source = markdown.strip_prefix('\u{feff}').unwrap_or(markdown);
    let (yaml, _) =
        crate::frontmatter::split_frontmatter(source).context("This note does not name its id.")?;
    let at = markdown.find('\n').unwrap() + 1;
    let value = crate::PropertyValue::Text(note_id.to_owned());
    let mut changed = markdown.to_owned();
    changed.replace_range(
        at..at + yaml.len(),
        &crate::set_property(yaml, "id", Some(&value))?,
    );
    let found = first_string(parse_markdown(&changed)?.frontmatter.get("id"));
    ensure!(found == note_id, "This note's id could not be changed.");
    Ok(changed)
}

pub(crate) fn source_route(source_file: &str) -> String {
    let mut parts = without_markdown_extension(source_file).split('/');
    let section = parts.next().unwrap_or_default();
    let path = parts.map(github_slug).collect::<Vec<_>>().join("/");
    format!("/note/{section}/{path}")
}

/// Slugs never contain '~'. Use the full path, including the extension, so
/// the same pair of files gets the same URLs regardless of discovery order.
pub(crate) fn distinct_route(base: &str, source_file: &str) -> String {
    let key = format!("{:x}", Sha256::digest(source_file.as_bytes()));
    format!("{base}~{}", &key[..16])
}

pub fn source_revision(markdown: &str) -> String {
    format!("{:x}", Sha256::digest(markdown.as_bytes()))
}

pub(crate) fn assert_revision(markdown: &str, expected: &str) -> Result<()> {
    if source_revision(markdown) != expected {
        return Err(SourceConflict.into());
    }
    Ok(())
}

pub(crate) fn validate_note_id(note_id: &str) -> Result<()> {
    if note_id.is_empty() || note_id.len() > 512 {
        bail!("Castle rejected an invalid note ID.");
    }
    Ok(())
}

pub(crate) fn validate_source_file_metadata(source_file: &str) -> Result<()> {
    if source_file.is_empty()
        || source_file.len() > 2048
        || Path::new(source_file).is_absolute()
        || !(source_file.to_ascii_lowercase().ends_with(".md")
            || source_file.to_ascii_lowercase().ends_with(".mdx"))
        || source_file
            .split(['/', '\\'])
            .any(|segment| segment.is_empty() || segment.starts_with('.'))
        || Path::new(source_file)
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        bail!("Castle can only open Markdown source documents.");
    }
    Ok(())
}

pub(crate) fn validate_new_source_file(source_file: &str) -> Result<()> {
    if validate_source_file_metadata(source_file).is_err()
        || !source_file.to_ascii_lowercase().ends_with(".md")
    {
        bail!("Castle rejected an invalid source path.");
    }
    Ok(())
}

pub(crate) fn validate_source_directory(source_directory: &str) -> Result<()> {
    let path = Path::new(source_directory);
    let supported = match source_directory.split_once('/') {
        Some((section, _)) => crate::compiler::is_source_section(section),
        None => crate::is_custom_collection(source_directory),
    };
    if source_directory.is_empty()
        || source_directory.len() > 2048
        || source_directory.contains('\\')
        || path.is_absolute()
        || !supported
        || source_directory
            .split('/')
            .any(|segment| segment.is_empty() || segment.starts_with('.'))
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        bail!("Castle can only manage custom collections and folders inside library sections.");
    }
    Ok(())
}

pub(crate) fn validate_trash_id(trash_id: &str) -> Result<()> {
    if trash_id.is_empty()
        || trash_id.len() > 4096
        || Path::new(trash_id).is_absolute()
        || Path::new(trash_id)
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        bail!("Castle rejected an invalid trash identifier.");
    }
    Ok(())
}

pub(crate) fn validate_markdown(markdown: &str) -> Result<()> {
    if markdown.len() > MAXIMUM_MARKDOWN_BYTES {
        bail!("Castle rejected an oversized Markdown document.");
    }
    Ok(())
}

pub(crate) fn validate_revision(revision: &str) -> Result<()> {
    if revision.len() != 64
        || !revision
            .bytes()
            .all(|value| value.is_ascii_digit() || (b'a'..=b'f').contains(&value))
    {
        bail!("Castle rejected an invalid source revision.");
    }
    Ok(())
}

pub(crate) fn assert_contained(root: &Path, candidate: &Path) -> Result<()> {
    if candidate == root || !candidate.starts_with(root) {
        bail!("Castle rejected a source path outside the selected library.");
    }
    Ok(())
}

pub(crate) fn atomic_replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let permissions = fs::metadata(path)?.permissions();
    let mut temporary = tempfile::NamedTempFile::new_in(
        path.parent()
            .ok_or_else(|| anyhow!("source path has no parent"))?,
    )?;
    temporary.as_file_mut().set_permissions(permissions)?;
    temporary.write_all(bytes)?;
    temporary.as_file_mut().sync_all()?;
    temporary
        .persist(path)
        .map_err(|error| error.error)
        .with_context(|| format!("could not replace {}", path.display()))?;
    sync_directory(path.parent().unwrap_or(Path::new(".")));
    Ok(())
}

pub(crate) fn rename_source(from: &Path, to: &Path) -> Result<()> {
    #[cfg(any(
        target_vendor = "apple",
        target_os = "linux",
        target_os = "android",
        target_os = "redox"
    ))]
    rustix::fs::renameat_with(
        rustix::fs::CWD,
        from,
        rustix::fs::CWD,
        to,
        rustix::fs::RenameFlags::NOREPLACE,
    )
    .map_err(std::io::Error::from)?;
    #[cfg(not(any(
        target_vendor = "apple",
        target_os = "linux",
        target_os = "android",
        target_os = "redox"
    )))]
    {
        match fs::symlink_metadata(to) {
            Ok(_) => bail!("A Markdown file with that name already exists."),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        fs::rename(from, to)?;
    }
    sync_directory(from.parent().unwrap_or(Path::new(".")));
    if to.parent() != from.parent() {
        sync_directory(to.parent().unwrap_or(Path::new(".")));
    }
    Ok(())
}

pub(crate) fn open_new_private(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(path)
        .with_context(|| format!("could not create {}", path.display()))
}

pub(crate) fn temporary_sibling(path: &Path, extension: &str) -> PathBuf {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let sequence = TEMPORARY_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(
        ".{name}.{}.{}.{}.{}",
        std::process::id(),
        timestamp,
        sequence,
        extension
    ))
}

pub(crate) fn prepare_trash_destination(
    library_root: &Path,
    source_file: &str,
) -> Result<(PathBuf, String)> {
    validate_source_file_metadata(source_file)?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let sequence = TEMPORARY_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let trash_id = format!(
        "{timestamp}-{}-{sequence}/{source_file}",
        std::process::id()
    );
    validate_trash_id(&trash_id)?;
    let destination = library_root.join(".castle/trash").join(&trash_id);
    let parent = destination
        .parent()
        .ok_or_else(|| anyhow!("Castle could not prepare the trash directory."))?;
    fs::create_dir_all(parent)?;
    Ok((destination, trash_id))
}

pub(crate) fn prepare_folder_trash_destination(
    library_root: &Path,
    source_directory: &str,
) -> Result<(PathBuf, String)> {
    validate_source_directory(source_directory)?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let sequence = TEMPORARY_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    // Record the boundary between the original path and the folder's children.
    let depth = source_directory.split('/').count();
    let trash_id = format!(
        "{timestamp}-{}-{sequence}-d{depth}/folders/{source_directory}",
        std::process::id()
    );
    validate_trash_id(&trash_id)?;
    let destination = library_root.join(".castle/trash").join(&trash_id);
    let parent = destination
        .parent()
        .ok_or_else(|| anyhow!("Castle could not prepare the trash directory."))?;
    fs::create_dir_all(parent)?;
    Ok((destination, trash_id))
}

pub(crate) fn sync_directory(directory: &Path) {
    let _ = File::open(directory).and_then(|file| file.sync_all());
}

pub(crate) fn prune_empty_trash_directories(start: &Path, trash_root: &Path) {
    let mut current = start.to_path_buf();
    while current != trash_root {
        if fs::remove_dir(&current).is_err() {
            break;
        }
        let Some(parent) = current.parent() else {
            break;
        };
        current = parent.to_path_buf();
    }
}

/// Track directories by path alone. Temporary files created during a save
/// change directory timestamps without changing the catalog.
#[derive(PartialEq, Eq)]
enum EntryStamp {
    Directory,
    File(u64, Option<SystemTime>),
}

impl EntryStamp {
    fn from_project(file: Option<(u64, SystemTime)>) -> Self {
        match file {
            Some((size, modified)) => Self::File(size, Some(modified)),
            None => Self::Directory,
        }
    }

    fn file(metadata: &fs::Metadata) -> Self {
        Self::File(metadata.len(), metadata.modified().ok())
    }
}

/// A single-source edit updates just its own entry. An unrelated change
/// during compilation must still be detected on the next refresh.
#[derive(PartialEq, Eq)]
pub(crate) struct LibraryFingerprint {
    entries: HashMap<PathBuf, EntryStamp>,
}

impl LibraryFingerprint {
    pub(crate) fn at_open(library: &castle_project::Library) -> Self {
        let entries = library
            .committed_files()
            .filter(|(relative, file)| visible(relative, file.is_some()))
            .map(|(relative, file)| {
                (
                    library.root().join(relative),
                    EntryStamp::from_project(file),
                )
            })
            .collect();
        Self { entries }
    }

    pub(crate) fn unchanged_for_edit(
        &self,
        library: &castle_project::Library,
    ) -> Option<castle_project::LiveFileScan> {
        let mut matched = 0;
        let scan = library.unchanged_live_files(|path, file| {
            if let Some(previous) = self.entries.get(path) {
                matched += 1;
                return *previous == EntryStamp::from_project(file);
            }
            !visible(path.strip_prefix(library.root()).unwrap(), file.is_some())
        })?;
        (matched == self.entries.len()).then_some(scan)
    }

    pub(crate) fn scan_for_edit(
        library: &castle_project::Library,
    ) -> Result<(Self, castle_project::LiveFileScan)> {
        let mut entries = HashMap::new();
        let scan = library.scan_live_files(|path, metadata| {
            let relative = path.strip_prefix(library.root()).unwrap();
            if visible(relative, metadata.is_file()) {
                let stamp = if metadata.is_dir() {
                    EntryStamp::Directory
                } else {
                    EntryStamp::file(metadata)
                };
                entries.insert(path.to_owned(), stamp);
            }
        })?;
        Ok((Self { entries }, scan))
    }

    pub(crate) fn read(root: &Path) -> Result<Self> {
        Ok(Self {
            entries: visible_entries(root).collect::<Result<_>>()?,
        })
    }

    pub(crate) fn changed(&self, root: &Path) -> Result<bool> {
        self.changed_except(root, None)
    }

    pub(crate) fn only_added_path(&self, previous: &Self, path: &Path) -> bool {
        // A first event for a year can add its parent directories too.
        // Count only new ancestors, never an unrelated folder or file.
        let parents = path
            .ancestors()
            .skip(1)
            .take_while(|parent| {
                !previous.entries.contains_key(*parent)
                    && matches!(self.entries.get(*parent), Some(EntryStamp::Directory))
            })
            .count();
        self.entries.len() == previous.entries.len() + 1 + parents
            && !previous.entries.contains_key(path)
            && self.entries.contains_key(path)
            && previous
                .entries
                .iter()
                .all(|(path, stamp)| self.entries.get(path) == Some(stamp))
    }

    pub(crate) fn changed_except(&self, root: &Path, replaced: Option<&Path>) -> Result<bool> {
        let mut count = 0;
        for entry in visible_entries(root) {
            let (path, stamp) = entry?;
            if replaced != Some(path.as_path()) && self.entries.get(&path) != Some(&stamp) {
                return Ok(true);
            }
            count += 1;
        }
        Ok(count != self.entries.len())
    }

    pub(crate) fn record(&mut self, path: PathBuf, metadata: &fs::Metadata) {
        self.entries.insert(path, EntryStamp::file(metadata));
    }
}

fn visible(relative: &Path, is_file: bool) -> bool {
    // Nothing in the library is compiled from drawings. A collection
    // marker in a visible top-level directory is the only hidden input.
    !relative.starts_with(crate::drawings::FOLDER)
        && relative.iter().enumerate().all(|(i, name)| {
            !name.to_string_lossy().starts_with('.')
                || (i == 1
                    && is_file
                    && name == crate::library_creation::COLLECTION_MARKER
                    && relative.iter().count() == 2)
        })
}

fn visible_entries(root: &Path) -> impl Iterator<Item = Result<(PathBuf, EntryStamp)>> {
    WalkDir::new(root)
        .follow_links(false)
        .min_depth(1)
        .into_iter()
        .filter_entry(move |entry| {
            visible(
                entry.path().strip_prefix(root).unwrap(),
                entry.file_type().is_file(),
            )
        })
        .filter(
            |entry| !matches!(entry, Ok(e) if !e.file_type().is_file() && !e.file_type().is_dir()),
        )
        .map(|entry| {
            let entry = entry?;
            let stamp = if entry.file_type().is_dir() {
                EntryStamp::Directory
            } else {
                EntryStamp::file(&entry.metadata()?)
            };
            Ok((entry.into_path(), stamp))
        })
}
