# Castle chat and coding agents

Castle links Rig into the Rust app on macOS, iPad and iPhone. End users
need no command-line tools, plug-ins or local model installation. Local
retrieval works offline. For model answers, select a connection under
[AI settings](../crates/castle_app/src/ui/ai_chat/settings.rs).

## Account and consent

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

## Agents

The [Agents tab](../crates/castle_app/src/ui/ai_chat/agents.rs) uses the same
connection, confirmation step and streaming Rig runtime as Castle chat.
Each thread has its own role, source folder, draft, history and running
request. Switching threads leaves the others running. Switching projects
or closing the window cancels runs and discards threads. No thread or
folder selection is saved in the portable library.

The message review names the connection and folder and reports how many
completed exchanges will accompany the prompt. Up to eight recent exchanges
fit in 32,000 bytes. Previous tool results, incomplete responses, other
threads, Castle library tools and web search are excluded. Without a selected
folder the agent receives no tools. Select a different folder in a new
thread. Treat previous answers and source code as potentially sensitive.

The [development tools](../crates/castle_runtime/src/chat/agent/development/tools.rs)
list directories, search literal text and read passages from UTF-8 files up
to 512 KiB. They skip hidden entries, links, common build folders, Castle
projects, common credential file names and paths excluded by local
`.gitignore` rules. These filters cannot identify every secret. Choose
only folders whose contents you can share with your provider. The runtime
allows 48 tool calls and 128,000 bytes of tool results per message. Rig may
resend results across up to 24 model turns. The 15-minute timeout includes
time spent reviewing proposals.

On Mac the Engineer can also request two kinds of action. Each needs
separate approval.

- **Apply edit** replaces one exact match or writes a new file in an
  existing directory. Castle shows a diff, checks the file again before
  publishing and refuses stale changes. Declining leaves the file alone.
- **Run check** executes one of the
  [listed commands](../crates/castle_runtime/src/chat/agent/development/checks.rs)
  in the selected directory. This runs project code with your permissions,
  including access to the network and files beyond the project. Only run
  checks in trusted folders. The command gets a limited environment. Up to
  8 KiB of combined output goes back to the provider. The check has a
  three-minute timeout. Stopping asks Castle to kill the process group.

The Reviewer and Planner have read-only access. The iOS picker imports
a copy, so all roles are read-only there. Closing a thread or stopping
an agent leaves applied changes in place.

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
