//! Slash commands in the Agents composer. Only Git commands start a turn.
use super::*;
use castle_runtime::coding::{BranchReview, git};
use settings::Setting;

pub(in crate::ui) const REVIEW: &str = "/review";
pub(in crate::ui) const COMMIT: &str = "/commit";

pub(super) const COMMANDS: &[(&str, &str)] = &[
    (REVIEW, "Review changes against a branch"),
    (COMMIT, "Create a local commit with the agent"),
    (Setting::Model.name(), "Change the model for this thread"),
    (Setting::Effort.name(), "Change reasoning effort"),
    (
        Setting::Permissions.name(),
        "Change permissions for this thread",
    ),
    ("/settings", "Open agent settings"),
    ("/diff", "Show changes"),
    ("/compact", "Compact this conversation"),
];

pub(in crate::ui) enum LocalCommand<'a> {
    Setting(Setting, &'a str),
    Settings,
    Changes,
    Compact,
}

impl<'a> LocalCommand<'a> {
    pub(in crate::ui) fn parse(text: &'a str) -> Option<Self> {
        match text {
            "/settings" => Some(Self::Settings),
            "/diff" => Some(Self::Changes),
            "/compact" => Some(Self::Compact),
            _ => Setting::parse(text).map(|(setting, query)| Self::Setting(setting, query)),
        }
    }
}

/// Markdown images and escaped bangs are ordinary prompts.
pub(super) fn shell_command(draft: &str) -> Option<&str> {
    if cfg!(target_os = "ios") || draft.starts_with("![") {
        return None;
    }
    draft.strip_prefix('!').map(str::trim)
}

/// Only a single Git ref can follow /review. Leave prose and paths alone.
pub(in crate::ui) fn branch_query(text: &str) -> Option<&str> {
    let query = text.strip_prefix(REVIEW)?.strip_prefix(' ')?.trim_start();
    (!query.contains(char::is_whitespace)).then_some(query)
}

#[derive(Clone)]
pub(super) enum GitCommand {
    Review(BranchReview),
    Commit(Workspace),
}

impl Thread {
    pub(super) fn git_command(&self, text: &str) -> bool {
        matches!(text, REVIEW | COMMIT)
            || (self.place().is_some_and(|p| p.git_root.is_some()) && branch_query(text).is_some())
    }

    pub(super) fn take_git_command(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<CastleApp>,
    ) -> Option<Message> {
        let checkout = self.place()?.clone();
        if checkout.git_root.is_none() {
            self.notice = Some("Choose a Git project to use this command.".into());
            cx.notify();
            return None;
        }
        let command = match text {
            REVIEW => {
                self.choose_base(window, cx);
                return None;
            }
            COMMIT => GitCommand::Commit(checkout),
            _ => GitCommand::Review(BranchReview {
                checkout,
                branch: branch_query(text)?.to_owned(),
            }),
        };
        // Commands don't consume any attachments or unsent diff comments.
        let options = Options {
            model: self.options.model.clone(),
            effort: self.options.effort.clone(),
            ..Default::default()
        };
        self.history = None;
        self.set_draft(String::new(), window, cx);
        Some(Message {
            prompt: text.to_owned(),
            options,
            command: Some(command),
            remote: None,
        })
    }
}

impl Message {
    pub(super) fn action(
        &self,
        thread: &Thread,
        status: Option<&git::Status>,
    ) -> Result<Action, &'static str> {
        let folder = thread.folder.as_ref().ok_or("Choose a project first.")?;
        let send = |prompt| Action::Send {
            key: thread.key(),
            folder: folder.clone(),
            id: thread.id.clone(),
            options: self.options.clone(),
            permissions: thread.permissions,
            prompt,
        };
        let Some(command) = &self.command else {
            return Ok(send(self.prompt.clone()));
        };
        let checkout = match command {
            GitCommand::Review(target) => &target.checkout,
            GitCommand::Commit(checkout) => checkout,
        };
        if checkout.verify().is_err() || thread.place().is_none_or(|p| p.path() != checkout.path())
        {
            return Err("The checkout changed. Check the project and try again.");
        }
        let status = status.ok_or("Couldn’t read Git status. Check the project and try again.")?;
        match command {
            GitCommand::Review(target) => {
                if !status.review_bases().any(|name| name == target.branch) {
                    return Err("Branch unavailable. Choose a base branch again.");
                }
                Ok(Action::Review {
                    key: thread.key(),
                    folder: folder.clone(),
                    id: thread.id.clone(),
                    options: self.options.clone(),
                    permissions: thread.permissions,
                    target: target.clone(),
                })
            }
            GitCommand::Commit(_) if status.changes.is_empty() => {
                Err("No local changes to commit.")
            }
            GitCommand::Commit(_) => Ok(send(format!(
                "Create one local Git commit in {:?}. Inspect the status and diffs first. \
                 If there are staged changes, commit only those. Otherwise stage only the changes \
                 for this task. Leave unrelated edits intact. If the scope is unclear, ask me first. \
                 Use a concise message following project conventions. Do not push or amend. \
                 Report the commit hash and subject.",
                checkout.path()
            ))),
        }
    }
}
