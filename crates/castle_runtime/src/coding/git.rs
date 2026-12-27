//! Local Git operations. Paths come from Git, never from assistant commands.
//! A turn may undo only a complete, verified patch on an initially clean file.
mod worktrees;

use super::Workspace;
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashMap,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub use worktrees::{Checkout, Contents, Project, contents, project, projects, remove};
pub(super) use worktrees::{checkout_of, checkout_paths, original};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub status: String,
    pub added: usize,
    pub removed: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Status {
    pub branch: String,
    pub head: String,
    /// The commit that `changes` compare the files with.
    pub base: String,
    pub branches: Vec<String>,
    /// Remote-tracking branches already available locally, excluding aliases like origin/HEAD.
    pub remote_branches: Vec<String>,
    pub changes: Vec<Change>,
}

impl Status {
    pub fn review_bases(&self) -> impl Iterator<Item = &str> {
        self.branches
            .iter()
            .chain(&self.remote_branches)
            .map(String::as_str)
    }
}

fn command(folder: &Workspace) -> Result<Command> {
    folder.verify()?;
    let mut command = Command::new("git");
    command
        .current_dir(folder.path())
        .args([
            "--no-optional-locks",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "color.ui=false",
        ])
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_WORK_TREE")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    Ok(command)
}

fn git(folder: &Workspace, args: &[&str]) -> Result<String> {
    let out = command(folder)?
        .args(args)
        .output()
        .context("Could not run Git.")?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8(out.stdout)?)
}

pub fn root(path: &Path) -> Option<&Path> {
    path.ancestors().find(|p| p.join(".git").exists())
}

/// Added and removed lines of each file that differs from a commit.
fn counts(folder: &Workspace, base: &str) -> Result<HashMap<String, (usize, usize)>> {
    let stats = git(
        folder,
        &[
            "diff",
            "--relative",
            "--numstat",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            "-z",
            base,
            "--",
            ".",
        ],
    )?;
    Ok(stats
        .split_terminator('\0')
        .filter_map(|line| {
            let mut cols = line.splitn(3, '\t');
            let added = cols.next()?.parse().unwrap_or_default();
            let removed = cols.next()?.parse().unwrap_or_default();
            Some((cols.next()?.to_owned(), (added, removed)))
        })
        .collect())
}

/// The uncommitted changes in a checkout.
pub fn status(folder: &Workspace) -> Result<Option<Status>> {
    if root(folder.path()).is_none() {
        return Ok(None);
    }
    let branch = git(folder, &["branch", "--show-current"])?;
    let head = git(folder, &["rev-parse", "--verify", "HEAD"])
        .unwrap_or_default()
        .trim()
        .to_owned();
    let refs = git(
        folder,
        &[
            "for-each-ref",
            "--format=%(refname) %(symref)",
            "refs/heads/",
            "refs/remotes/",
        ],
    )?;
    let mut branches = Vec::new();
    let mut remote_branches = Vec::new();
    for (reference, target) in refs.lines().filter_map(|s| s.split_once(' ')) {
        if let Some(name) = reference.strip_prefix("refs/heads/") {
            branches.push(name.to_owned());
        } else if target.is_empty()
            && let Some(name) = reference.strip_prefix("refs/remotes/")
        {
            remote_branches.push(name.to_owned());
        }
    }
    let porcelain = git(
        folder,
        &[
            "status",
            "-z",
            "--porcelain=v1",
            "--no-renames",
            "--untracked-files=all",
            "--",
            ".",
        ],
    )?;
    let prefix = git(folder, &["rev-parse", "--show-prefix"])?;
    let prefix = prefix.trim_end_matches('\n');
    let counts = if head.is_empty() {
        HashMap::new()
    } else {
        counts(folder, "HEAD")?
    };
    let changes = porcelain
        .split_terminator('\0')
        .filter_map(|record| {
            let path = record.get(3..)?.strip_prefix(prefix)?;
            let (added, removed) = counts.get(path).copied().unwrap_or_default();
            Some(Change {
                path: path.to_owned(),
                status: record[..2].to_owned(),
                added,
                removed,
            })
        })
        .collect();
    let branch = if branch.trim().is_empty() {
        format!("Detached {}", head.chars().take(7).collect::<String>())
    } else {
        branch.trim().to_owned()
    };
    Ok(Some(Status {
        branch,
        base: head.clone(),
        head,
        branches,
        remote_branches,
        changes,
    }))
}

