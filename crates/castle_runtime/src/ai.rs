//! Short, independent model calls. Features own their data, consent and the
//! decision to use a result. There is no conversation, tool loop or project here.
pub mod cli;
mod defaults;
mod tasks;

pub use defaults::{ModelSpec, Provider};
pub use tasks::{
    CommandAssessment, Progress, ProgressTurn, QuickAnswer, ReviewCommand, Summarize,
    ThreadProgress, ThreadTitle,
};

use serde::Serialize;
use std::{fmt, ops::ControlFlow, sync::Arc, thread, time::Duration};
use tokio::{
    runtime::{Builder, Handle},
    sync::{Semaphore, oneshot},
};

const MAX_INPUT_BYTES: usize = 32_000;
const MAX_OUTPUT_BYTES: usize = 8_192;
const MAX_TOKENS: u64 = 1_024;
const MAX_TIMEOUT: Duration = Duration::from_secs(20);

/// Permission for this call, checked by the feature for the current model
/// and input. A schedule or an open coding session grants no permission.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Consent {
    Denied,
    Granted,
}

/// A feature expresses the level of work. The app chooses the actual model.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    Fast,
    Balanced,
    Reasoning,
}

/// Resolve the selected model before each dispatch, including each tick of
/// a recurring job. Keep credentials outside feature code.
pub struct Models<M> {
    pub fast: M,
    pub balanced: M,
    pub reasoning: M,
}

impl<M> Models<M> {
    pub fn get(&self, profile: Profile) -> &M {
        match profile {
            Profile::Fast => &self.fast,
            Profile::Balanced => &self.balanced,
            Profile::Reasoning => &self.reasoning,
        }
    }

    pub fn for_task<T: Task>(&self, _: &T) -> &M {
        self.get(T::PROFILE)
    }
}

/// Only the serialized fields go to the model. Keep routing, window IDs,
/// source revisions and credentials outside the task.
pub trait Task: Serialize {
    type Output;

    const PROFILE: Profile = Profile::Fast;
    const INSTRUCTIONS: &'static str;
    const MAX_OUTPUT_TOKENS: u64 = 512;
    const TIMEOUT: Duration = MAX_TIMEOUT;

    fn valid(&self) -> bool {
        true
    }

    /// Reject malformed responses instead of guessing at their meaning.
    fn parse(text: &str) -> Option<Self::Output>;
}

/// A single model selected by the caller. Implementations must support
/// cancellation by dropping the future and must never execute tools.
pub trait Model: Clone + Send + Sync + 'static {
    fn complete(&self, request: Request) -> impl Future<Output = Result<String, Error>> + Send;
}

/// The runner constructs this after validating the input and checking consent.
#[non_exhaustive]
pub struct Request {
    pub instructions: &'static str,
    pub input: String,
    pub max_output_tokens: u64,
}

/// Errors cross the UI boundary without any provider payload or input text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    ConsentRequired,
    CliUnavailable,
    AccountRequired,
    InvalidInput,
    InvalidOutput,
    ModelUnavailable,
    Busy,
    TimedOut,
    RateLimited,
    Failed,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::ConsentRequired => "This request needs permission.",
            Self::CliUnavailable => "The selected CLI is unavailable on this device.",
            Self::AccountRequired => "The CLI needs a supported signed-in account.",
            Self::InvalidInput => "The task input is invalid or too long.",
            Self::InvalidOutput => "The model returned an unusable answer.",
            Self::ModelUnavailable => "The selected model is unavailable.",
            Self::Busy => "Castle is already running other AI tasks.",
            Self::TimedOut => "The model request timed out.",
            Self::RateLimited => "The model reached a usage limit.",
            Self::Failed => "Castle couldn’t complete the model request.",
        })
    }
}

impl std::error::Error for Error {}

/// Share one runner across features in a window. Clones share the same limit.
/// The last handle releases the worker. Calling code needs no Tokio runtime.
#[derive(Clone)]
pub struct Ai {
    runtime: Handle,
    slots: Arc<Semaphore>,
    _lifetime: Arc<oneshot::Sender<()>>,
}

