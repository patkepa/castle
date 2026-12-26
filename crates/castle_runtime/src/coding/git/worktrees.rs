//! Finds the checkouts that share one repository, and removes linked ones.
//! Git decides what a worktree is. Folder names never do.
use super::{Status, git, root, same_part, status};
use crate::coding::Workspace;
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    pub path: PathBuf,
    /// Nothing when no branch is checked out.
    pub branch: Option<String>,
    /// A linked worktree can be removed. The original checkout can't.
    pub linked: bool,
}

/// A repository, or a plain folder someone works in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub path: PathBuf,
    pub checkouts: Vec<Checkout>,
}

/// What removing a worktree would delete.
#[derive(Clone, Debug)]
pub struct Contents {
    pub status: Status,
    /// The latest commit is on no branch or tag, so only this checkout has it.
    pub unreferenced: bool,
    index: [u8; 32],
    files: Vec<FileState>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum FileState {
    Missing,
    Link(PathBuf),
    File([u8; 32]),
}

// Git's line counts can't distinguish edits of the same size, and don't
// describe untracked files at all. Read links themselves, never their targets.
fn file_state(path: &Path) -> Result<FileState> {
    let metadata = match path.symlink_metadata() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(FileState::Missing);
        }
        result => result?,
    };
    if metadata.is_symlink() {
        return Ok(FileState::Link(path.read_link()?));
    }
    ensure!(
        metadata.is_file(),
        "Cannot verify changes to {}",
        path.display()
    );
    let mut digest = Sha256::new();
    std::io::copy(&mut std::fs::File::open(path)?, &mut digest)?;
    Ok(FileState::File(digest.finalize().into()))
}

/// The original checkout that a worktree root was made from, or the root.
pub(in crate::coding) fn original(root: &Path) -> PathBuf {
    let linked = || {
        // The original has a directory here, which can't be read as text.
        let link = std::fs::read_to_string(root.join(".git")).ok()?;
        let private = root.join(link.trim_end().strip_prefix("gitdir: ")?);
        let worktrees = private.parent()?;
        if worktrees.file_name()? != "worktrees" {
            return None;
        }
        let shared = worktrees.parent()?;
        // A bare repository has no checkout of its own.
        let original = if shared.file_name()? == ".git" {
            shared.parent()?
        } else {
            shared
        };
        original.canonicalize().ok()
    };
    linked().unwrap_or_else(|| root.to_owned())
}

/// The repositories in a folder. A worktree counts towards the repository it
/// was made from, wherever that is.
pub fn projects(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut found = vec![];
    for entry in std::fs::read_dir(folder)? {
        let Ok(path) = entry?.path().canonicalize() else {
            continue;
        };
        if path.join(".git").exists() {
            let project = original(&path);
            if !found.contains(&project) {
                found.push(project);
            }
        }
    }
    Ok(found)
}

/// A project with every checkout that is still on disk, the original first.
pub fn project(path: &Path) -> Project {
    let checkouts = checkouts(path).unwrap_or_else(|_| {
        vec![Checkout {
            path: path.to_owned(),
            branch: None,
            linked: false,
        }]
    });
    Project {
        path: path.to_owned(),
        checkouts,
    }
}

fn checkouts(project: &Path) -> Result<Vec<Checkout>> {
    let folder = Workspace::open(project)?;
    let list = git(&folder, &["worktree", "list", "--porcelain", "-z"])?;
    let mut checkouts = vec![];
    for (index, record) in list.split_terminator("\0\0").enumerate() {
        let field = |name| record.split('\0').find_map(|line| line.strip_prefix(name));
        let present = !record.split('\0').any(|line| line == "bare");
        if present
            && let Some(path) = field("worktree ")
            && let Ok(path) = Path::new(path).canonicalize()
        {
            checkouts.push(Checkout {
                path,
                branch: field("branch refs/heads/").map(String::from),
                linked: index > 0,
            });
        }
    }
    ensure!(!checkouts.is_empty(), "No checkouts.");
    Ok(checkouts)
}

