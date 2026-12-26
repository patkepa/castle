# Claude in the Code tab: design

Approved 25 December 2026.

## Intent

Use the `claude` CLI that is already installed and signed in as a second agent in Code, on the user's Claude plan, next to Codex.

## Goals

- **Choosing an agent.** Pick Codex or Claude when starting a thread. The choice is fixed after the first message. Threads of both kinds can run at once, and either agent works without the other installed.
- **Same thread features.** Streaming, approvals, questions, queue, steering, stop, fork, compact, rename, history, plan usage, model and effort.
- **Subscription only.** Castle accepts a Claude plan and refuses API keys and cloud providers, so a turn is never billed that way by accident.
- **Same permissions as Codex.** Project edits are allowed, commands run in the sandbox, and anything beyond that asks once.
- **The user's own setup.** `CLAUDE.md`, hooks, plugins and MCP servers load as in the terminal.

## Non-goals

- Signing in to Claude from Castle, or reading, storing or passing on Claude credentials.
- Moving a thread from one agent to the other.
- Listing Claude conversations that were not started in Castle.
- Claude in Castle chat, or Code on iPhone and iPad.

## Constraints

- Anthropic [does not allow third-party apps](https://code.claude.com/docs/en/legal-and-compliance) to offer Claude.ai login or to route requests through users' plan credentials. People may sign in to the unmodified Claude Code themselves. The docs do not say where an app that drives the user's own CLI falls. Castle therefore runs the unmodified binary and has no sign-in button. **Ask Anthropic before distributing this to other people.**
- The stdio messages follow the types published with the Agent SDK (0.3.358). They were checked against CLI 2.1.358.
- The transcript file format is not documented, so a CLI update could break history. Everything else must keep working if it does.

## Approaches

1. **Run the CLI over stdio, one process per open thread (picked).** Uses the installed CLI and its sign-in, adds no runtime, and keeps Castle's approvals, queue and review.
2. **Agent SDK sidecar.** A documented interface, but adds Node or Python to a Rust app.
3. **Embedded terminal.** Very little code, but loses the approvals, queue and review that make Code useful.

## Calls made while writing this

- **(call)** The account check uses a short-lived process in safe mode, so opening Code does not run the user's hooks. Thread processes load the full setup.
- **(call)** A thread's process starts with its first message, or when typing `@` or `$`. Reopening a thread only reads its history.
- **(call)** Changing the model or effort restarts that thread's process and resumes the conversation, because the launch flags are documented and the live equivalents are not.
- **(call)** Background tasks and scheduled wake-ups are turned off. Otherwise Claude could start a turn after Castle shows the thread as finished.
- **(call)** Each agent keeps its own settings, pins, drafts and defaults per account, as Codex does now. **Send with Return** and notifications apply to both. Recent projects and saved project context are visible from either.
- **(changed later on 25 December)** One model menu lists both agents' models, with an icon for each agent. Choosing a model picks the agent, so there is no separate agent menu.
- **(call)** Castle remembers the Claude threads it starts, so archiving one only removes it from Castle's list.
