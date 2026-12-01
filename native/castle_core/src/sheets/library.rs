use std::{
    fs::{self, File, Metadata},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

use super::{MAX_ARCHIVE_BYTES, SpreadsheetWorkbook};
use crate::{
    locale_compare,
    source_storage::{assert_contained, atomic_replace, sync_directory},
};

const MAX_FOLDER_DEPTH: usize = 8;
const MAX_SHEETS: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagedSheet {
    pub relative_path: String,
    pub name: String,
    pub size: u64,
    pub modified_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Clone, Debug)]
pub struct SpreadsheetDocument {
    pub file: ManagedSheet,
    pub revision: String,
    pub workbook: SpreadsheetWorkbook,
    archive: Arc<[u8]>,
}

pub struct SheetLibrary<'a> {
    library_root: &'a Path,
}

impl<'a> SheetLibrary<'a> {
    pub fn new(library_root: &'a Path) -> Self {
        Self { library_root }
    }

    pub fn list(&self) -> Result<Vec<ManagedSheet>> {
        let Some(root) = self.root()? else {
            return Ok(Vec::new());
        };
        let mut files = Vec::new();
        for entry in WalkDir::new(&root)
            .max_depth(MAX_FOLDER_DEPTH + 1)
            .follow_links(false)
            .sort_by(|left, right| {
                locale_compare(
                    &left.file_name().to_string_lossy(),
                    &right.file_name().to_string_lossy(),
                )
            })
            .into_iter()
            .filter_entry(|entry| {
                entry.depth() == 0 || !entry.file_name().to_string_lossy().starts_with('.')
            })
        {
            let entry = entry?;
            if !entry.file_type().is_file() || !is_ods(entry.path()) {
                continue;
            }
            let relative = entry.path().strip_prefix(&root)?;
            let Some(relative) = relative.to_str() else {
                continue;
            };
            let relative = relative.replace(std::path::MAIN_SEPARATOR, "/");
            if validate_relative(&relative).is_err() {
                continue;
            }
            files.push(file_metadata(relative, &entry.metadata()?)?);
            if files.len() == MAX_SHEETS {
                break;
            }
        }
        files.sort_by(|left, right| locale_compare(&left.relative_path, &right.relative_path));
        Ok(files)
    }

    pub fn read(&self, relative: &str) -> Result<SpreadsheetDocument> {
        read_file(&self.resolve(relative)?, relative.to_owned())
    }

    pub fn save(
        &self,
        relative: &str,
        expected_revision: &str,
        workbook: &SpreadsheetWorkbook,
    ) -> Result<SpreadsheetDocument> {
        let path = self.resolve(relative)?;
        let bytes = workbook.to_ods()?;
        let normalized = SpreadsheetWorkbook::from_ods(&bytes)?;
        check_revision(&path, expected_revision)?;
        atomic_replace(&path, &bytes)?;
        describe_document(&path, relative.to_owned(), normalized, bytes.into())
    }

    pub fn resolve(&self, relative: &str) -> Result<PathBuf> {
        validate_relative(relative)?;
        let root = self.root()?.context("The sheets folder is missing.")?;
        let mut path = root.clone();
        for component in relative.split('/') {
            path.push(component);
            ensure!(
                !fs::symlink_metadata(&path)?.file_type().is_symlink(),
                "Sheet paths cannot contain symbolic links."
            );
        }
        let path = path.canonicalize()?;
        assert_contained(&root, &path)?;
        Ok(path)
    }

    fn root(&self) -> Result<Option<PathBuf>> {
        let library = self.library_root.canonicalize()?;
        let candidate = library.join("sheets");
        let metadata = match fs::symlink_metadata(&candidate) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        ensure!(
            metadata.is_dir(),
            "The library sheets path must be a directory."
        );
        let root = candidate.canonicalize()?;
        assert_contained(&library, &root)?;
        Ok(Some(root))
    }
}