/// Everything done in a worktree since it branched off from the project,
/// committed or not. Elsewhere it is the same as `status`.
pub fn work(folder: &Workspace) -> Result<Option<Status>> {
    let Some(mut status) = status(folder)? else {
        return Ok(None);
    };
    // Git's numstat omits untracked files and needs a first commit. Count
    // the same text we preview as an all-added patch in those cases.
    for change in &mut status.changes {
        if change.status == "??" || status.head.is_empty() {
            change.added =
                source(folder, Path::new(&change.path)).map_or(0, |text| text.lines().count());
        }
    }
    let Some(base) = worktrees::fork_point(folder, &status.head) else {
        return Ok(Some(status));
    };
    let counts = counts(folder, &base)?;
    let mut uncommitted: HashMap<_, _> = status
        .changes
        .drain(..)
        .map(|change| (change.path.clone(), change))
        .collect();
    let tracked = git(
        folder,
        &[
            "diff",
            "--name-status",
            "--relative",
            "--no-renames",
            "-z",
            &base,
            "--",
            ".",
        ],
    )?;
    let mut fields = tracked.split_terminator('\0');
    let mut changes = vec![];
    while let (Some(letter), Some(path)) = (fields.next(), fields.next()) {
        let (added, removed) = counts.get(path).copied().unwrap_or_default();
        let status = uncommitted.remove(path).map(|change| change.status);
        changes.push(Change {
            path: path.to_owned(),
            status: status.unwrap_or_else(|| letter.to_owned()),
            added,
            removed,
        });
    }
    // What is left and tracked has the text it had at the start again.
    let untracked = uncommitted.into_values().filter(|c| c.status == "??");
    changes.extend(untracked);
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    status.base = base;
    status.changes = changes;
    Ok(Some(status))
}

pub fn worktree(folder: &Workspace, base: Option<&str>) -> Result<Workspace> {
    let root = root(folder.path()).context("Choose a Git repository.")?;
    let status = status(folder)?.context("No Git checkout.")?;
    let target = if let Some(name) = base {
        ensure!(
            status.branches.iter().any(|b| b == name),
            "The branch has changed. Refresh first."
        );
        format!("refs/heads/{name}")
    } else {
        "HEAD".into()
    };
    let name = format!(
        "castle-{}",
        &uuid::Uuid::new_v4().simple().to_string()[..10]
    );
    let path = root.with_file_name(&name);
    ensure!(!path.exists(), "Choose a new worktree location.");
    git(
        folder,
        &[
            "worktree",
            "add",
            "-b",
            &name,
            path.to_str().context("Invalid path.")?,
            &target,
        ],
    )?;
    Ok(same_part(folder, Workspace::open(&path)?))
}

/// The same subfolder of another checkout, or all of it without one.
fn same_part(folder: &Workspace, checkout: Workspace) -> Workspace {
    let relative = folder.path().strip_prefix(folder.checkout());
    // Another branch can have a symlink in place of the subfolder.
    if let Ok(relative) = relative
        && !relative.as_os_str().is_empty()
        && let Ok(subfolder) = Workspace::open(&checkout.path().join(relative))
        && subfolder.path().starts_with(checkout.path())
    {
        return subfolder;
    }
    checkout
}

pub fn project_file(folder: &Workspace, path: &Path) -> Result<PathBuf> {
    folder.verify()?;
    let file = folder.path().join(path).canonicalize()?;
    ensure!(
        file.starts_with(folder.path()) && file.is_file(),
        "Choose a file inside this project."
    );
    Ok(file)
}

pub fn source(folder: &Workspace, path: &Path) -> Result<String> {
    let file = project_file(folder, path)?;
    ensure!(
        file.metadata()?.len() <= 512 * 1024,
        "This file is too large to preview."
    );
    let text = std::fs::read_to_string(file)?;
    ensure!(!text.contains('\0'), "Binary file.");
    Ok(text)
}

const DIFF: [&str; 6] = [
    "diff",
    "--relative",
    "--no-renames",
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
];

fn limited(patch: &str) -> Result<String> {
    ensure!(
        patch.len() <= 1024 * 1024,
        "This diff is too large to preview."
    );
    Ok(patch.to_owned())
}

/// Git's patch for one changed file. It has none for a file it doesn't track,
/// so that one is written the way Git would.
fn patch(folder: &Workspace, status: &Status, change: &Change) -> Result<String> {
    if change.status == "??" || status.head.is_empty() {
        let text = source(folder, Path::new(&change.path))?;
        return Ok(added(&change.path, &text));
    }
    let file = [&status.base, "--", &change.path];
    limited(&git(folder, &[&DIFF[..], &file].concat())?)
}

