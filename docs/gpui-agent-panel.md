# Castle chat and Code

Castle chat uses Rig on macOS, iPad and iPhone. Chat users
need no command-line tools, plug-ins or local model installation. Local
retrieval works offline. For model answers, select a connection under
[AI settings](../crates/castle_app/src/ui/ai_chat/settings.rs).

[Code](#code) connects separately to the local Codex CLI on desktop.

## Castle chat account and consent

| Connection | Model | Usage |
| --- | --- | --- |
| Continue with ChatGPT | First visible model in the account's model list | Eligible ChatGPT plan usage or credits |
| OpenAI API key | `gpt-5.4-mini` | OpenAI API billing |
| Anthropic API key | `claude-sonnet-5-6` | Anthropic API billing, separate from a Claude subscription |

The [ChatGPT sign-in flow](../crates/castle_runtime/src/chat/chatgpt/login.rs)
uses [OpenAI's public client registration](https://developers.openai.com/siwc/token-sharing-open-source/sign-in),
browser authorization with PKCE and a temporary loopback callback.
Castle verifies the ID token and granted scopes before selecting the account.
Each saved registration has its own identity and renewable session.
**Manage usage** opens ChatGPT settings. **Sign out** attempts revocation
and clears local tokens. **Forget account** removes a signed-out registration.

For API access, select the provider, paste the key into the masked field and
choose **Save key**. This checks the format locally. The first approved
request tests access. **Use saved key** switches providers, **Replace key**
rotates a key and **Forget key** removes it.

Credentials and the selected connection stay in Apple Keychain, outside
libraries, exports, sync and audit entries. **Use local retrieval** keeps
credentials for later. A failed request never switches billing accounts.

The [chat panel](../crates/castle_app/src/ui/ai_chat.rs) asks for approval
before retrieving or sending context for every external question. Cancel
keeps the draft and attachments. A new question starts with the two
external search switches off. Earlier exchanges remain visible in Castle
and stay out of subsequent prompts.

| Selection | What the agent receives |
| --- | --- |
| Question alone | The message and Castle's instructions |
| Attached notes | Bounded passages with titles, note IDs, line ranges and citation handles |
| Library search | Read-only tools for the active library's notes, people, tasks, calendar events, and relationships |
| Web search | The selected provider's hosted web search tool, subject to model and account permissions. Public searches can use information from the question or enabled library context. |

The web tool looks up public sources. It has no access to the user's
browser session, logins or tabs. Never enable web search for sensitive
information that must stay out of public queries.

### Phone screenshots

These GPUI tests use a sample library and simulated credentials. The review
shows how to search the web while keeping library access off.

| AI settings | Review before sending |
| --- | --- |
| <img src="phone-settings.png" width="275" alt="Choose a ChatGPT plan or an API key in Castle chat"> | <img src="phone-review.png" width="275" alt="Approve web search with no attachments and library search disabled"> |

## Code

The [Code tab](../crates/castle_app/src/ui/coding.rs) is a native client of
[Codex App Server](https://developers.openai.com/codex/app-server/). Opening
the tab starts one local CLI process for the window. It communicates over
stdio. There is no Castle coding daemon or model proxy. iPhone and iPad
cannot run the local CLI, so they retain Castle chat and omit Code.

### Why use a coding runtime?

The original prototype ran a second Rig agent through Castle chat. Even
with ChatGPT selected, Castle chose a model, rewrote Responses requests,
replayed up to eight exchanges and supplied its own editing and check
tools. Its fixed command list excluded Castle’s own `cargo xtask` workflow.
It also lost tool context between messages.

[OpenCode](https://opencode.ai/docs/providers/#chatgpt) illustrates the
sign-in experience. [T3 Code’s Codex provider](https://github.com/pingdotgg/t3code/blob/main/apps/server/src/provider/CodexProvider.ts)
uses the app-server protocol. Castle follows that integration approach.
Codex owns the coding instructions, model selection, tools, context
management and stored history. A review, plan or implementation is a prompt
in the same thread. Asking for a review does not enforce read-only access.

### Account and permissions

The [launcher](../crates/castle_runtime/src/coding/process.rs) looks for
`codex` on PATH and in common standalone and Homebrew locations. Use a
recent CLI supporting `app-server --forced-login-method chatgpt` and the v2
protocol (developed against 0.180.0). The [adapter](../crates/castle_runtime/src/coding/codex.rs)
initializes the client and calls `account/read`. It accepts a ChatGPT
account only. Browser sign-in uses `account/login/start` and a matching
completion notification, then checks the account again. Codex stores and
refreshes credentials. Signing in affects the shared CLI account.
[ChatGPT plan usage](https://developers.openai.com/codex/auth/) is subject
to the account’s limits. Castle chat settings do not control Code.

Castle requires an explicit project directory and starts or resumes an
OpenAI thread there. It requests workspace writes, restricted command
network access and on-request approvals routed to the user. Codex can make
edits and run ordinary commands without prompting. Its sandbox can allow
reads outside the project. Local Codex configuration, trusted project
instructions, tools, hooks and existing command rules can affect execution.
Only open projects and use CLI settings you trust. Castle supplies no note
search tools or library attachments. Files in the checkout, including any
`.castle` files, may still be accessible.

Castle presents one-time command and network decisions and file approvals
with a known patch. It declines requests for persistent write grants,
extra permission profiles and MCP forms. Unsupported callbacks return an
error. It never grants access based on assistant text.

### Threads and extension points

- A new thread starts on first send. Follow-ups send just the new input
  to `turn/start`. Events, pending approvals and interrupts stay bound to
  the originating thread and turn while the user switches screens.
- Threads belong to the window and survive Castle library changes. Closing
  a thread releases it without deleting Codex history. On folder selection,
  Castle shows up to 20 matching threads from the latest 100 app-server
  results for that directory and account. A resumed view displays the last
  30 returned turns. Codex manages the context available to the model.
  Drafts are in memory. No transcript is saved to a Castle library.
- The [runtime interface](../crates/castle_runtime/src/coding.rs) separates
  GPUI actions and events from transport details. A future OpenCode or
  ACP integration can translate its own sessions and approvals here.
  Keep provider-specific requests out of the composer and library chat.

## Castle chat runtime boundaries

The [agent](../crates/castle_runtime/src/chat/agent.rs) uses Rig's streaming
tool loop. Each question has its own agent, a two-minute inference timeout,
a six-turn limit and a 96 KiB text limit. API-key calls request up to 4,096
output tokens. Both OpenAI modes use the Responses API with `store: false`.
[ChatGPT plan requests](../crates/castle_runtime/src/chat/agent/plan.rs)
use developer tool declarations and omit unsupported output limits.
Claude uses the Messages API and can make up to five hosted searches per call.
Cancelling drops the stream. Requests already sent may still incur charges.

[Library tools](../crates/castle_runtime/src/chat/tools.rs) share one
immutable index generation through `CastleToolService`. The app supplies
these tools directly in process. There are no shell, arbitrary file, or
edit tools. The agent can make up to 12 library lookups. Together, attached
notes and tool results can contribute up to eight passages and 32,000 bytes
of serialized source data. Rig can resend those passages on later model
calls in the same question. Treat note and web content as untrusted.

Only citation handles from passages returned to this agent link to notes.
Web links come from provider URL annotations and are limited to HTTP(S).
The in-memory audit keeps active runs plus up to 100 finished entries with
provider, model, outcome, timing, dispatch state, web permission and counts. A
library switch cancels the current run and clears its conversation and audit.

## Verification

Run `cargo test -p castle-runtime -p castle-app` on macOS. A scripted HTTP
transport exercises Rig's OpenAI and Anthropic streaming decoders, tool
calls and web citations without spending credits. Tests also cover callback
validation, credential isolation and the desktop and phone controls.

For a signed build, start with an empty Keychain. Verify local retrieval,
then sign in, restart Castle and cancel at review. Check the account and
model in settings. With a test library, approve a note question and a
separate public web query. Open each citation. Switch accounts, sign out,
then reconnect to the saved registration. Repeat with each API key and
confirm that forgetting the active key returns to local retrieval even
when another key remains saved.

To check Code without spending credits, run `cargo xtask check-gpui`. A
scripted child process exercises JSON lines over real pipes. Protocol tests
cover sign-in, billing isolation, concurrent turns, history and cancellation.
A GPUI test uses a temporary library and simulated coding events.

For a live check, launch `cargo xtask dev -- --library /path/to/Copy.castle`,
open Code and select a disposable checkout. Ask Codex to add a small test
and run it. Compare the displayed changes with the working tree, interrupt
a follow-up, then reopen the folder and resume the thread. This uses the
signed-in ChatGPT account.
