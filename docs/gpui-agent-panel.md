# Connect Codex and Claude to the Castle agent panel

Implementation proposal for the GPUI desktop app, 2026-12-01.

The first release should let someone open the existing chat panel, choose Codex or Claude, and ask “Which tasks are still open for this project?” On a machine with a supported signed-in account and a published library index, the first question should work immediately. Castle supplies the current library automatically. The answer streams into the panel and its sources open as Castle notes.

## Reuse the panel, agent runtimes, and index

| Component | Implementation |
| --- | --- |
| GPUI panel | Extend [AiChat](../native/castle_desktop/src/ui/ai_chat.rs) with a provider selector, connection status, tool activity, and permission prompts. Reuse its composer, note picker, cancellation, citation navigation, and library reset. Keep the local chat option usable offline. Use GPUI Kit controls where they fit. |
| Agent connection | Add a desktop-side Rust ACP client using the stable protocol supported by both adapters. It owns the adapter process, handshake, session, and cancellation. Deliver updates on the GPUI event loop and run process I/O off the UI thread. |
| Provider runtime | Launch the selected provider's maintained ACP adapter over stdio. The provider handles inference, conversation context, and tool selection. Resolve an installed executable first. For a missing adapter, offer installation of a tested, pinned release and retry the pending connection. |
| Castle data | Reuse the local [Castle MCP server](../native/castle_mcp/src/lib.rs) and its [CLI entry point](../native/castle_cli/src/main.rs). It already exposes library search, note sections, related notes, projects, people, events, and tasks. Each session gets the server declaration for its active library. |

Use the official Rust client and the two adapters directly. Zed’s higher-level panel depends on its editor, terminal, and project model. Castle already has its own equivalents for the UI and note navigation. [Rust ACP SDK](https://github.com/agentclientprotocol/rust-sdk) · [Codex adapter](https://github.com/agentclientprotocol/codex-acp) · [Claude adapter](https://github.com/agentclientprotocol/claude-agent-acp) · [Zed panel dependencies](https://github.com/zed-industries/zed/blob/main/crates/agent_ui/Cargo.toml)

## Connect an account

1. Selecting a provider starts its adapter. Try creating the session with the provider's existing supported login. If authentication is required, use a sign-in method advertised during ACP initialization and supported for Castle's distribution. Let the provider run its login flow, then retry session creation with the same draft and library.
2. Show the provider and active library beside the composer. On first connection to that library, explain that the selected agent can search it and send retrieved passages to its provider. Tie this choice to the provider and library. The existing external-chat consent covers bounded excerpts for an individual request. Preserve that meaning for the existing flow and use a distinct consent for agent-directed retrieval.
3. Keep credentials with the provider. Distinguish an expired login, exhausted subscription allowance, missing adapter, and unavailable library index when the adapter supplies that information. Preserve the draft on failure. Switching to paid API usage requires an explicit user choice.

| Provider | Subscription path to support |
| --- | --- |
| Codex | Use the Codex adapter with the provider-supported ChatGPT sign-in path. OpenAI documents continuing app-server authentication for existing local or open-source integrations and recommends Sign in with ChatGPT. For a new commercial or hosted distribution, verify access to the supported Sign in with ChatGPT integration before shipping the subscription option. [OpenAI app-server authentication](https://learn.chatgpt.com/docs/app-server#authentication) |
| Claude | A user running the Agent SDK with their own eligible Claude login can consume plan allowance. Offering Claude subscription sign-in or rate limits as a Castle product feature requires prior Anthropic approval. Enable that product option once approved. An explicitly selected API-key connection can use the same adapter and Castle tools in the meantime. [Claude plan usage](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan) · [Anthropic developer guidance](https://code.claude.com/docs/en/agent-sdk/overview#get-started) |

## Attach the active library before the first prompt

1. Add a narrow runtime accessor beside the [search index publisher](../native/castle_runtime/src/search.rs). Given the active library session, ensure its current snapshot has a published lexical index and return the library path, index root, library key, and published generation together. Reuse the runtime's publication logic. Semantic embeddings can finish in the background.
2. Initialize ACP and create a session with an absolute working directory and the following stdio entry in `session/new`. Substitute actual paths as individual arguments. Resolve the matching Castle CLI from the desktop distribution or development build. Ship that binary alongside the packaged app. [ACP session setup](https://agentclientprotocol.com/protocol/session-setup)

   ```json
   {
     "name": "castle",
     "command": "/absolute/path/to/castle",
     "args": [
       "mcp",
       "--library", "/absolute/path/to/library",
       "--indexes", "/absolute/path/to/knowledge/indexes",
       "--library-key", "<active-library-key>"
     ],
     "env": []
   }
   ```

3. For research sessions, use a dedicated empty working directory and configure each provider's supported tool and permission settings to restrict file, shell, and edit access. The MCP server itself provides bounded reads. A working directory alone does not constrain an agent's own tools. Verify effective permissions with each adapter before labeling this mode read-only.
4. Send the first prompt after session setup with the selected note or project ID, if applicable. Give the agent a short instruction to use Castle tools for library questions and cite returned note IDs. Resolve citations against the active snapshot before enabling navigation. Show tool names and sources alongside the answer. Preserve the existing audit distinction between selected context and retrieved context.
5. Bind incoming events to the provider, library, and session that initiated them. On library switch or disconnect, cancel the turn, close the session, release child processes, and ignore late events. The MCP process opens an immutable index generation at startup. When a newer generation is published, finish the active turn on its original snapshot and reconnect against the new generation before the next question. Surface a new conversation boundary if the adapter requires a fresh session.

## Implementation order and acceptance

1. **Prove retrieval with each adapter.** Use an indexed fixture with a uniquely named project and task. Run a small ACP client through initialization, authentication when needed, session creation, and one prompt. Verify a Castle tool call in the transcript and a result traceable to the fixture note. Record the working SDK and adapter versions and the account type used.
2. **Wire both providers into the existing panel.** Keep one ACP session across follow-up questions. Stream answer and tool updates, handle permission requests, and route Stop to ACP cancellation. Test a warm login and a signed-out login, a denied permission, cancellation, and retry after an adapter exits. Verify that opening Castle again with a supported signed-in account requires no MCP configuration.
3. **Verify the library boundary and freshness.** Start with an unindexed library, ask a question, and confirm the panel waits for the runtime publisher. Edit the fixture and verify the next turn sees the update. Switch to a library with a conflicting project name during a turn. The next answer and every clickable citation must belong to the newly selected library. Run the same checks from a packaged app where the CLI is outside the shell's PATH.
4. **Defer coding controls to a separate panel mode.** The same adapter can later run in a user-selected checkout with edit and terminal permissions. The first release is complete when both supported provider configurations can answer from Castle and open the correct source from the first turn.

Use a scripted ACP peer for repeatable session and UI tests, plus a manual smoke test for each real provider and sign-in configuration. Run `cargo xtask check-gpui` for the native implementation. Provider account eligibility and production approval require separate verification from protocol tests.
