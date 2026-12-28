//! Defaults are independent of CLI sign-in and the active coding thread.
use super::cli::{Agent, Model as CliModel};
use super::{Error, Models, Profile};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Provider {
    OpenAi,
    Anthropic,
}

/// An exact target to check against the account's model catalog before use.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModelSpec {
    pub provider: Provider,
    pub id: &'static str,
    pub effort: &'static str,
}

impl Provider {
    /// Resolve within the provider the caller chose. There is no fallback
    /// to another account, provider or the CLI's current default.
    pub fn defaults(self) -> Models<ModelSpec> {
        let model = |id, effort| ModelSpec {
            provider: self,
            id,
            effort,
        };
        match self {
            Self::OpenAi => Models {
                fast: model("gpt-6-luna", "low"),
                balanced: model("gpt-6.3-astra", "low"),
                reasoning: model("gpt-6.3-astra", "medium"),
            },
            Self::Anthropic => Models {
                fast: model("claude-haiku-5-5", "low"),
                balanced: model("claude-sonnet-5-6", "low"),
                reasoning: model("claude-opus-5-6", "medium"),
            },
        }
    }
}

impl Profile {
    /// Use the model list reported by this agent for the current account.
    /// The main thread's model, effort and permissions are independent.
    pub fn resolve_cli(self, agent: Agent, catalog: &[CliModel]) -> Result<ModelSpec, Error> {
        let provider = match agent {
            Agent::Codex => Provider::OpenAi,
            Agent::Claude => Provider::Anthropic,
        };
        let target = *provider.defaults().get(self);
        let supported = target.supported_by(catalog);
        supported.then_some(target).ok_or(Error::ModelUnavailable)
    }
}

impl ModelSpec {
    pub(super) fn supported_by(&self, catalog: &[CliModel]) -> bool {
        catalog.iter().any(|entry| {
            entry.id == self.id
                && !entry.is_obsolete
                && entry.efforts.iter().any(|level| level == self.effort)
        })
    }
}