/// Both sides of a path in a patch, quoted when Git would.
fn sides(path: &str) -> [String; 2] {
    ["a/", "b/"].map(|side| {
        let plain = !path.contains(|c: char| c.is_control() || matches!(c, '"' | '\\'));
        if plain {
            return format!("{side}{path}");
        }
        let mut quoted = format!("\"{side}");
        for c in path.chars() {
            match c {
                '"' | '\\' => quoted.extend(['\\', c]),
                c if c.is_control() => quoted.push_str(&format!("\\{:03o}", u32::from(c))),
                c => quoted.push(c),
            }
        }
        quoted + "\""
    })
}

/// Stands in for a patch that can't be shown, so that its file is still listed.
pub fn unreadable(path: &str) -> String {
    let [old, new] = sides(path);
    format!("diff --git {old} {new}\nBinary files {old} and {new} differ\n")
}

fn added(path: &str, text: &str) -> String {
    let [old, new] = sides(path);
    let mut patch = format!("diff --git {old} {new}\nnew file mode 100644\n");
    if text.is_empty() {
        return patch;
    }
    let count = text.lines().count();
    patch.push_str(&format!(
        "--- /dev/null\n+++ {new}\n@@ -0,0 +1,{count} @@\n"
    ));
    for line in text.split_inclusive('\n') {
        patch.push('+');
        patch.push_str(line);
    }
    if !text.ends_with('\n') {
        patch.push_str("\n\\ No newline at end of file\n");
    }
    patch
}

pub fn diff(folder: &Workspace, path: &str) -> Result<String> {
    let status = status(folder)?.context("No Git checkout.")?;
    let change = status
        .changes
        .iter()
        .find(|f| f.path == path)
        .context("The file has changed. Refresh first.")?;
    patch(folder, &status, change)
}

/// The patch of each of `changes`, the same as `diff` gives for it. Git is
/// asked once for all of them, and again only for a file it reports its own way.
pub fn patches(folder: &Workspace, status: &Status, changes: &[Change]) -> Vec<Result<String>> {
    let all = if status.head.is_empty() {
        String::new()
    } else {
        // Text that isn't UTF-8 fails here, and then only for its own file.
        git(folder, &[&DIFF[..], &[&status.base, "--", "."]].concat()).unwrap_or_default()
    };
    // Lines of a file always follow a sign or a space.
    let mut starts: Vec<_> = all
        .match_indices("\ndiff --git ")
        .map(|(i, _)| i + 1)
        .collect();
    if !all.is_empty() {
        starts.insert(0, 0);
    }
    let ends = starts.iter().skip(1).copied().chain([all.len()]);
    let mut found = HashMap::new();
    for (&start, end) in starts.iter().zip(ends) {
        let text = &all[start..end];
        // A file that changed type has two patches.
        found
            .entry(text.lines().next())
            .and_modify(|one| *one = None)
            .or_insert(Some(text));
    }
    changes
        .iter()
        .map(|change| {
            let header = format!("diff --git a/{0} b/{0}", change.path);
            match found.get(&Some(header.as_str())) {
                Some(Some(text)) => limited(text),
                _ => patch(folder, status, change),
            }
        })
        .collect()
}

/// A patch between two versions of a project file, headed the way `diff` heads
/// it. Git makes both, so an unchanged edit compares equal line for line.
pub(super) fn compare(folder: &Workspace, path: &str, before: &str, after: &str) -> Result<String> {
    let temp = tempfile::tempdir()?;
    std::fs::write(temp.path().join("before"), before)?;
    std::fs::write(temp.path().join("after"), after)?;
    let out = command(folder)?
        .args(["diff", "--no-index", "--no-ext-diff", "--no-textconv"])
        .args(["--no-color", "--"])
        .args(["before", "after"].map(|name| temp.path().join(name)))
        .output()
        .context("Could not run Git.")?;
    let text = String::from_utf8(out.stdout)?;
    let (_, hunks) = text.split_once("\n@@ ").context("No text changes.")?;
    let old = if before.is_empty() {
        "/dev/null".into()
    } else {
        format!("a/{path}")
    };
    Ok(format!(
        "diff --git a/{path} b/{path}\n--- {old}\n+++ b/{path}\n@@ {hunks}"
    ))
}

