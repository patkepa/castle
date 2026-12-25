//! Where an agent works: its chat's folder, or a worktree of the same project
//! that it moved to.
use super::{Update, Workspace, git};
use std::path::{Path, PathBuf};

pub(super) struct Place {
    folder: Workspace,
    worktree: Option<Workspace>,
    /// A resumed chat can have been in a worktree before. Until its agent does
    /// something, this doesn't know.
    known: bool,
    /// The project's checkouts when the turn began, or as last seen.
    seen: Vec<PathBuf>,
}

impl Place {
    pub(super) fn new(folder: Workspace) -> Self {
        Self {
            folder,
            worktree: None,
            known: false,
            seen: vec![],
        }
    }

    /// Call this before the agent can make a worktree.
    pub(super) fn begin_turn(&mut self) {
        self.seen = git::checkout_paths(&self.folder);
    }

    pub(super) fn current(&self) -> &Workspace {
        self.worktree.as_ref().unwrap_or(&self.folder)
    }

    /// The agent changed a file. Its work is wherever that file is.
    pub(super) fn edited(&mut self, path: &Path) -> Option<Update> {
        if self.known && self.holds(path) {
            return None;
        }
        let found = git::checkout_of(&self.folder, path)?;
        let worktree = (found.path() != self.folder.path()).then_some(found);
        self.move_to(worktree)
    }

    /// The agent is in a folder, as when it ran a command there. Agents also
    /// do that in the project while they work elsewhere, so this never moves
    /// the chat back.
    pub(super) fn entered(&mut self, path: &Path) -> Option<Update> {
        if self.holds(path) {
            return None;
        }
        let found = git::checkout_of(&self.folder, path)?;
        if found.path() == self.folder.path() {
            return None;
        }
        self.move_to(Some(found))
    }

    /// The agent ran a command, which can have failed after its first part. If
    /// it made a worktree, the work goes on there. Git says which one is new.
    /// Its name only tells it from one that another chat made meanwhile.
    pub(super) fn ran(&mut self, command: &str) -> Option<Update> {
        if !command.contains("worktree add") {
            return None;
        }
        let now = git::checkout_paths(&self.folder);
        let before = std::mem::replace(&mut self.seen, now.clone());
        let new: Vec<_> = now.iter().filter(|path| !before.contains(path)).collect();
        let named = |path: &&&PathBuf| {
            let name = path.file_name().and_then(|name| name.to_str());
            name.is_some_and(|name| command.contains(name))
        };
        let made = match (new.iter().rev().find(named), new.as_slice()) {
            (Some(path), _) | (None, [path]) => path,
            _ => return None,
        };
        let worktree = git::checkout_of(&self.folder, made)?;
        self.move_to(Some(worktree))
    }

    /// A diff that names files as seen from the chat's folder, as seen from the
    /// worktree instead. Undo compares it with Git's own patch there.
    pub(super) fn localize(&self, diff: &str) -> String {
        let Some(worktree) = &self.worktree else {
            return diff.to_owned();
        };
        let mut roots = vec![worktree.path()];
        roots.extend(worktree.path().strip_prefix(self.folder.path()));
        let names = roots
            .iter()
            .flat_map(|root| ["a/", "b/"].map(|side| (format!("{side}{}/", root.display()), side)));
        let names: Vec<_> = names.collect();
        diff.split_inclusive('\n')
            .map(|line| {
                let header = ["diff --git a/", "--- a/", "+++ b/"];
                if !header.iter().any(|start| line.starts_with(start)) {
                    return line.to_owned();
                }
                let line = line.to_owned();
                names
                    .iter()
                    .fold(line, |line, (name, side)| line.replace(name, side))
            })
            .collect()
    }

    /// Asks Git nothing, as most work stays where it is.
    fn holds(&self, path: &Path) -> bool {
        git::root(path) == Some(self.current().checkout())
    }

    fn move_to(&mut self, worktree: Option<Workspace>) -> Option<Update> {
        let path = |place: &Option<Workspace>| place.as_ref().map(|w| w.path().to_owned());
        let same = self.known && path(&worktree) == path(&self.worktree);
        self.known = true;
        self.worktree.clone_from(&worktree);
        (!same).then_some(Update::Worktree(worktree))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(update: Option<Update>) -> Option<Option<PathBuf>> {
        match update? {
            Update::Worktree(place) => Some(place.map(|place| place.path().to_owned())),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn moves_only_to_checkouts_of_the_same_project() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (repo, linked) = git::project_with_worktree(&root);
        std::fs::create_dir(root.join("else")).unwrap();
        let (other, _) = git::project_with_worktree(&root.join("else"));
        let there = Some(Some(linked.path().to_owned()));
        let (here, inside) = (repo.path().join("file"), linked.path().join("new/file"));

        let mut place = Place::new(repo.clone());
        // A command in the project says nothing about a chat that moved before.
        assert_eq!(moved(place.entered(repo.path())), None);
        assert_eq!(moved(place.edited(&here)), Some(None));
        assert_eq!(moved(place.edited(&here)), None);
        assert_eq!(moved(place.edited(&inside)), there);
        assert_eq!(place.current().path(), linked.path());
        assert_eq!(moved(place.edited(&inside)), None);
        for elsewhere in [other.path().join("file"), root.join("file")] {
            assert_eq!(moved(place.edited(&elsewhere)), None);
        }
        assert_eq!(moved(place.entered(repo.path())), None);
        assert_eq!(place.current().path(), linked.path());
        assert_eq!(moved(place.edited(&here)), Some(None));
        assert_eq!(moved(place.entered(linked.path())), there);
        assert!(place.entered(other.path()).is_none());
    }

    #[test]
    fn follows_a_worktree_that_its_own_command_made() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (repo, linked) = git::project_with_worktree(&root);
        let add = |name: &str| {
            let checkout = git::worktree(&repo, None).unwrap();
            let path = root.join(name);
            let paths = [checkout.path(), &path].map(|path| path.to_str().unwrap().to_owned());
            let moved = std::process::Command::new("git")
                .current_dir(repo.path())
                .args(["worktree", "move", &paths[0], &paths[1]])
                .status();
            assert!(moved.unwrap().success());
            path
        };
        let mut place = Place::new(repo.clone());
        place.begin_turn();
        // The one that was there before is not this command's.
        assert_eq!(moved(place.ran("git worktree add ../taken")), None);
        // Another chat makes one at the same time.
        let theirs = add("theirs");
        assert_eq!(moved(place.ran("cargo test")), None);
        let mine = add("mine");
        let command = "git worktree add -b mine ../mine && cd ../mine && make";
        assert_eq!(moved(place.ran(command)), Some(Some(mine)));
        assert_eq!(moved(place.ran(command)), None);
        // Without its name in the command, only a single new one is certain.
        let next = add("next");
        assert_eq!(
            moved(place.ran("git worktree add \"$DIR\"")),
            Some(Some(next))
        );
        for name in ["one", "two"] {
            add(name);
        }
        assert_eq!(moved(place.ran("git worktree add \"$DIR\"")), None);
        assert_ne!(place.current().path(), theirs);
        assert_ne!(place.current().path(), linked.path());
    }
}
