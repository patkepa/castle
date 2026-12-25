# Agents Follow Worktrees Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The Agents sidebar lists only chats, and a chat shows the worktree its agent works in, with everything done there.

**Architecture:** Each CLI adapter keeps a `Place`: the chat's folder, and the worktree its agent moved to. It asks Git to confirm a move and then sends `Update::Worktree`. The app keeps that worktree beside the thread's folder. Git status, Changes and Undo use the worktree. Everything sent to the CLI still uses the folder.

**Tech Stack:** Rust, GPUI, GPUI Kit, the Git CLI

**Spec:** `docs/superpowers/specs/2026-12-25-agents-follow-worktrees-design.md`

## Global Constraints

- Work in the worktree `../castle-agents-worktrees` on the branch `feat/agents-follow-worktrees`, made from `feat/agents`. The main folder has someone else's uncommitted model menu work in the same files.
- One commit per task, with an imperative subject. Nothing is pushed or merged.
- A thread's `folder` never changes after its first message. Codex and Claude find a conversation by it.
- A worktree counts only when `git worktree list` for the chat's project names it. Never parse a shell command for a path.
- No checkout rows, **Archive worktree** or **Archive** for a checkout anywhere. **Remove worktree…**, **Archive thread** and **New worktree from** stay.
- Nothing here applies to iPhone or iPad.

## Review Focus

- The worktree is deleted between turns, by the agent or in Terminal: the chat shows the project folder again, without an error (Task 3).
- The worktree is inside the project, like `.claude/worktrees/x`: it wins over the project around it (Task 1).
- The agent moves while a comment is being written: the comment stays (Task 3).
- The agent edits a file in another repository: the chat stays where it is (Task 2).
- **Remove worktree…** on a chat that moved there: the conversation stays open, in its project (Task 4).

---

### Task 1: What Git says about a worktree

**Files:** `crates/castle_runtime/src/coding.rs`, `coding/git.rs`, `coding/git/worktrees.rs`, with tests beside the code

**Interfaces:** Produces

- `Workspace::in_worktree(&self) -> bool`, true when `project()` differs from `checkout()`.
- `git::Status::base: String`, the commit that `changes` compare with. `git::status` sets it to `head`.
- `git::Change::committed: bool`, true when the file differs between `base` and `head`.
- `git::work(folder: &Workspace) -> Result<Option<Status>>`, everything since a worktree branched off. The same as `status` elsewhere.
- `pub(super) git::checkout_of(folder: &Workspace, path: &Path) -> Option<Workspace>`, the checkout of the folder's project that holds `path`. It gives `folder` itself for its own checkout and `None` outside the project.

- [ ] Test `a_worktree_shows_committed_and_uncommitted_work`. In a worktree of `main`: commit an edit to `file` and a new `added`, then edit `file` again, write an untracked `new`, and commit something else on `main`.

```rust
let status = work(&linked).unwrap().unwrap();
let found: Vec<_> = status.changes.iter().map(|c| (&*c.path, &*c.status, c.committed)).collect();
assert_eq!(found, [("added", "A", true), ("file", " M", true), ("new", "??", false)]);
let texts = patches(&linked, &status, &status.changes);
assert!(texts[0].as_ref().unwrap().contains("new file mode"));
assert!(texts[1].as_ref().unwrap().contains("+second edit"));
// Undo and turn baselines still see uncommitted edits only.
assert_eq!(super::status(&linked).unwrap().unwrap().changes.len(), 2);
```

