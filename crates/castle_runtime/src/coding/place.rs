//! Where an agent works: its chat's folder, or a worktree of the same project
//! that it moved to.
use super::{Update, Workspace, git};
use std::path::Path;

pub(super) struct Place {
    folder: Workspace,
    worktree: Option<Workspace>,
    /// A resumed chat can have been in a worktree before. Until its agent does
    /// something, this doesn't know.
    known: bool,
}

impl Place {
    pub(super) fn new(folder: Workspace) -> Self {
        Self {
            folder,
            worktree: None,
            known: false,
        }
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
    use std::path::PathBuf;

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
}
