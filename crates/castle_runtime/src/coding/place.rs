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

    /// The agent ran a command. If it made a worktree, the work goes on there,
    /// even when a later part of the command failed. Git says which ones are
    /// new. Other chats make them too, so it has to be the one this command
    /// names, or the only one when just the shell knows the name.
    pub(super) fn ran(&mut self, command: &str, finished: bool) -> Option<Update> {
        let added = added(command);
        if added.is_empty() {
            return None;
        }
        let now = git::checkout_paths(&self.folder);
        let before = std::mem::replace(&mut self.seen, now.clone());
        let new: Vec<_> = now.iter().filter(|path| !before.contains(path)).collect();
        let made = added.iter().rev().find_map(|name| {
            let certain = finished || !name.as_os_str().is_empty();
            let mut found = new.iter().filter(|path| certain && path.ends_with(name));
            found.next().filter(|_| found.next().is_none())
        })?;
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

/// The end of each path that a command gives to `git worktree add`, after
/// parts that only the shell can resolve, like `..` or `$HOME`. It is empty
/// when the name itself is one of those.
fn added(command: &str) -> Vec<PathBuf> {
    let calls = command.split("worktree add").skip(1);
    let paths = calls.filter_map(|call| {
        let mut words = words(call).into_iter();
        let path = loop {
            let word = words.next()?;
            match word.as_str() {
                "--" => break words.next()?,
                "-b" | "-B" | "--reason" => drop(words.next()),
                _ if word.starts_with('-') => {}
                _ => break word,
            }
        };
        let parts: Vec<_> = path.split('/').filter(|part| !part.is_empty()).collect();
        let unknown = |part: &&str| [".", "..", "~"].contains(part) || part.contains(['$', '`']);
        let start = parts.iter().rposition(unknown).map_or(0, |last| last + 1);
        Some(parts[start..].iter().collect())
    });
    paths.collect()
}

/// The words of a command up to its end, about as a shell reads them. Codex
/// puts the whole command in quotes, so the last one can stay open.
fn words(text: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut quote = None;
    let mut chars = text.chars();
    while let Some(first) = chars.next() {
        let escaped = first == '\\';
        let c = if escaped { chars.next() } else { Some(first) };
        let (Some(c), Some(word)) = (c, words.last_mut()) else {
            break;
        };
        match c {
            '\n' if escaped => words.push(String::new()),
            '"' | '\'' if quote.is_none() => quote = Some(c),
            _ if quote == Some(c) => quote = None,
            _ if quote.is_some() || escaped => word.push(c),
            ';' | '&' | '|' | '<' | '>' | ')' | '\n' => break,
            _ if c.is_whitespace() => words.push(String::new()),
            _ => word.push(c),
        }
    }
    words.retain(|word| !word.is_empty());
    words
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

    /// Makes a worktree, as an agent or another chat would.
    fn add(repo: &Workspace, name: &str) -> PathBuf {
        let checkout = git::worktree(repo, None).unwrap();
        let path = repo.path().with_file_name(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let moved = std::process::Command::new("git")
            .current_dir(repo.path())
            .args(["worktree", "move"])
            .args([checkout.path(), &path])
            .status();
        assert!(moved.unwrap().success());
        path
    }

    #[test]
    fn follows_a_worktree_that_its_own_command_made() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (repo, linked) = git::project_with_worktree(&root);
        let mut place = Place::new(repo.clone());
        place.begin_turn();
        // The one that was there before is not this command's.
        assert_eq!(moved(place.ran("git worktree add ../taken", true)), None);
        // Another chat makes one at the same time.
        let theirs = add(&repo, "theirs");
        assert_eq!(moved(place.ran("cargo test", true)), None);
        let mine = add(&repo, "mine");
        let command = "git worktree add -b mine ../mine && cd ../mine && make";
        // The rest of the command can fail.
        assert_eq!(moved(place.ran(command, false)), Some(Some(mine)));
        assert_eq!(moved(place.ran(command, true)), None);
        // Only the shell knows this name, so a single new one has to be it.
        let next = add(&repo, "next");
        let command = "git worktree add \"$DIR\"";
        assert_eq!(moved(place.ran(command, true)), Some(Some(next)));
        for name in ["one", "two"] {
            add(&repo, name);
        }
        assert_eq!(moved(place.ran(command, true)), None);
        assert_ne!(place.current().path(), theirs);
        assert_ne!(place.current().path(), linked.path());
    }

    #[test]
    fn a_worktree_another_chat_makes_meanwhile_is_not_followed() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (repo, _) = git::project_with_worktree(&root);
        for (index, (theirs, command, finished)) in [
            // This command failed, so nothing it names is new.
            ("theirs", "git worktree add ../mine", false),
            ("theirs", "git worktree add \"$DIR\"", false),
            // It only mentions the words.
            ("theirs", "rg 'git worktree add' docs", true),
            ("theirs", "git worktree add ../mine", true),
            // Parts of a name or of another argument.
            ("login", "git worktree add ../fix-login", true),
            ("tree", "git worktree add ../parser", true),
            ("zeta", "git worktree add -b zeta ../alpha", true),
            ("zeta", "git worktree add ../alpha zeta", true),
            ("make", "git worktree add ../alpha; make", true),
        ]
        .into_iter()
        .enumerate()
        {
            let mut place = Place::new(repo.clone());
            place.begin_turn();
            add(&repo, &format!("{index}/{theirs}"));
            assert_eq!(moved(place.ran(command, finished)), None, "{command}");
        }
    }

    #[test]
    fn finds_the_named_worktree_among_several_new_ones() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (repo, _) = git::project_with_worktree(&root);
        for (index, (name, command)) in [
            ("fix-login", "git worktree add ../fix-login"),
            (
                "fix-login",
                "git worktree add -b login -- ../fix-login main",
            ),
            ("fix-login", "/bin/zsh -lc 'git worktree add ../fix-login'"),
            (
                "fix-login",
                "git worktree add --detach \"$HOME/fix-login\" && ls",
            ),
            (
                "fix-login",
                "D=1; git worktree add '../fix-login'; cd ../fix-login",
            ),
            ("fix-login", "git worktree add -b x \\\n  ../fix-login"),
            ("fix login", "git worktree add '../fix login' main"),
            (
                "fix login",
                "/bin/zsh -lc \"git worktree add \\\"../fix login\\\" main\"",
            ),
            ("fix login", "git worktree add ../fix\\ login"),
            (
                "fix-login",
                "git worktree add ../x-other; git worktree add ../fix-login/",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let mut place = Place::new(repo.clone());
            place.begin_turn();
            add(&repo, &format!("{index}/login"));
            let mine = add(&repo, &format!("{index}/{name}"));
            add(&repo, &format!("{index}/tree"));
            let found = moved(place.ran(command, true));
            assert_eq!(found, Some(Some(mine)), "{command}");
        }
    }
}