impl SpreadsheetDocument {
    pub fn open_local(path: &Path) -> Result<Self> {
        ensure!(is_ods(path), "Choose an OpenDocument spreadsheet (.ods).");
        let name = path
            .file_name()
            .context("The spreadsheet has no filename.")?;
        read_file(path, name.to_string_lossy().into_owned())
    }
    pub fn export(
        &self,
        path: &Path,
        edited: bool,
        expected_revision: Option<&str>,
    ) -> Result<Self> {
        ensure!(is_ods(path), "Choose a filename ending in .ods.");
        let name = path
            .file_name()
            .context("The spreadsheet has no filename.")?
            .to_string_lossy()
            .into_owned();
        let directory = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let (bytes, workbook) = if edited {
            let preview = self.workbook.is_truncated();
            ensure!(
                !preview || expected_revision.is_none(),
                "Choose a new file to export this edited worksheet preview."
            );
            let bytes = self.workbook.write_ods(preview)?;
            let workbook = SpreadsheetWorkbook::from_ods(&bytes)?;
            (Arc::from(bytes), workbook)
        } else {
            (self.archive.clone(), self.workbook.clone())
        };
        match fs::symlink_metadata(path) {
            Ok(metadata) => {
                ensure!(
                    metadata.is_file(),
                    "The export destination must be a regular file."
                );
                if let Some(revision) = expected_revision {
                    check_revision(path, revision)?;
                }
                atomic_replace(path, &bytes)?;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                ensure!(
                    expected_revision.is_none(),
                    "The local spreadsheet was removed from disk."
                );
                let mut temp = tempfile::NamedTempFile::new_in(directory)?;
                temp.write_all(&bytes)?;
                temp.as_file().sync_all()?;
                temp.persist_noclobber(path)
                    .context("Could not create the spreadsheet export.")?;
                sync_directory(directory);
            }
            Err(error) => {
                return Err(error).context("Could not inspect the spreadsheet destination.");
            }
        }
        describe_document(path, name, workbook, bytes)
    }
}

fn read_file(path: &Path, relative_path: String) -> Result<SpreadsheetDocument> {
    let bytes = read_archive(path).with_context(|| format!("Cannot open {relative_path}"))?;
    let workbook = SpreadsheetWorkbook::from_ods(&bytes)?;
    describe_document(path, relative_path, workbook, bytes.into())
}

fn read_archive(path: &Path) -> Result<Vec<u8>> {
    let metadata = fs::metadata(path)?;
    ensure!(metadata.is_file(), "Choose a regular ODS file.");
    ensure!(
        metadata.len() <= MAX_ARCHIVE_BYTES as u64,
        "This spreadsheet exceeds the 50 MiB preview limit."
    );
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_ARCHIVE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX_ARCHIVE_BYTES,
        "This spreadsheet exceeds the 50 MiB preview limit."
    );
    Ok(bytes)
}

fn check_revision(path: &Path, expected: &str) -> Result<()> {
    let bytes = read_archive(path)?;
    ensure!(
        format!("{:x}", Sha256::digest(&bytes)) == expected,
        "The spreadsheet changed on disk. Reopen it before replacing it."
    );
    Ok(())
}

fn describe_document(
    path: &Path,
    relative_path: String,
    workbook: SpreadsheetWorkbook,
    archive: Arc<[u8]>,
) -> Result<SpreadsheetDocument> {
    let revision = format!("{:x}", Sha256::digest(&archive));
    Ok(SpreadsheetDocument {
        file: file_metadata(relative_path, &fs::metadata(path)?)?,
        revision,
        workbook,
        archive,
    })
}

fn file_metadata(relative_path: String, metadata: &Metadata) -> Result<ManagedSheet> {
    let name = relative_path
        .rsplit('/')
        .next()
        .unwrap_or(&relative_path)
        .to_owned();
    Ok(ManagedSheet {
        relative_path,
        name,
        size: metadata.len(),
        modified_at: metadata.modified()?.into(),
    })
}

fn validate_relative(relative: &str) -> Result<()> {
    ensure!(
        is_ods(Path::new(relative))
            && !relative.contains(['\\', ':', '\0'])
            && relative
                .split('/')
                .all(|segment| !segment.is_empty() && !segment.starts_with('.')),
        "Choose an ODS file inside the library sheets folder."
    );
    Ok(())
}

fn is_ods(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("ods"))
}
