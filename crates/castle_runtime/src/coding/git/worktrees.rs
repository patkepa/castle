//! Finds the checkouts that share one repository, and removes linked ones.
//! Git decides what a worktree is. Folder names never do.
use super::{Status, git, status};
use crate::coding::Workspace;
use anyhow::{Context, Result, ensure};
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

pub fn contents(worktree: &Workspace) -> Result<Contents> {
    let status = status(worktree)?.context("No Git checkout.")?;
    let unreferenced = !status.head.is_empty()
        && git(
            worktree,
            &["for-each-ref", "--count=1", "--contains", &status.head],
        )?
        .is_empty();
    Ok(Contents {
        status,
        unreferenced,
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
    use super::super::{tests::commit, worktree};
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
}
