//! All file operations are relative to directory handles, including the
//! final replacement. Never pass a model-provided path to a shell or open
//! it relative to the process's current working directory.
use std::{
    fs::File,
    io::{Read, Write},
    os::unix::fs::MetadataExt,
    path::Path,
    sync::Mutex,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use rustix::{
    fs::{AtFlags, Dir, FileType, Mode, OFlags, linkat, openat, renameat, unlinkat},
    io::Errno,
};
use similar::TextDiff;

use super::{Workspace, check_cancelled};
use crate::ChatRun;

const MAX_FILE: usize = 512 * 1024;
const MAX_DIFF: usize = 48 * 1024;
const STALE: &str = "The file changed. Read the current version and propose a new edit.";
const READ: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK);

fn allowed(name: &str) -> bool {
    if name.is_empty()
        || name.trim() != name
        || name.starts_with('.')
        || name.contains(['/', '\\'])
        || name.contains(char::is_control)
        || name
            .chars()
            .any(|c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    !matches!(
        lower.as_str(),
        "node_modules"
            | "target"
            | "dist"
            | "build"
            | "vendor"
            | "__pycache__"
            | "id_rsa"
            | "id_ed25519"
            | "id_ecdsa"
            | "id_dsa"
    ) && !lower.contains("credentials")
        && !lower.contains("secret")
        && !lower.contains(".castle")
        && !matches!(
            lower.rsplit('.').next(),
            Some(
                "env"
                    | "key"
                    | "pem"
                    | "p12"
                    | "pfx"
                    | "der"
                    | "keystore"
                    | "jks"
                    | "sqlite"
                    | "db"
            )
        )
}

fn read_at(dir: &File, name: &str) -> Result<Option<(String, u32)>> {
    let file = match openat(dir, name, READ, Mode::empty()) {
        Err(Errno::NOENT) => return Ok(None),
        result => File::from(result?),
    };
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.nlink() == 1 && meta.len() <= MAX_FILE as u64,
        "Expected a small regular file."
    );
    let mut text = String::new();
    file.take(MAX_FILE as u64 + 1).read_to_string(&mut text)?;
    ensure!(
        text.len() <= MAX_FILE && !text.contains('\0'),
        "Expected a UTF-8 text file."
    );
    Ok(Some((text, meta.mode() & 0o777)))
}

pub(super) struct Folder {
    path: String,
    dir: File,
    rules: Vec<Gitignore>,
}

impl Folder {
    pub(super) fn read(&self, name: &str) -> Result<String> {
        ensure!(self.accepts(name, false), "Excluded file.");
        Ok(read_at(&self.dir, name)?.context("Missing file.")?.0)
    }

    pub(super) fn list(&self) -> Result<Vec<String>> {
        let mut entries = Vec::new();
        for entry in Dir::read_from(&self.dir)?.take(10000) {
            let entry = entry?;
            let directory = match entry.file_type() {
                FileType::Directory => true,
                FileType::RegularFile => false,
                _ => continue,
            };
            let Ok(name) = entry.file_name().to_str() else {
                continue;
            };
            if self.accepts(name, directory) {
                entries.push(if directory {
                    format!("{name}/")
                } else {
                    name.into()
                });
            }
        }
        entries.sort();
        Ok(entries)
    }

    fn accepts(&self, name: &str, directory: bool) -> bool {
        if !allowed(name) {
            return false;
        }
        let path = Path::new(&self.path).join(name);
        !self
            .rules
            .iter()
            .any(|rule| rule.matched(&path, directory).is_ignore())
    }

    fn load_rules(&mut self) -> Result<()> {
        if let Some((text, _)) = read_at(&self.dir, ".gitignore")? {
            let mut builder = GitignoreBuilder::new(&self.path);
            builder.case_insensitive(true)?;
            for line in text.lines() {
                builder.add_line(None, line)?;
            }
            self.rules.push(builder.build()?);
        }
        Ok(())
    }
}

pub(super) struct Edit {
    pub path: String,
    pub diff: String,
    before: Option<(String, u32)>,
    after: String,
}

impl Workspace {
    pub(super) fn verify(&self) -> Result<()> {
        let open = self.root.metadata()?;
        let current = self.path.metadata()?;
        ensure!(
            (open.dev(), open.ino()) == (current.dev(), current.ino()),
            "Select the folder again."
        );
        Ok(())
    }

    pub(super) fn folder(&self, path: &str) -> Result<Folder> {
        self.verify()?;
        ensure!(
            path.len() <= 2048 && path.matches('/').count() < 32,
            "Path too long."
        );
        let mut folder = Folder {
            path: String::new(),
            dir: self.root.try_clone()?,
            rules: Vec::new(),
        };
        folder.load_rules()?;
        if !path.is_empty() {
            for component in path.split('/') {
                ensure!(folder.accepts(component, true), "Excluded folder.");
                folder.dir = File::from(openat(
                    &folder.dir,
                    component,
                    READ | OFlags::DIRECTORY,
                    Mode::empty(),
                )?);
                if !folder.path.is_empty() {
                    folder.path.push('/');
                }
                folder.path.push_str(component);
                folder.load_rules()?;
            }
        }
        Ok(folder)
    }