// Only accept a normal single-file update whose complete hunks match the
// server's turn diff. Pre-existing, staged, moved and binary files are excluded.
pub fn matches_turn(path: &str, patch: &str, turn: &str) -> bool {
    if path.contains(['\n', '\r']) || patch.len() > 1024 * 1024 {
        return false;
    }
    let header = format!("diff --git a/{path} b/{path}\n");
    let Some((_, body)) = patch
        .strip_prefix(&header)
        .and_then(|p| p.split_once("\n@@ "))
    else {
        return false;
    };
    if !patch
        .lines()
        .any(|l| l.trim_end_matches('\t') == format!("--- a/{path}"))
        || !patch
            .lines()
            .any(|l| l.trim_end_matches('\t') == format!("+++ b/{path}"))
        || patch.contains("\ndiff --git ")
        || patch.contains("\nold mode ")
    {
        return false;
    }
    turn.split_inclusive('\n')
        .scan(0, |start, line| {
            let offset = *start;
            *start += line.len();
            Some((offset, line))
        })
        .any(|(offset, line)| {
            if line != header {
                return false;
            }
            let entry = turn[offset..]
                .split("\ndiff --git ")
                .next()
                .unwrap_or_default();
            entry.split_once("\n@@ ").is_some_and(|(_, hunks)| {
                hunks.trim_end_matches('\n') == body.trim_end_matches('\n')
            })
        })
}