/// Every checkout of the folder's project.
pub(in crate::coding) fn checkout_paths(folder: &Workspace) -> Vec<PathBuf> {
    if folder.git_root.is_none() {
        return vec![];
    }
    let checkouts = checkouts(folder.project()).unwrap_or_default();
    checkouts
        .into_iter()
        .map(|checkout| checkout.path)
        .collect()
}

/// The checkout of the folder's project that holds a path, which doesn't have
/// to exist. Nothing for a path outside the project.
pub(in crate::coding) fn checkout_of(folder: &Workspace, path: &Path) -> Option<Workspace> {
    if !path.is_absolute() {
        return None;
    }
    let existing = path.ancestors().find_map(|path| path.canonicalize().ok())?;
    let root = root(&existing)?;
    if root == folder.checkout() {
        return Some(folder.clone());
    }
    let mut checkouts = checkouts(folder.project()).ok()?.into_iter();
    let found = checkouts.find(|checkout| checkout.path == root)?;
    Some(same_part(folder, Workspace::open(&found.path).ok()?))
}

/// The last commit a worktree shares with its project, unless that is its own
/// latest one.
pub(super) fn fork_point(folder: &Workspace, head: &str) -> Option<String> {
    if !folder.in_worktree() || head.is_empty() {
        return None;
    }
    let project = Workspace::open(folder.project()).ok()?;
    let tip = git(&project, &["rev-parse", "--verify", "HEAD"]).ok()?;
    let base = git(folder, &["merge-base", head, tip.trim()]).ok()?;
    let base = base.trim();
    (!base.is_empty() && base != head).then(|| base.to_owned())
}

pub fn contents(worktree: &Workspace) -> Result<Contents> {
    let status = status(worktree)?.context("No Git checkout.")?;
    let unreferenced = !status.head.is_empty()
        && git(
            worktree,
            &["for-each-ref", "--count=1", "--contains", &status.head],
        )?
        .is_empty();
    // The staged version can change independently of the working copy.
    let index = git(worktree, &["ls-files", "--stage"])?;
    let files = status
        .changes
        .iter()
        .map(|change| file_state(&worktree.path().join(&change.path)))
        .collect::<Result<_>>()?;
    Ok(Contents {
        status,
        unreferenced,
        index: Sha256::digest(index).into(),
        files,
    })
}

