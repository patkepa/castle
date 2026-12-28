# Lightweight AI tasks

Use [`castle_runtime::ai`](../crates/castle_runtime/src/ai.rs) when a feature
can supply all the input and needs one small result. The Agents sidebar
uses the local CLI adapter for [automatic titles](#agents-sidebar-titles).
Other tasks are available to callers. No recurring jobs run by default.

| Task | Default profile | Input supplied by the feature | Result |
| --- | --- | --- | --- |
| `ThreadTitle` | Fast | First submitted prompt and optional reply excerpt | One line, up to 80 characters |
| `Summarize` | Fast | Selected text | Short summary |
| `QuickAnswer` | Fast | Question and optional excerpt | Plain text |
| `ReviewCommand` | Fast | Intent and command | `MatchesIntent` or `NeedsReview` |
| `ThreadProgress` | Balanced | Previous summary and new turns | Objective, completed and ongoing work, blockers and next steps |

The [coding runtime](../crates/castle_runtime/src/coding.rs) owns live turns,
workspaces and approvals. The [keyword index](../crates/README.md#local-search)
works independently. AI tasks neither open a coding session nor query the
library. No embeddings or model downloads are required.

## Choosing a model

Edit [the Rust defaults](../crates/castle_runtime/src/ai/defaults.rs) to
change the model or effort for a profile. No settings screen, preferences
or project data are involved. A task can move to a different profile by
changing its `Task::PROFILE`. A caller can also select a profile for one run.

| Profile | Codex | Claude Code |
| --- | --- | --- |
| Fast | GPT-6 Luna, low | Haiku 5.5, low |
| Balanced | GPT-6.3 Astra, low | Sonnet 5.6, low |
| Reasoning | GPT-6.3 Astra, medium | Opus 5.6, medium |

For an Agents feature, use that agent and the model list for its signed-in
account. For example, `ThreadTitle::PROFILE.resolve_cli(agent, &models)`
returns a `ModelSpec` or `Error::ModelUnavailable`. An unknown, obsolete or
unsupported model or effort skips the task. Never fall back to the main
thread's model, a different CLI or an API key. A future preferences layer
can supply another `Models<ModelSpec>` before checking availability.

## Shared desktop connections

[Agents](gpui-agent-panel.md) and AI tasks use [`ai::cli`](../crates/castle_runtime/src/ai/cli.rs).
This layer finds the executable, configures its environment, exchanges
JSON over pipes and checks the signed-in account. Each CLI manages its
own credentials. The layer has no dependency on the coding runtime.

- The [Codex connection](../crates/castle_runtime/src/ai/cli/codex.rs)
  handles initialization, sign-in, model configuration, usage and request
  IDs. Agents associates its own pending operations with those IDs.
- The [Claude adapter](../crates/castle_runtime/src/ai/cli/claude.rs)
  starts the CLI, verifies subscription access and reads the catalog
  and usage. Agents also checks the account when launching a conversation.

When Agents already has a current model list, use that list directly.
For a standalone check, `Ai::inspect_cli` runs a short-lived process on
the AI worker. It may contact the provider for account and usage data.
It never starts interactive login, opens a conversation or sends task
input. The result belongs to one account at the time of the check.

```rust
use castle_runtime::ai::{Ai, Error, ModelSpec, Task, ThreadTitle, cli::Agent};

async fn title_target(ai: &Ai, agent: Agent) -> Result<ModelSpec, Error> {
    let snapshot = ai.inspect_cli(agent).await?;
    ThreadTitle::PROFILE.resolve_cli(snapshot.agent, &snapshot.models)
}
```

Treat the snapshot as stale when the account changes. A missing CLI,
unsupported sign-in or unavailable model leaves the feature's local
fallback in place. A usage report can be incomplete.

## Live task adapters

[`cli::TaskModel`](../crates/castle_runtime/src/ai/cli/completion.rs)
launches a separate process in an empty temporary directory. It checks
the account before sending the task JSON over standard input. Only static
instructions can appear in the command arguments. Tasks leave the active
coding conversation, working directory and permissions alone.

- **Codex.** The [app-server](https://developers.openai.com/codex/app-server/)
  connection opts in to the experimental `thread/start` fields in Codex
  0.180.0. Castle requests an ephemeral thread with isolated dynamic
  tools, empty tool and environment lists, explicit instructions,
  read-only access and model fallback disabled. Castle checks the thread,
  model, provider, directory and permissions before `turn/start`.
- **Claude Code.** The [CLI](https://code.claude.com/docs/en/cli-reference)
  runs in print mode with `--safe-mode`, `--no-session-persistence`,
  `--tools ""`, `--strict-mcp-config` and a one-turn limit. Castle checks
  the subscription, model catalog and permission mode before sending input,
  then verifies the session's tool list and model before accepting a result.
  Managed hooks can still apply.
  [Anthropic's terms](https://code.claude.com/docs/en/legal-and-compliance)
  distinguish a user running unmodified Claude Code from a product
  routing requests through a subscriber's credentials. Confirm the
  proposed usage and authentication choices before shipping automation.

These requests use the signed-in account's quota. CLI token budgets are
instructions to the model. For frequent calls, strict usage budgets or devices
without a CLI, a direct API or hosted adapter can implement the same
`Model` interface with its own explicit authorization.

## One call

Create one `Ai` lazily per window and clone it for each feature. Keep the
GPUI task handle with the feature so closing it cancels pending work.

```rust
use castle_runtime::ai::{Ai, Consent, Error, Model, Models, ThreadTitle};

async fn suggest_title<M: Model>(
    ai: &Ai,
    models: &Models<M>,
    consent: Consent,
    prompt: &str,
) -> Result<String, Error> {
    let task = ThreadTitle { prompt, response: None };
    ai.run(models.for_task(&task), consent, task).await
}
```

1. The feature checks permission and takes a snapshot of just the data
   the user agreed to share. Keep the target identity and revision local.
2. `Ai::run` checks consent, validates the task and serializes its fields as
   JSON. It rejects input over 32,000 bytes after escaping. Instructions
   are static and separate from user data.
3. One Tokio worker per runner drives up to two concurrent calls.
   `Model::complete` receives static instructions, JSON input and an output
   token budget. An adapter must send a single tool-free request, reject
   incomplete replies, redact errors and stop when its future is dropped.
4. On the UI executor, compare the live target and revision with the
   captured values before applying the result. A late reply cannot be
   allowed to overwrite a user's edit.

The deadline is at most 20 seconds, or three seconds for a command review.
The runner rejects output above 8,192 bytes. It passes budgets of 128 tokens
for titles and command reviews, 512 for summaries and quick answers, and
1,024 for progress. Byte limits protect the client and do not cap billing.

## Recurring work

Prefer an event such as the first successful send when one exists. For
periodic work, await `Ai::every` in a feature-owned GPUI task. In this sketch,
`next_selection` checks permission, resolves the approved model and returns
a snapshot only when the text changed.

```rust
use castle_runtime::ai::Summarize;
use std::{ops::ControlFlow, time::Duration};

ai.every(Duration::from_secs(60), async || {
    let Some(selection) = next_selection().await else {
        return ControlFlow::Continue(());
    };
    let task = Summarize { text: &selection.text };
    let result = ai.run(&selection.model, selection.consent, task).await;
    apply_if_current(selection.revision, result);
    ControlFlow::Continue(())
}).await?;
```

The first delay starts when polled. Each subsequent delay starts after
the callback finishes. Await the call inside the callback so a slow request
never overlaps the next tick. There is no catch-up burst, persistent queue
or work while Castle is closed. Return `Break(())` to stop. Drop the future
on revocation or a scope change to cancel a timer or an in-flight call.
An already dispatched request may still incur charges.

When both slots are occupied, `Busy` returns immediately. Skip that tick or
offer a retry for an explicit action. Pause recurring work on a usage limit
or lost access. The runner never retries a task or picks another account.

## Permission and ownership

`Consent` is the feature's decision for one dispatch. The automatic
title policy covers one request on the same account for the first local
exchange. It grants no access to additional material or other tasks.
New features must decide what data and triggers the user authorized
and recheck that scope before dispatch. The CLIs own their logins.
Keep any future API credentials outside the project and task payload.

There is no prompt cache or project storage in the runner. If the UI records
usage, keep only the task kind, provider, model, timing, outcome and counts.
Exclude request text, commands, responses, raw errors and credentials.

## Progress across a long Agents thread

For each agent account and thread, the feature keeps the accepted
`Progress` and the last turn it covers. On the first run, start at the
oldest available turn with `previous: None`. If earlier history is missing,
load it first or label the summary as partial. Build `ProgressTurn` values
from the approved parts of user and assistant messages. Keep attachments,
terminal output, raw patches and tool details out of the default input.

Process a long history in chronological batches that fit the input cap.
Each `ThreadProgress` call receives only the previous structured result
and the next batch. Split an oversized turn at text boundaries and advance
the turn cursor only after its last part. Commit the new summary and cursor
together after validating the result and checking that the thread and
covered turns still match. A failed batch leaves the old pair intact.

After that, `Update::Finished` can trigger a single update. For a long
turn, a timer can preview progress from the last committed summary
and the current draft response. Keep that preview out of the committed
summary to avoid counting the same work twice. Rebuild if older history
arrives, covered turns change, or a fork begins a different thread.

## Design for a new chat feature

Build a separate conversation runtime from scratch. Its first version
can answer from the user's messages and explicitly attached text. It
needs neither semantic search nor a library session.

```text
                    model choice and connection
                       /                    \
             one completion              streaming turn
              Ai::run(task)              Conversation
             validated value        messages, draft, history
```

- **Shared boundary.** Use the same profile choices, connection resolver
  and permission checks. Give chat its own selected profile and let a user
  change the target for a future turn without changing title generation.
  A provider can implement both `Model` and a separate streaming interface.
- **Conversation state.** Give each conversation an ID, ordered user and
  assistant messages and one active turn ID. Build a bounded request from
  approved history, the current message and explicit attachments. Show what
  history would be shared when switching providers. Start with in-memory
  history and make persistence a separate product decision.
- **Streaming.** The new interface takes role-tagged messages and emits
  text deltas and a final outcome. Keep partial text separate. Only a
  successful finish for the active turn enters history. Stop cancels the
  stream. Discard late events on cancellation, retry or conversation switch.
  Give interactive turns their own capacity and deadlines so periodic work
  cannot block chat.
- **Context.** For long conversations, combine a rolling summary of older
  messages with the most recent complete turns. A feature could offer
  keyword search as an explicit attachment picker. Search results enter the
  prompt only after selection. The model has no implicit library access.

Test two independent conversations, cancellation mid-stream, retry without
duplicate messages and a model switch with history. Keep `QuickAnswer`
stateless even after chat ships.

## Agents sidebar titles

[Agents](../crates/castle_app/src/ui/coding/titles.rs) captures up to
3,000 UTF-8 bytes from the submitted composer text before
[`message_text`](../crates/castle_app/src/ui/coding/review.rs) appends review
comments. When the first turn succeeds, Castle adds up to 1,500 bytes
of the last assistant message, if available. It excludes attachments and
tool events. Draft changes, failed turns, remote sends, forks, reopened
threads and follow-ups never trigger a request.

The first line remains visible while the request runs or if it fails.
Castle checks the CLI, account, connection generation, thread key, ID and
rename state again on completion. It stores the accepted name in the
account's local preferences and reapplies it to recent threads and search.
It sends no `Action::Rename` to the CLI. A manual name takes precedence.

## Future integrations

1. **Selection summary and quick answer.** Use the approved excerpt directly.
   Match the library session epoch, document, revision and selection before
   displaying the response. Drop outstanding work on library switch. Saving
   a result remains a separate user action.
2. **Command review.** Start with advice on a pending request. A model
   assessment alone can never authorize an action. Keep the normal manual
   prompt available while the assessment runs.

### Path to automatic confirmation

The current `coding::Approval` carries a request ID, a title, formatted detail
and a diff flag. The [Codex](../crates/castle_runtime/src/coding/codex/events.rs)
and [Claude](../crates/castle_runtime/src/coding/claude/session.rs) adapters
would first need to supply structured command metadata. Never reconstruct
permission data by parsing the displayed prompt.

An opt-in rule in Agents could authorize a specific read-only operation
for one account, thread and verified checkout. Require an exact match on
the executable, arguments, working directory and sandbox. Leave ambiguous
shell strings, network access, writes, sandbox escapes, terminal input,
questions and other tools for manual review. Skip review for remote turns
to preserve [device permissions](remote-agents.md).

Only a matching rule and a `MatchesIntent` result could proceed. Recheck the
rule and the live account, thread, turn and front request on the UI executor.
Use [`decide_thread`](../crates/castle_app/src/ui/coding/actions.rs) once.
Discard results after resolution, stop, disconnect or a competing user
decision. Any missing metadata, timeout, malformed result or uncertainty
leaves the request with the user. Never grant full access or save a CLI rule.

## Extending and testing

Add a small serializable input type implementing `Task` alongside the
[built-ins](../crates/castle_runtime/src/ai/tasks.rs) or within its feature.
Define static instructions, validate required fields and parse the result
into the narrowest useful type. A new provider implements `Model`. Neither
change needs a project schema or sync protocol change.

Run `cargo test --locked -p castle-runtime`. The [CLI tests](../crates/castle_runtime/src/ai/cli/tests.rs)
use scripted processes to check account changes, billing isolation and
discovery without a prompt. The [runner tests](../crates/castle_runtime/src/ai/tests.rs)
use a fake model to exercise consent, cancellation, model selection and
incremental summaries without credentials. The [completion tests](../crates/castle_runtime/src/ai/cli/completion/tests.rs)
script both CLI protocols. Run `cargo test -p castle-app ui::coding::tests::titles`
to check the title trigger, fallback, renames and persistence with simulated replies.