- [ ] Test `work_is_uncommitted_edits_outside_a_worktree`: in the original checkout, `work` and `status` give the same `base` and `changes`. The same holds in a worktree of a project without a commit in common (`git checkout --orphan`).
- [ ] Test `an_edit_that_was_taken_back_is_no_change`: commit an edit in a worktree, restore the old text without committing, and `work` lists no change.
- [ ] Test `finds_the_checkout_that_holds_a_path`: covers a file in the project, a sibling worktree, a worktree at `.claude/worktrees/x` (it wins over the project), a file that was just deleted, a chat folder `src` (gives the worktree's `src`), and another repository (`None`).
- [ ] Run `cargo test -p castle-runtime git` and see the new tests fail to compile.
- [ ] Implement `work`. The base is `merge-base HEAD <project HEAD>`, else `head`. Tracked files come from `diff --name-status --relative --no-renames -z <base> -- .`, untracked ones from the porcelain status, sorted by path. A file's status is its porcelain status if it has one, else the letter from the diff. `patch` and `patches` compare with `status.base` instead of `HEAD`. `diff` and `undo` keep using `status`.
- [ ] Implement `checkout_of`. Start from the nearest existing ancestor of `path`, take `git::root`, and look that root up in `checkouts(folder.project())`. Move the subfolder rule at the end of `worktree` into a helper that both use.
- [ ] Run `cargo test -p castle-runtime git`. Expect PASS. Commit `Compare a worktree with where it branched off`.

### Task 2: The CLIs say where they work

**Files:** Create `crates/castle_runtime/src/coding/place.rs`. Modify `coding.rs`, `coding/claude/session.rs`, `coding/claude/items.rs`, `coding/codex.rs`, `coding/codex/events.rs`, `coding/codex/requests.rs`, and their tests

**Interfaces:** Consumes `git::checkout_of`. Produces

- `Update::Worktree(Option<Workspace>)`. `None` is the chat's own folder.
- `Place::new(folder: Workspace) -> Self`, `Place::current(&self) -> &Workspace`
- `Place::edited(&mut self, path: &Path) -> Option<Update>`, which can move either way.
- `Place::entered(&mut self, path: &Path) -> Option<Update>`, which only moves into a worktree.

Both give an update only when the place changes, and `edited` also gives one the first time, since a resumed chat may have been elsewhere. Git runs only when `git::root(path)` differs from the current checkout.

- [ ] Test in `place.rs`, `moves_only_to_checkouts_of_the_same_project`: an edit in a worktree moves there, a command in the project doesn't move back, an edit in the project does, and an edit in another repository changes nothing.
- [ ] Test in `claude/session/tests.rs`, `follows_claude_into_a_worktree_and_back`: `EnterWorktree` finishes with `{"worktreePath":…}`, then an `Edit` there, then `ExitWorktree`. Expect `Worktree(Some)` and `Worktree(None)` once each, an `Allow this command?` detail that starts with the worktree's path while inside, and an `Update::Diff` headed `diff --git a/file b/file`.
- [ ] Test in `claude/session/tests.rs`, `goes_on_in_a_worktree_of_the_project`: an `init` whose `cwd` is a worktree of the project is accepted and moves the chat. `ends_the_turn_when_the_cli_does_not_confirm_its_permissions` still refuses `/elsewhere`.
- [ ] Test in `codex/tests.rs`, `follows_codex_by_its_edits_and_commands`: a completed `commandExecution` with `cwd` in the worktree moves there. One in the project doesn't move back, a completed `fileChange` there does. Declined, failed and read-only commands do nothing.
- [ ] Run `cargo test -p castle-runtime coding` and see them fail.
- [ ] Implement for Claude. `Session` gets `place: Place` and `cwd: PathBuf`. `cwd` follows `init`, `EnterWorktree` and `ExitWorktree`, and names the folder in command approvals. Edits report `edited_path(input)`. `Edits` stores absolute paths, and `Edits::diff` keeps those inside the workspace it is given, relative to it. Subagents are still ignored. Transcript labels stay relative to `folder`, as stored history reads them that way.
- [ ] Implement for Codex. `Run` gets `place: Place`. `item/completed` reports after its row, joining relative paths to `folder`.
- [ ] Run `cargo test -p castle-runtime`. Expect PASS. Commit `Report the worktree an agent moves to`.

### Task 3: A chat shows its worktree

**Files:** `crates/castle_app/src/ui/coding.rs`, `coding/{actions,changes,projects,recovery,repository}.rs`. Create `coding/tests/worktrees.rs`. Make `git`, `open_work` and `finish_turn` in `tests/projects.rs` `pub(super)`

**Interfaces:** Consumes `Update::Worktree`, `git::work`, `Change::committed`, `Workspace::in_worktree`. Produces

- `Thread::worktree: Option<Workspace>` and `Thread::place(&self) -> Option<&Workspace>`, the worktree or else the folder. `Thread::checkout()` is the checkout of `place()`.
- `Thread::work_in(&mut self, worktree: Option<Workspace>) -> bool`. It gives false and changes nothing when the place stays the same.
- `Repository::moved(&mut self)`. It starts over with `refresh` set, keeps `action`, and raises `revision` so that a file still loading is dropped.
- `Preferences::worktrees: HashMap<String, PathBuf>` by thread ID.

Uses `place()`: status and patches, the baseline in `begin_code`, `can_undo`, `undo_code`, `open_code_source`, `code_worktree` and `occupied`. Uses `folder`: every `Action`, attachments, drafts, recent threads and the project picker.

- [ ] Write these tests in `tests/worktrees.rs`. Each opens `repo` from the composer's project menu, finishes a turn, and sends `Update::Worktree(Some(Workspace::open(&repo_next)))`.
  - `a_chat_follows_its_agent_into_a_worktree`: with one committed and one uncommitted edit in `repo-next`, `repo.status.branch` is `next` and Changes lists both files. The next message's `Action::Send` still has the folder `repo`.
  - `a_chat_in_a_worktree_leaves_its_project_free`: while it works there, a chat in `repo` can start, and another chat in `repo-next` can't.
  - `a_reopened_chat_shows_its_worktree_again`: close the thread and resume it by ID. `checkout()` is `repo-next`. A fork of it starts there too.
  - `a_chat_returns_to_its_project_when_its_worktree_is_gone`: run `git worktree remove --force`, set `repo.refresh`. `checkout()` is `repo`, the branch is `main`, `notice` is `None`, and the ID is gone from `preferences.worktrees`.
  - `moving_keeps_a_comment_being_written`: a typed, unsent comment is still there after the move.
  - `undo_covers_only_uncommitted_edits_in_a_worktree`: after a turn that began in the worktree, `can_undo` is true for an uncommitted edit and false for a file that also has committed changes.
- [ ] Run `cargo test -p castle-app coding::tests::worktrees` and see them fail.
- [ ] Implement `receive_update` for `Worktree`: `work_in`, then save it, mark the state dirty and refresh the project list. Save it on `Opened` too, for a fork. `forget_thread` and `forget_folder` drop it, and `move_to` clears it. `resume_thread` restores it only if `Workspace::open` works and its `project()` is the folder's.
- [ ] In `refresh_code_git`, when reading fails and the worktree's path no longer exists, call `work_in(None)` instead of showing the error.
- [ ] `open_code_source` tries the place first and then the folder, since transcript paths are relative to the folder.
- [ ] When `status.base` differs from `status.head`, Changes says "Includes commits since this worktree branched off." above the files.
- [ ] Run `cargo test -p castle-app coding`. Expect PASS. Commit `Show the worktree an agent works in beside its chat`.

### Task 4: Only chats in the sidebar

**Files:** `crates/castle_app/src/ui/coding/{sidebar,projects,header,recovery}.rs`, `coding/tests/projects.rs`, `coding/tests/worktrees.rs`

**Interfaces:** Consumes `Thread::work_in`, `Thread::place`. Produces `Coding::branch_label(&self, thread: &Thread) -> String`, used by the sidebar row and the header. It gives `next · worktree` in a worktree, `main` in the project folder and an empty string without Git.

- [ ] Test `the_sidebar_lists_only_chats`: with the default folder set and no chat in a project, neither `code-project-repo` nor `code-checkout-repo-next` is there. After choosing `repo`, its group has one entry, the chat. `branch_label` gives `main`, and `next · worktree` after the move, still in the group `repo`.
- [ ] Test `removing_a_worktree_keeps_the_chat_that_moved_there`: **Remove worktree…** from its row deletes the folder. The thread keeps its ID and turns, `checkout()` is `repo`, and `Action::Close` was sent, so the next message starts the CLI again.
- [ ] Test `old_archived_worktrees_are_ignored`: a `projects.json` with an `archived` list loads and keeps its `folder`.
- [ ] Change the tests in `tests/projects.rs` that click `code-checkout-*` to pick the project from `code-project-menu`, or to open a worktree with `open_code_project`. Delete `an_archived_worktree_stays_on_disk_and_can_come_back`. `only_linked_worktrees_offer_removal` checks thread menus instead.
- [ ] Run `cargo test -p castle-app coding::tests` and see the new tests fail.
- [ ] Remove `Entry` (`Group::entries` becomes `Vec<usize>`), `code_checkout_row`, `archive_item`, `archive_checkout`, `restore_checkout`, `Saved::archived` and the scan for deleted archived folders. **Archived** lists only threads.
- [ ] In `leave_checkout`, a thread whose own folder is elsewhere gets `Action::Close` and `work_in(None)`. One that started in the removed worktree closes, as now.
- [ ] Use `branch_label` in the row and the header. The header's tooltip shows the checkout's full path.
- [ ] Run `cargo test -p castle-app coding`. Expect PASS. Commit `List only chats in the Agents sidebar`.

### Task 5: Documentation and a real run

**Files:** `crates/castle_app/README.md`, `docs/gpui-agent-panel.md`

- [ ] Update the sidebar and Changes paragraphs in the README, and what the panel document says about worktrees, permissions and undo limits.
- [ ] Run `cargo xtask check`. Expect no failures.
- [ ] In a throwaway repository, with a copy of the example library, ask Claude and then Codex to make a worktree, edit a file in it and commit. For each, check the sidebar row, the header and Changes, send a second message, reopen Castle and the chat, and remove the worktree. This uses a little of both plans' limits.
- [ ] Two things are only known from reading so far. Check them here: Claude's second `init` names the worktree, and whether Codex's turn diff uses paths that Undo accepts there. If it doesn't, Undo stays hidden for Codex in worktrees, and the panel document says so.
- [ ] Commit `Describe how Agents chats follow worktrees`.
