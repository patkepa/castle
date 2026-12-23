# Castle chat and the embedded Rig agent

Castle links Rig into the Rust app on macOS, iPad and iPhone. End users
need no command-line tools, plug-ins or local model installation. Local
retrieval works offline. For model answers, Castle connects directly to
the OpenAI Responses API using the user's own API key.

## Account and consent

[AI settings](../crates/castle_app/src/ui/ai_chat/settings.rs) reads the
key from Apple Keychain when the user opens chat. The masked field accepts
a new or replacement key. **Save key** checks its format locally. The first
approved request tests provider access. **Use OpenAI** can switch back to
local retrieval for the session. **Forget key** deletes the Keychain item.
The key is independent of library files, exports, sync, and audit entries.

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
| Web search | OpenAI's hosted web search tool. Public searches can use information from the question or enabled library context. |

The web tool looks up public sources. It has no access to the user's
browser session, logins or tabs. Never enable web search for sensitive
information that must stay out of public queries.

### Phone screenshots

These GPUI tests use a sample library and simulated credentials. The review
shows how to search the web while keeping library access off.

| AI settings | Review before sending |
| --- | --- |
| <img src="phone-settings.png" width="275" alt="Enter an OpenAI API key in Castle chat"> | <img src="phone-review.png" width="275" alt="Approve web search with no attachments and library search disabled"> |

## Runtime boundaries

The [agent](../crates/castle_runtime/src/chat/agent.rs) uses Rig's streaming
tool loop and the `gpt-5.4-mini` model with `store: false`. Each question
has its own agent and a two-minute timeout. Castle limits the loop to six
model turns, with 4,096 output tokens per call and a 96 KiB text limit.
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
provider, outcome, timing, dispatch state, web permission and counts. A
library switch cancels the current run and clears its conversation and audit.

## Verification

Run `cargo test -p castle-runtime -p castle-app` on macOS. A scripted HTTP
transport exercises Rig's OpenAI streaming decoder and follow-up requests
without API charges. GPUI tests use a test credential handler.

For a signed build, start with an empty Keychain entry. Check local retrieval,
save a key, restart Castle, and cancel a question at the review step. With
a test library and a billable API account, approve a note question and a
separate public web query. Open each citation, then forget the key and
confirm that relaunching Castle returns to local retrieval.