/// Deletes a linked worktree and leaves its branch. `seen` is what the person
/// agreed to lose. Anything that changed since then stops the removal.
pub fn remove(worktree: &Workspace, seen: &Contents) -> Result<()> {
    let path = worktree.path();
    ensure!(
        worktree.git_root.as_deref() == Some(path) && worktree.project() != path,
        "Only a linked worktree can be removed."
    );
    let project = Workspace::open(worktree.project())?;
    ensure!(
        !checkouts(project.path())?
            .iter()
            .any(|other| other.path != path && other.path.starts_with(path)),
        "Another worktree is inside this one. Remove that one first."
    );
    let now = contents(worktree)?;
    ensure!(
        now.status.head == seen.status.head
            && now.status.branch == seen.status.branch
            && now.status.changes == seen.status.changes
            && now.index == seen.index
            && now.files == seen.files
            && now.unreferenced == seen.unreferenced,
        "The worktree changed in the meantime. Nothing was removed."
    );
    let mut args = vec!["worktree", "remove"];
    if !now.status.changes.is_empty() {
        args.push("--force");
    }
    args.extend(["--", path.to_str().context("Invalid path.")?]);
    git(&project, &args)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{patches, tests::commit, work, worktree};
    use super::*;
    use std::fs;

    fn repository(path: &Path) -> Workspace {
        fs::create_dir_all(path).unwrap();
        let folder = Workspace::open(path).unwrap();
        git(&folder, &["init", "-b", "main"]).unwrap();
        fs::write(path.join("file"), "base").unwrap();
        fs::write(path.join(".gitignore"), "ignored\n").unwrap();
        commit(&folder);
        Workspace::open(path).unwrap()
    }

    #[test]
    fn worktrees_belong_to_the_repository_they_were_made_from() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().canonicalize().unwrap();
        let repo = repository(&folder.join("repo"));
        fs::create_dir_all(folder.join("repo/src")).unwrap();
        fs::create_dir(folder.join("notes")).unwrap();
        let other = repository(&folder.join("other"));
        let linked = worktree(&repo, None).unwrap();

        assert_eq!(linked.project(), repo.path());
        let sub = Workspace::open(&folder.join("repo/src")).unwrap();
        assert_eq!(sub.project(), repo.path());
        let plain = Workspace::open(&folder.join("notes")).unwrap();
        assert_eq!(plain.project(), plain.path());

        let mut found = projects(&folder).unwrap();
        found.sort();
        assert_eq!(found, [other.path(), repo.path()]);
        let branch = linked.path().file_name().unwrap().to_str().unwrap();
        assert_eq!(
            project(repo.path()).checkouts,
            [
                Checkout {
                    path: repo.path().to_owned(),
                    branch: Some("main".into()),
                    linked: false,
                },
                Checkout {
                    path: linked.path().to_owned(),
                    branch: Some(branch.into()),
                    linked: true,
                },
            ]
        );
        // A folder deleted without Git is not a checkout any more.
        fs::remove_dir_all(linked.path()).unwrap();
        assert_eq!(project(repo.path()).checkouts.len(), 1);
        assert_eq!(project(plain.path()).checkouts.len(), 1);
    }

    #[test]
    fn removing_a_worktree_keeps_its_branch_and_the_original() {
        let temp = tempfile::tempdir().unwrap();
        let repo = repository(&temp.path().join("repo"));
        let linked = worktree(&repo, None).unwrap();
        let branch = contents(&linked).unwrap().status.branch;
        fs::write(linked.path().join("ignored"), "cache").unwrap();
        let seen = contents(&linked).unwrap();
        assert!(seen.status.changes.is_empty() && !seen.unreferenced);

        remove(&linked, &seen).unwrap();
        assert!(!linked.path().exists());
        let status = status(&repo).unwrap().unwrap();
        assert!(status.branches.contains(&branch));
        assert!(remove(&repo, &contents(&repo).unwrap()).is_err());
        assert!(repo.path().join("file").exists());
    }

    #[test]
    fn removes_only_the_changes_that_were_shown() {
        let temp = tempfile::tempdir().unwrap();
        let repo = repository(&temp.path().join("repo"));
        let linked = worktree(&repo, None).unwrap();
        let clean = contents(&linked).unwrap();
        fs::write(linked.path().join("new"), "work").unwrap();
        assert!(remove(&linked, &clean).is_err());
        assert!(linked.path().join("new").exists());

        let seen = contents(&linked).unwrap();
        assert_eq!(seen.status.changes.len(), 1);
        // An ignored folder doesn't show up as a change.
        let inside = linked.path().join("ignored");
        let path = inside.to_str().unwrap();
        git(&linked, &["worktree", "add", "--detach", path]).unwrap();
        assert!(remove(&linked, &seen).is_err());
        assert!(inside.join("file").exists());
        git(&linked, &["worktree", "remove", path]).unwrap();

        remove(&linked, &seen).unwrap();
        assert!(!linked.path().exists());
    }

    #[test]
    fn removal_preserves_edits_with_unchanged_line_counts() {
        let temp = tempfile::tempdir().unwrap();
        let repo = repository(&temp.path().join("repo"));
        let linked = worktree(&repo, None).unwrap();
        let file = linked.path().join("file");
        fs::write(&file, "first").unwrap();
        let seen = contents(&linked).unwrap();
        fs::write(&file, "later").unwrap();
        assert!(remove(&linked, &seen).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"later");
    }

    #[test]
    fn removal_preserves_edits_to_an_existing_untracked_file() {
        let temp = tempfile::tempdir().unwrap();
        let repo = repository(&temp.path().join("repo"));
        let linked = worktree(&repo, None).unwrap();
        let file = linked.path().join("draft");
        fs::write(&file, [0, 1]).unwrap();
        let seen = contents(&linked).unwrap();
        fs::write(&file, [0, 2]).unwrap();
        assert!(remove(&linked, &seen).is_err());
        assert_eq!(fs::read(&file).unwrap(), [0, 2]);
    }

    #[test]
    fn removal_preserves_changed_staged_content_with_the_same_working_copy() {
        let temp = tempfile::tempdir().unwrap();
        let repo = repository(&temp.path().join("repo"));
        let linked = worktree(&repo, None).unwrap();
        let file = linked.path().join("file");
        let stage = |text: &str| {
            fs::write(&file, text).unwrap();
            git(&linked, &["add", "file"]).unwrap();
            fs::write(&file, "working copy").unwrap();
        };
        stage("first");
        let seen = contents(&linked).unwrap();
        stage("later");
        assert!(remove(&linked, &seen).is_err());
        assert_eq!(git(&linked, &["show", ":file"]).unwrap(), "later");
    }

    #[test]
    fn notices_commits_that_no_branch_has() {
        let temp = tempfile::tempdir().unwrap();
        let repo = repository(&temp.path().join("repo"));
        let linked = worktree(&repo, None).unwrap();
        git(&linked, &["checkout", "--detach"]).unwrap();
        assert!(!contents(&linked).unwrap().unreferenced);
        fs::write(linked.path().join("file"), "next").unwrap();
        commit(&linked);
        assert!(contents(&linked).unwrap().unreferenced);
    }

    #[test]
    fn a_worktree_shows_committed_and_uncommitted_work() {
        let temp = tempfile::tempdir().unwrap();
        let repo = repository(&temp.path().join("repo"));
        let linked = worktree(&repo, None).unwrap();
        assert!(linked.in_worktree() && !repo.in_worktree());
        fs::write(linked.path().join("file"), "first edit\n").unwrap();
        fs::write(linked.path().join("added"), "text\n").unwrap();
        commit(&linked);
        fs::write(linked.path().join("file"), "first edit\nsecond edit\n").unwrap();
        fs::write(linked.path().join("new"), "text\n").unwrap();
        // The project moves on in the meantime.
        fs::write(repo.path().join("elsewhere"), "text\n").unwrap();
        commit(&repo);

        let now = work(&linked).unwrap().unwrap();
        let found: Vec<_> = now.changes.iter().map(|c| (&*c.path, &*c.status)).collect();
        assert_eq!(found, [("added", "A"), ("file", " M"), ("new", "??")]);
        assert_eq!((now.changes[1].added, now.changes[1].removed), (2, 1));
        assert_ne!(now.base, now.head);
        let texts = patches(&linked, &now, &now.changes);
        assert!(texts[0].as_ref().unwrap().contains("new file mode"));
        assert!(texts[1].as_ref().unwrap().contains("+second edit"));
        assert!(texts[1].as_ref().unwrap().contains("-base"));
        assert!(texts[2].as_ref().unwrap().contains("+text"));
        // Undo and the start of a turn still see uncommitted edits only.
        let uncommitted = status(&linked).unwrap().unwrap();
        assert_eq!(uncommitted.changes.len(), 2);
        assert_eq!(uncommitted.base, uncommitted.head);
    }

    #[test]
    fn work_is_uncommitted_edits_without_a_worktree_or_a_common_commit() {
        let temp = tempfile::tempdir().unwrap();
        let repo = repository(&temp.path().join("repo"));
        let linked = worktree(&repo, None).unwrap();
        git(&linked, &["checkout", "--orphan", "fresh"]).unwrap();
        commit(&linked);
        for folder in [&repo, &linked] {
            fs::write(folder.path().join("file"), "edit").unwrap();
            let work = work(folder).unwrap().unwrap();
            assert_eq!(work.base, work.head);
            assert_eq!(work.changes, status(folder).unwrap().unwrap().changes);
            assert_eq!(work.changes.len(), 1);
        }
    }

    #[test]
    fn a_conflicted_file_is_listed_once() {
        let temp = tempfile::tempdir().unwrap();
        let repo = repository(&temp.path().join("repo"));
        let linked = worktree(&repo, None).unwrap();
        for text in ["ours", "theirs"] {
            git(&linked, &["checkout", "-B", text, "main"]).unwrap();
            fs::write(linked.path().join("file"), text).unwrap();
            commit(&linked);
        }
        assert!(git(&linked, &["merge", "ours"]).is_err());
        let now = work(&linked).unwrap().unwrap();
        let found: Vec<_> = now.changes.iter().map(|c| (&*c.path, &*c.status)).collect();
        assert_eq!(found, [("file", "UU")]);
    }

    #[test]
    fn an_edit_that_was_taken_back_is_no_change() {
        let temp = tempfile::tempdir().unwrap();
        let repo = repository(&temp.path().join("repo"));
        let linked = worktree(&repo, None).unwrap();
        fs::write(linked.path().join("file"), "edit").unwrap();
        commit(&linked);
        fs::write(linked.path().join("file"), "base").unwrap();
        assert_eq!(status(&linked).unwrap().unwrap().changes.len(), 1);
        assert!(work(&linked).unwrap().unwrap().changes.is_empty());
    }

    #[test]
    fn finds_the_checkout_that_holds_a_path() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().canonicalize().unwrap();
        let repo = repository(&folder.join("repo"));
        fs::create_dir(repo.path().join("src")).unwrap();
        fs::write(repo.path().join("src/lib"), "text").unwrap();
        commit(&repo);
        let other = repository(&folder.join("other"));
        let linked = worktree(&repo, None).unwrap();
        let inside = repo.path().join(".claude/worktrees/x");
        let path = inside.to_str().unwrap();
        git(&repo, &["worktree", "add", "-b", "x", path]).unwrap();

        let found = |from: &Workspace, path: &Path| {
            checkout_of(from, path).map(|checkout| checkout.path().to_owned())
        };
        let same = Some(repo.path().to_owned());
        assert_eq!(found(&repo, &repo.path().join("file")), same);
        assert_eq!(found(&repo, &repo.path().join("gone/for/good")), same);
        let sibling = Some(linked.path().to_owned());
        assert_eq!(found(&repo, linked.path()), sibling);
        assert_eq!(found(&repo, &linked.path().join("deleted")), sibling);
        assert_eq!(found(&repo, &inside.join("src/lib")), Some(inside.clone()));
        // A chat that started in a worktree can also move to the original.
        assert_eq!(found(&linked, repo.path()), same);
        assert_eq!(found(&repo, &other.path().join("file")), None);
        assert_eq!(found(&repo, &folder), None);
        // Part of a project stays the same part of it.
        let part = Workspace::open(&repo.path().join("src")).unwrap();
        assert_eq!(
            found(&part, &linked.path().join("file")),
            Some(linked.path().join("src"))
        );
        assert_eq!(
            found(&part, &repo.path().join("file")),
            Some(part.path().to_owned())
        );
        // A folder can claim to be a worktree. Git's own list decides.
        let fake = folder.join("fake");
        fs::create_dir(&fake).unwrap();
        fs::copy(linked.path().join(".git"), fake.join(".git")).unwrap();
        assert_eq!(found(&repo, &fake.join("file")), None);
    }
}
