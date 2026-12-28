# Lightweight AI tasks

Use [`castle_runtime::ai`](../crates/castle_runtime/src/ai.rs) when a feature
can supply all the input and needs one small result. Rust callers can
inspect a local CLI account and resolve model defaults against its catalog.
Running a task still requires a caller-supplied `Model` implementation.
Castle starts no task, schedule or account check automatically for this utility.

| Task | Default profile | Input supplied by the feature | Result |
| --- | --- | --- | --- |
| `ThreadTitle` | Fast | First submitted prompt | One line, up to 80 characters |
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

## Proposed live task adapters

Give each task a fresh, tool-free context
in an empty working directory. Send only the static instructions and
approved JSON over standard input. Never append a task to the active
coding conversation, copy login tokens or reuse its permissions.

- **Codex.** Use a separate [app-server](https://developers.openai.com/codex/app-server/)
  connection. The experimental schema in Codex 0.180.0 supports
  `thread/start` with `ephemeral: true`, `isolatedDynamicTools: true`,
  empty `dynamicTools` and `environments`, and explicit `baseInstructions`
  and `developerInstructions`. Require support for these fields, request
  read-only access and disable model fallback. Verify account, model,
  provider, ephemeral state and permissions before `turn/start`. An
  older CLI that silently ignores isolation flags is unsuitable.
  Keep the server warm if needed and discard each task thread.
- **Claude Code.** The [CLI](https://code.claude.com/docs/en/cli-reference)
  offers print mode, `--safe-mode`, `--no-session-persistence`,
  `--tools ""` and `--strict-mcp-config`. Check the account and available
  capabilities before supplying input. Managed hooks can still apply.
  [Anthropic's terms](https://code.claude.com/docs/en/legal-and-compliance)
  distinguish a user running unmodified Claude Code from a product
  routing requests through a subscriber's credentials. Confirm the
  proposed usage and authentication choices before shipping automation.

Prefer an event such as a successful first send or a finished turn. These
requests use the signed-in account's quota. Measure startup and inference
separately before relying on a short deadline. CLI turns may lack a hard
output token limit. For frequent calls, strict usage budgets or devices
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
    let task = ThreadTitle { prompt };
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

The live adapter should bind one exact model to an approved account and
check that the choice still matches before dispatch. The Codex and Claude
CLIs own their logins. Any future API credentials belong outside the
project and the task payload.

`Consent` is the caller's decision for one dispatch. Permission to send a
coding message does not authorize a second model call. For a one-shot
action, show the connection, model and selected input before sending.
For automatic work, require a separate opt-in for
the feature, account, model, data scope and trigger or frequency. Recheck
it on each attempt. A key replacement or a switch of account or model must
invalidate the old grant. Default to off and keep grants device-local.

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

## Feature integration order

1. **Agents sidebar.** Capture only the submitted composer text before
   [`message_text`](../crates/castle_app/src/ui/coding/review.rs) appends
   review comments. Skip attachments, draft changes, resumed history and
   forks. After the first send succeeds and the thread has an ID, request
   one title. Check agent, account, thread key, ID and rename state again
   on return. Keep a separate suggestion in memory for
   [`Thread::list_title`](../crates/castle_app/src/ui/coding/view.rs).
   Explicit names win. Preserve the current first-line fallback on failure.
   Never dispatch `Action::Rename` for a suggestion.
2. **Selection summary and quick answer.** Use the approved excerpt directly.
   Match the library session epoch, document, revision and selection before
   displaying the response. Drop outstanding work on library switch. Saving
   a result remains a separate user action.
3. **Command review.** Start with advice on a pending request. A model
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
incremental summaries without credentials. As features land, add
GPUI tests for renaming mid-request, switching libraries, revoking consent
and resolving an approval from another device while a review is pending.