    fn target<'a>(&self, path: &'a str) -> Result<(File, &'a str)> {
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        let folder = self.folder(parent)?;
        ensure!(
            !path.starts_with('/') && folder.accepts(name, false),
            "Excluded file."
        );
        Ok((folder.dir, name))
    }

    pub(super) fn read(&self, path: &str) -> Result<String> {
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        ensure!(!path.starts_with('/'), "Expected a relative path.");
        self.folder(parent)?.read(name)
    }

    pub(super) fn prepare(&self, path: &str, find: &str, replacement: &str) -> Result<Edit> {
        let (dir, name) = self.target(path)?;
        let before = read_at(&dir, name)?;
        let original = before.as_ref().map_or("", |(text, _)| text.as_str());
        let after = if find.is_empty() {
            ensure!(
                original.is_empty(),
                "An existing file requires a unique match."
            );
            replacement.to_owned()
        } else {
            ensure!(
                original.matches(find).count() == 1,
                "Expected one exact match."
            );
            original.replacen(find, replacement, 1)
        };
        ensure!(
            after != original && after.len() <= MAX_FILE && !after.contains('\0'),
            "Invalid edit."
        );
        let diff = TextDiff::configure()
            .timeout(Duration::from_millis(150))
            .diff_lines(original, &after)
            .unified_diff()
            .to_string();
        ensure!(
            !diff.is_empty() && diff.len() <= MAX_DIFF,
            "Split this edit into smaller changes."
        );
        Ok(Edit {
            path: path.into(),
            before,
            after,
            diff,
        })
    }

    pub(super) fn apply(&self, edit: Edit, run: &ChatRun) -> Result<()> {
        // Two Castle threads can be reviewing the same revision simultaneously.
        static COMMIT: Mutex<()> = Mutex::new(());
        let _guard = COMMIT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        check_cancelled(run)?;
        let (dir, name) = self.target(&edit.path)?;
        let temp = format!(".castle-edit-{}", uuid::Uuid::new_v4());
        let mut file = File::from(openat(
            &dir,
            temp.as_str(),
            OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::from_bits_truncate(0o600),
        )?);
        let mut write = || -> Result<()> {
            file.write_all(edit.after.as_bytes())?;
            if let Some((_, mode)) = &edit.before {
                rustix::fs::fchmod(&file, Mode::from_bits_truncate(*mode as _))?;
            }
            file.sync_all()?;
            ensure!(read_at(&dir, name)? == edit.before, STALE);
            check_cancelled(run)?;
            if edit.before.is_some() {
                renameat(&dir, temp.as_str(), &dir, name)?;
            } else {
                // A create must never replace a file that arrived during review.
                linkat(&dir, temp.as_str(), &dir, name, AtFlags::empty())?;
            }
            Ok(())
        };
        let result = write();
        if result.is_err() || edit.before.is_none() {
            let _ = unlinkat(&dir, temp.as_str(), AtFlags::empty());
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChatAudit, ChatProviderKind};
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn list_and_direct_reads_exclude_paths_outside_the_selected_sources() {
        let temp = tempfile::Builder::new().prefix("repo-").tempdir().unwrap();
        let root = temp.path().join("repo");
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join(".gitignore"), "private.rs\n").unwrap();
        fs::write(root.join("src/.gitignore"), "generated.rs\n").unwrap();
        fs::write(root.join("src/main.rs"), "hello").unwrap();
        for path in [
            ".env",
            "src/private.rs",
            "src/generated.rs",
            "file.pem",
            "Library.castle",
        ] {
            fs::write(root.join(path), "hidden").unwrap();
        }
        let outside = temp.path().join("outside");
        fs::write(&outside, "outside").unwrap();
        symlink(&outside, root.join("alias")).unwrap();
        symlink(temp.path(), root.join("nested")).unwrap();
        let workspace = Workspace::open(&root).unwrap();
        assert_eq!(workspace.folder("").unwrap().list().unwrap(), ["src/"]);
        assert_eq!(
            workspace.folder("src").unwrap().list().unwrap(),
            ["main.rs"]
        );
        fs::hard_link(&outside, root.join("linked")).unwrap();
        for path in [
            "src/../../outside",
            "../outside",
            "/src/main.rs",
            "alias",
            "linked",
            "nested/outside",
            "src//main.rs",
            ".env",
            "src/private.rs",
            "src/generated.rs",
            "file.pem",
            "Library.castle",
        ] {
            assert!(workspace.read(path).is_err(), "{path}");
            assert!(workspace.prepare(path, "", "text").is_err(), "{path}");
        }
        assert_eq!(workspace.read("src/main.rs").unwrap(), "hello");
        fs::rename(&root, temp.path().join("old")).unwrap();
        fs::create_dir(&root).unwrap();
        assert!(workspace.folder("").is_err());
    }

    #[test]
    fn edits_are_reviewable_atomic_and_reject_stale_or_cancelled_changes() {
        let temp = tempfile::Builder::new().prefix("repo-").tempdir().unwrap();
        let source = temp.path().join("a.rs");
        fs::write(&source, "a\nb\na\n").unwrap();
        let workspace = Workspace::open(temp.path()).unwrap();
        let run = ChatAudit::default().begin(ChatProviderKind::Rig);
        assert!(workspace.prepare("a.rs", "a", "c").is_err());
        let edit = || workspace.prepare("a.rs", "b", "c").unwrap();
        let first = edit();
        assert!(first.diff.contains("-b\n+c\n"));
        assert_eq!(fs::read_to_string(&source).unwrap(), "a\nb\na\n");
        let concurrent = edit();
        workspace.apply(first, &run).unwrap();
        assert!(workspace.apply(concurrent, &run).is_err());
        assert_eq!(fs::read_to_string(&source).unwrap(), "a\nc\na\n");
        let create = || workspace.prepare("new.rs", "", "fn main() {}\n").unwrap();
        let stale = create();
        workspace.apply(create(), &run).unwrap();
        assert!(workspace.apply(stale, &run).is_err());
        let edit = workspace.prepare("a.rs", "c", "d").unwrap();
        run.cancel();
        assert!(workspace.apply(edit, &run).is_err());
        assert_eq!(fs::read_to_string(&source).unwrap(), "a\nc\na\n");
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 2);
    }
}