impl Ai {
    pub fn new() -> std::io::Result<Self> {
        let runtime = Builder::new_current_thread().enable_all().build()?;
        let handle = runtime.handle().clone();
        let (lifetime, shutdown) = oneshot::channel();
        thread::Builder::new()
            .name("castle-ai".into())
            .spawn(move || {
                let _ = runtime.block_on(shutdown);
            })?;
        Ok(Self {
            runtime: handle,
            slots: Arc::new(Semaphore::new(2)),
            _lifetime: Arc::new(lifetime),
        })
    }

    /// Check the CLI account, available models and usage without opening a
    /// thread or sending a prompt. Reuse an existing catalog when available.
    pub async fn inspect_cli(&self, agent: cli::Agent) -> Result<cli::Snapshot, Error> {
        self.dispatch(MAX_TIMEOUT, cli::inspect(agent)).await
    }

    async fn dispatch<T: Send + 'static>(
        &self,
        timeout: Duration,
        operation: impl Future<Output = Result<T, Error>> + Send + 'static,
    ) -> Result<T, Error> {
        let permit = self
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Busy)?;
        let (mut send, receive) = oneshot::channel();
        self.runtime.spawn(async move {
            let result = tokio::select! {
                biased;
                _ = send.closed() => return,
                result = tokio::time::timeout(timeout, operation) =>
                    result.unwrap_or(Err(Error::TimedOut)),
            };
            drop(permit);
            let _ = send.send(result);
        });
        receive.await.map_err(|_| Error::Failed)?
    }

    /// Run once. Dropping this future cancels even a stalled stream. When
    /// both slots are taken, return Busy instead of queueing stale work.
    pub async fn run<T: Task>(
        &self,
        model: &impl Model,
        consent: Consent,
        task: T,
    ) -> Result<T::Output, Error> {
        if consent != Consent::Granted {
            return Err(Error::ConsentRequired);
        }
        if !task.valid()
            || !(1..=MAX_TOKENS).contains(&T::MAX_OUTPUT_TOKENS)
            || T::TIMEOUT.is_zero()
        {
            return Err(Error::InvalidInput);
        }
        // Bound serialization itself, including JSON escaping. Never send a
        // truncated command, question or selection.
        let mut bytes = vec![0; MAX_INPUT_BYTES];
        let mut remaining = bytes.as_mut_slice();
        serde_json::to_writer(&mut remaining, &task).map_err(|_| Error::InvalidInput)?;
        let len = MAX_INPUT_BYTES - remaining.len();
        bytes.truncate(len);
        let request = Request {
            instructions: T::INSTRUCTIONS,
            input: String::from_utf8(bytes).map_err(|_| Error::InvalidInput)?,
            max_output_tokens: T::MAX_OUTPUT_TOKENS,
        };
        let model = model.clone();
        let text = self
            .dispatch(T::TIMEOUT.min(MAX_TIMEOUT), async move {
                model.complete(request).await
            })
            .await?;
        if text.len() > MAX_OUTPUT_BYTES || text.trim().is_empty() {
            return Err(Error::InvalidOutput);
        }
        T::parse(text.trim()).ok_or(Error::InvalidOutput)
    }

    /// Wait one interval before each attempt, including the first. The
    /// callback runs on the caller's executor so it can sample fresh state,
    /// skip unchanged input and await `run` before the next delay begins.
    /// Break to stop, or drop the whole future when the feature goes away.
    pub async fn every(
        &self,
        interval: Duration,
        mut tick: impl AsyncFnMut() -> ControlFlow<()>,
    ) -> Result<(), Error> {
        if interval.is_zero() {
            return Err(Error::InvalidInput);
        }
        loop {
            let delay = {
                let _guard = self.runtime.enter();
                tokio::time::sleep(interval)
            };
            delay.await;
            if tick().await.is_break() {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests;
