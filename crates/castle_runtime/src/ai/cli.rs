//! Local provider access shared by coding sessions and short AI tasks.
//! The CLIs own credentials. This layer has no workspace or conversation state.
pub(crate) mod claude;
pub(crate) mod codex;
mod completion;
mod process;

pub use completion::TaskModel;

use super::Error;
pub(crate) use process::Process;

pub const SUPPORTED: bool = cfg!(any(target_os = "macos", target_os = "linux"));

/// The installed CLI that owns the sign-in and provider configuration.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Agent {
    #[default]
    Codex,
    Claude,
}

impl Agent {
    pub const ALL: [Self; 2] = [Self::Codex, Self::Claude];

    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    pub id: String,
    pub efforts: Vec<String>,
    pub default_effort: String,
    /// The CLI uses this one unless it is told otherwise.
    pub is_default: bool,
    pub is_obsolete: bool,
}

impl Model {
    // The CLIs can describe older generations without naming a replacement.
    fn described_as_obsolete(description: Option<&str>) -> bool {
        description.is_some_and(|text| {
            let text = text.trim_start().to_ascii_lowercase();
            [
                "legacy",
                "previous generation",
                "previous-generation",
                "deprecated",
                "obsolete",
            ]
            .iter()
            .any(|prefix| text.starts_with(prefix))
        })
    }
}

/// Marks the model from the CLI's own configuration as the default. The CLI's
/// list can leave out a model that is configured by name.
fn mark_default(models: &mut Vec<Model>, id: &str) {
    for model in models.iter_mut() {
        model.is_default = model.id == id;
    }
    if !models.iter().any(|model| model.is_default) {
        models.insert(
            0,
            Model {
                id: id.into(),
                is_default: true,
                ..Default::default()
            },
        );
    }
}

#[derive(Clone, Debug)]
pub struct UsageWindow {
    pub label: String,
    pub remaining_percent: u8,
    /// Unix time in seconds, when supplied by the provider.
    pub resets_at: Option<i64>,
}

#[derive(Clone, Debug, Default)]
pub struct UsageLimit {
    pub name: String,
    pub primary: Option<UsageWindow>,
    pub secondary: Option<UsageWindow>,
}

impl UsageLimit {
    pub fn windows(&self) -> impl Iterator<Item = &UsageWindow> {
        self.primary.iter().chain(&self.secondary)
    }
}

#[derive(Clone, Debug)]
pub struct ResetCredits {
    pub available: usize,
    /// One Unix timestamp per reported credit. None means it does not expire.
    /// The provider may return fewer details than the available count.
    pub expirations: Vec<Option<i64>>,
}

#[derive(Clone, Debug, Default)]
pub struct AccountUsage {
    /// The default allowance comes first.
    pub groups: Vec<UsageLimit>,
    pub resets: Option<ResetCredits>,
}

/// The same opaque account identity used to scope Agents state.
#[derive(Debug, PartialEq)]
pub struct Account {
    pub plan: String,
    pub owner: String,
}

/// A point-in-time account check. It conveys no permission to send a prompt.
#[derive(Debug)]
pub struct Snapshot {
    pub agent: Agent,
    pub account: Account,
    pub models: Vec<Model>,
    pub usage: AccountUsage,
}

pub(super) async fn inspect(agent: Agent) -> Result<Snapshot, Error> {
    if !SUPPORTED {
        return Err(Error::CliUnavailable);
    }
    let command = match agent {
        Agent::Codex => codex::command(),
        Agent::Claude => claude::Cli::find().map(|cli| cli.map(|c| c.probe())),
    }
    .map_err(|_| Error::Failed)?
    .ok_or(Error::CliUnavailable)?;
    inspect_command(agent, command).await
}

async fn inspect_command(
    agent: Agent,
    command: tokio::process::Command,
) -> Result<Snapshot, Error> {
    match agent {
        Agent::Codex => codex::inspect(command).await,
        Agent::Claude => claude::probe(command)
            .await
            .map_err(|_| Error::Failed)?
            .map_err(|_| Error::AccountRequired),
    }
}

#[cfg(all(test, unix))]
mod tests;