pub fn undo(
    folder: &Workspace,
    before: &Status,
    path: &str,
    preview: &str,
    turn: &str,
) -> Result<()> {
    ensure!(
        root(folder.path()) == Some(folder.path()),
        "Open the repository root to undo changes."
    );
    ensure!(
        !before.head.is_empty() && !before.changes.iter().any(|c| c.path == path),
        "This file already had changes."
    );
    let now = status(folder)?.context("The repository is missing.")?;
    ensure!(
        now.head == before.head
            && now.branch == before.branch
            && now
                .changes
                .iter()
                .any(|c| c.path == path && c.status == " M"),
        "Only unstaged edits on the original branch can be undone."
    );
    ensure!(
        matches_turn(path, preview, turn) && diff(folder, path)? == preview,
        "The file changed or does not match the turn. No changes were made."
    );
    let mut child = command(folder)?
        .args(["apply", "--reverse", "--whitespace=nowarn", "-"])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    child
        .stdin
        .take()
        .context("Git is unavailable.")?
        .write_all(preview.as_bytes())?;
    let out = child.wait_with_output()?;
    ensure!(
        out.status.success(),
        "Could not reverse this patch. {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}

/// A repository with one commit, and a worktree of it.
#[cfg(test)]
pub(super) fn project_with_worktree(root: &Path) -> (Workspace, Workspace) {
    let path = root.join("repo");
    std::fs::create_dir(&path).unwrap();
    git(&Workspace::open(&path).unwrap(), &["init", "-b", "main"]).unwrap();
    std::fs::write(path.join("file"), "base\n").unwrap();
    let repo = Workspace::open(&path).unwrap();
    tests::commit(&repo);
    let linked = worktree(&repo, None).unwrap();
    (repo, linked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    pub(super) fn commit(folder: &Workspace) {
        git(folder, &["add", "."]).unwrap();
        git(
            folder,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=t@example.org",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                "base",
            ],
        )
        .unwrap();
    }

    #[test]
    fn remote_review_bases_exclude_symbolic_refs_and_stay_out_of_local_branches() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, _) = project_with_worktree(dir.path());
        let remote = "refs/remotes/origin/release/next";
        git(&repo, &["update-ref", remote, "HEAD"]).unwrap();
        git(&repo, &["symbolic-ref", "refs/remotes/origin/HEAD", remote]).unwrap();
        let status = status(&repo).unwrap().unwrap();
        assert_eq!(status.remote_branches, ["origin/release/next"]);
        assert!(status.review_bases().any(|b| b == "main"));
        assert!(!status.branches.iter().any(|b| b.starts_with("origin/")));
    }

    #[test]
    fn worktree_uses_the_selected_branch_and_preserves_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        fs::create_dir(&root).unwrap();
        let w = Workspace::open(&root).unwrap();
        git(&w, &["init", "-b", "main"]).unwrap();
        fs::create_dir(root.join("src")).unwrap();
        let file = root.join("src/file");
        fs::write(&file, "base").unwrap();
        commit(&w);
        fs::write(&file, "my work").unwrap();
        let sub = Workspace::open(&root.join("src")).unwrap();
        assert_eq!(status(&sub).unwrap().unwrap().changes[0].path, "file");
        assert!(worktree(&sub, Some("unknown")).is_err());
        let next = worktree(&sub, Some("main")).unwrap();
        assert_ne!(next.git_root, sub.git_root);
        assert!(next.path().ends_with("src"));
        assert_eq!(source(&next, Path::new("file")).unwrap(), "base");
        assert!(source(&next, &file).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "my work");
    }

    #[test]
    fn undo_requires_an_exact_clean_baseline_and_leaves_other_work_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let w = Workspace::open(dir.path()).unwrap();
        git(&w, &["init", "-b", "main"]).unwrap();
        let file = w.path().join("hello world.rs");
        fs::write(&file, "one\n").unwrap();
        commit(&w);
        let untouched = w.path().join("unsaved.txt");
        fs::write(&untouched, "mine").unwrap();
        let before = status(&w).unwrap().unwrap();
        fs::write(&file, "two\n").unwrap();
        let changed = status(&w).unwrap().unwrap();
        assert_eq!(changed.changes[0].added, 1);
        let path = "hello world.rs";
        let patch = diff(&w, path).unwrap();
        assert!(undo(&w, &changed, path, &patch, &patch).is_err());
        assert!(undo(&w, &before, path, &patch, "").is_err());
        fs::write(&file, "three\n").unwrap();
        assert!(undo(&w, &before, path, &patch, &patch).is_err());
        fs::write(&file, "two\n").unwrap();
        undo(&w, &before, path, &patch, &patch).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "one\n");
        assert_eq!(fs::read_to_string(&untouched).unwrap(), "mine");
    }

    #[test]
    fn work_counts_new_text_files_before_and_after_the_first_commit() {
        let dir = tempfile::tempdir().unwrap();
        let w = Workspace::open(dir.path()).unwrap();
        git(&w, &["init", "-b", "main"]).unwrap();
        fs::write(w.path().join("first"), "one\ntwo").unwrap();
        git(&w, &["add", "first"]).unwrap();
        let initial = work(&w).unwrap().unwrap();
        assert_eq!(initial.changes[0].added, 2);
        commit(&w);
        fs::write(w.path().join("new"), "three\n").unwrap();
        fs::write(w.path().join("binary"), b"\0\n").unwrap();
        let changed = work(&w).unwrap().unwrap();
        let added = |path| {
            changed
                .changes
                .iter()
                .find(|c| c.path == path)
                .unwrap()
                .added
        };
        assert_eq!(added("new"), 1);
        assert_eq!(added("binary"), 0);
    }

    #[test]
    fn patches_match_each_files_own_diff() {
        let dir = tempfile::tempdir().unwrap();
        let w = Workspace::open(dir.path()).unwrap();
        git(&w, &["init", "-b", "main"]).unwrap();
        for name in ["a.rs", "hello world.rs", "zażółć.rs", "gone.rs"] {
            fs::write(w.path().join(name), "one\ndiff --git a/x b/x\n").unwrap();
        }
        fs::write(w.path().join("latin.txt"), "plain\n").unwrap();
        commit(&w);
        for name in ["a.rs", "hello world.rs", "zażółć.rs"] {
            fs::write(w.path().join(name), "two\ndiff --git a/x b/x\n").unwrap();
        }
        fs::remove_file(w.path().join("gone.rs")).unwrap();
        fs::write(w.path().join("new.rs"), "first\nlast").unwrap();
        fs::write(w.path().join("empty.rs"), "").unwrap();
        let read = || {
            let status = status(&w).unwrap().unwrap();
            let patches = patches(&w, &status, &status.changes);
            let paths = status.changes.into_iter().map(|change| change.path);
            paths.zip(patches).collect::<Vec<_>>()
        };
        let found = read();
        assert_eq!(found.len(), 6);
        for (path, patch) in &found {
            assert_eq!(patch.as_ref().unwrap(), &diff(&w, path).unwrap(), "{path}");
        }
        let new = found.iter().find(|(path, _)| path == "new.rs").unwrap();
        assert_eq!(
            new.1.as_ref().unwrap(),
            "diff --git a/new.rs b/new.rs\nnew file mode 100644\n--- /dev/null\n+++ b/new.rs\n\
             @@ -0,0 +1,2 @@\n+first\n+last\n\\ No newline at end of file\n"
        );

        // One unreadable file leaves the others alone.
        fs::write(w.path().join("latin.txt"), b"caf\xe9\n").unwrap();
        let failed: Vec<_> = read()
            .into_iter()
            .filter(|(_, patch)| patch.is_err())
            .map(|(path, _)| path)
            .collect();
        assert_eq!(failed, ["latin.txt"]);
    }

    #[test]
    fn a_new_files_patch_quotes_an_unusual_path() {
        assert_eq!(
            added("a\"b\t.rs", "x\n").lines().next(),
            Some(r#"diff --git "a/a\"b\011.rs" "b/a\"b\011.rs""#)
        );
    }
}
