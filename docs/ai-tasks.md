# Automatic titles for Agents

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

## Choosing a model

[`TitleModel`](../crates/castle_runtime/src/ai/cli/completion.rs) checks the
current account’s model catalog before starting a request. Codex uses
`gpt-6-luna` with low effort. Claude Code uses `claude-haiku-5-5` with low
effort. A missing, obsolete or unsupported model leaves the first line
in place. Castle keeps the conversation’s model and permissions unchanged.

## Shared desktop connections

[Agents](gpui-agent-panel.md) and automatic titles use [`ai::cli`](../crates/castle_runtime/src/ai/cli.rs).
This layer finds the executable, configures its environment, exchanges
JSON over pipes and checks the signed-in account. Each CLI manages its
own credentials. The layer has no dependency on the coding runtime.

- The [Codex connection](../crates/castle_runtime/src/ai/cli/codex.rs)
  handles initialization, sign-in, model configuration, usage and request
  IDs. Agents associates its own pending operations with those IDs.
- The [Claude adapter](../crates/castle_runtime/src/ai/cli/claude.rs)
  starts the CLI, verifies subscription access and reads the catalog
  and usage. Agents also checks the account when launching a conversation.

## Generating a title

[`Ai::suggest_title`](../crates/castle_runtime/src/ai.rs) checks consent and
requires a nonempty prompt. A window can have two requests in flight. If
both slots are busy, Castle keeps the local title. Closing the task cancels
the request. The runner limits JSON input to 32,000 bytes after escaping,
sets a 20-second deadline and rejects output above 8,192 bytes. It asks for
128 tokens and accepts a single line of up to 80 characters.

Each request runs in a separate process in an empty temporary directory.
Castle verifies the signed-in account before sending the excerpts over
standard input. These requests use the account’s quota.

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

## Tests

Run `cargo test --locked -p castle-runtime`. The [CLI tests](../crates/castle_runtime/src/ai/cli/tests.rs)
use scripted processes to check account changes, billing isolation and
discovery without a prompt. The [runner tests](../crates/castle_runtime/src/ai/tests.rs)
use a fake model to exercise consent, cancellation, model selection and
response validation without credentials. The [completion tests](../crates/castle_runtime/src/ai/cli/completion/tests.rs)
script both CLI protocols. Run `cargo test -p castle-app ui::coding::tests::titles`
to check the title trigger, fallback, renames and persistence with simulated replies.
