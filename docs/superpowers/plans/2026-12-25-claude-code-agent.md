# Claude in the Code tab: implementation plan

**Goal:** Run the installed `claude` CLI as a second agent in Code, on the user's Claude plan.

**Spec:** `docs/superpowers/specs/2026-12-25-claude-code-agent-design.md` (binding)

**Architecture:** `castle_runtime::coding` keeps one `Action`/`Event` interface. `Client::connect(agent, emit)` picks an adapter. The new `coding/claude/` adapter owns one child process per thread. The app keeps one `Backend` per agent (connection, account, models, usage, preferences), and each `Thread` names its agent.

**Constraints:** Nothing Codex does changes. Provider wire details stay in `castle_runtime`. No Claude sign-in or credentials in Castle. Tests never launch a real CLI. Leave the work uncommitted.

1. **Shared launch code** (`coding.rs`, `coding/process.rs`)
   - Add `Agent { Codex, Claude }` with `name()`, and `Client::connect(agent, emit)`.
   - Extract `find(name) -> Result<Option<(PathBuf, OsString)>>`: the executable and the extended PATH.
   - Add `Update::Missing(String)` for a conversation that no longer exists.
2. **Tool rows and diffs** (`claude/items.rs`)
   - `tool(name, input, outcome, root) -> Option<Content>`, used by live events and history. Read-only tools become `Inspection` once done. Edits become diff rows.
   - `Edits::record(tool_use_result)` and `Edits::diff()`: one Git-style patch per file, from its first original to its last content, so file undo can match it.
   - Tests: command output, a failed command, a declined edit, two edits to one file give one patch that `git::matches_turn` accepts, paths outside the project.
3. **One conversation** (`claude/session.rs`)
   - A pure state machine: messages in, `Update`s and replies out.
   - Tests: subscription check before the prompt is sent, streamed text replaced by the final block, approvals allow and deny once, questions answered and skipped, steering, stop before and during a turn, a queued message that extends the turn, activity outside a turn is refused, subagent messages stay out of the transcript, permission mode and sandbox confirmed.
4. **History** (`claude/history.rs`)
   - `read(root, id) -> Result<Option<Vec<Turn>>>` finds `{id}.jsonl` under the projects directory. It skips unknown lines, hidden prompts and subagents.
   - Tests: turns with tools, steered messages, compaction, interruption, malformed lines, an ID that is not a UUID.
5. **Processes and account** (`claude.rs`, `claude/account.rs`)
   - The host routes actions, spawns children, and reports missing, signed-out and API-key states. A child that exits ends only its own turn.
   - Tests use a scripted `/bin/sh` child over real pipes: a full turn with an approval, a crash, resume after a model change, fork.
6. **App state per agent** (`ui/coding.rs`, `recovery.rs` and call sites)
   - Add `Backend` and `Thread::agent`. An account change clears only that agent's threads.
   - Tests: both agents signed in at once, one missing, one signing out, preferences kept apart, a Claude thread remembered and reopened.
7. **Choosing an agent** (`view.rs`, `settings.rs`, `usage.rs`, `sidebar`)
   - A menu in the composer of a thread that has not started, and on the setup screen. Names, plan and usage follow the thread's agent.
   - Tests: switching keeps the draft, the choice locks after sending, the Claude signed-out screen has no sign-in button.
8. **Docs and checks**
   - Update `docs/gpui-agent-panel.md`, `ARCHITECTURE.md` and the app README.
   - `cargo xtask check-gpui`, formatting, and a live check with a throwaway repository.

**Review focus**

- The CLI exits or is updated in the middle of a turn: the turn ends with its error, and other threads keep running.
- The user signs in to another Claude account in the terminal: Castle stops before sending with the new one.
- `ANTHROPIC_API_KEY` is set in the shell or in Claude's settings: no prompt is sent.
- A transcript is very large, or Claude has deleted it: other threads stay responsive, and the draft survives.
- Castle quits while a command is running: the turn is interrupted before the process ends.
