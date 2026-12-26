# Agents Instant Chat Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Agents opens straight into a chat in a default folder, with a project dropdown and exact model names.

**Architecture:** The runtime adapters mark one listed model as the CLI's default. In the app, `Connection::Checking` shows the chat instead of setup, and a message sent then stays in `Activity::Preparing` until its agent and model are known. The saved development folder becomes the folder every new thread starts in.

**Tech Stack:** Rust, GPUI, GPUI Kit

**Spec:** `docs/superpowers/specs/2026-12-25-agents-instant-chat-design.md`

## Global Constraints

- No "Codex default", "Claude default", **Refresh models** or **Open Castle checkout** anywhere.
- `projects.json` keeps its `folder` field, so saved values carry over.
- Layout uses `self.metrics()` and existing controls. Nothing here applies to iPhone or iPad.

## Review Focus

- The CLI is missing or signed out after an early send: the message returns to the composer and is not sent later.
- The default folder is on a disk that isn't connected: the chat says so and offers to choose a folder.
- Changing project with a typed draft: the text and images stay, and paths from the old project go.
- The configured model isn't in the CLI's list: it is still offered and selected.
- Two agents in one Git checkout: the second still waits.

---

### Task 1: The CLI's default model

**Files:** `crates/castle_runtime/src/coding.rs`, `coding/codex.rs`, `coding/codex/requests.rs`, `coding/claude.rs`, `coding/claude/account.rs`, and their tests

**Interfaces:** Produces `Model::is_default: bool`. At most one listed model has it.

- [ ] Test `marks_the_configured_model_as_the_default`: Codex sends `config/read` before `model/list`. A configured model wins over `isDefault`, brings its configured effort, and is added when the list omits it. A failed `config/read` falls back to `isDefault`.
- [ ] Test in `account.rs`: `applied.model` from `get_settings` wins, else the model behind `"default"`.
- [ ] Implement, then run `cargo test -p castle-runtime coding`.

### Task 2: Exact models in the menus

**Files:** `crates/castle_app/src/ui/coding.rs`, `coding/settings.rs`, `coding/recovery.rs`, `coding/tests/agents.rs`

**Interfaces:** Produces `Backend::default_choice(&self) -> settings::Selection`, the saved default or the CLI's. `sync_code` gives it to every unsent thread without a model.

- [ ] Test `menus_name_an_exact_model_and_never_a_default`.
- [ ] Remove the default item and **Refresh models**. Keep **Refresh** in settings.

### Task 3: Chat while connecting

**Files:** `coding.rs`, `coding/view.rs`, `coding/actions.rs`, `coding/recovery.rs`, `coding/tests/start.rs`

**Interfaces:** Produces `Coding::open(&self) -> bool` (ready or still checking) and `Thread::held: bool` (a sent message waiting for its agent).

- [ ] Tests `opens_a_chat_before_the_agent_connects` and `an_early_message_returns_when_the_agent_cannot_run`.
- [ ] Implement and remove the "Use @" line.

### Task 4: Default folder and project dropdown

**Files:** `coding.rs`, `coding/projects.rs`, `coding/panels.rs`, `coding/settings.rs`, `coding/view.rs`, `coding/tests/start.rs`, `coding/tests/projects.rs`

**Interfaces:** Produces `CastleApp::use_default_folder`, `CastleApp::move_thread(folder)` and `CastleApp::code_project_picker`.

- [ ] Tests `new_threads_start_in_the_default_folder` and `changing_project_keeps_the_draft`.
- [ ] Remove **Open Castle checkout** and the "Open a project" screen.

### Task 5: No blocking between folders

**Files:** `coding.rs`, `coding/tests/start.rs`

**Interfaces:** `Coding::blocked_by_other(&self, thread: &Thread) -> bool` replaces both uses of `same_checkout`.

- [ ] Test `the_default_folder_and_its_projects_work_at_once`, which also checks that one Git checkout still takes one agent.

### Task 6: Documentation and checks

- [ ] Update `crates/castle_app/README.md` and `docs/gpui-agent-panel.md`.
- [ ] Run `cargo xtask check` and look at the page in the real app.
