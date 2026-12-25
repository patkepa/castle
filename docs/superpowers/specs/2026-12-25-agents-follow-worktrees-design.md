# Agents chats follow their worktree: design

Approved 25 December 2026.

## Intent

Opening a project in Agents fills the sidebar with a row for every worktree and branch Git knows about, whether or not a chat uses it. The sidebar should list chats. A worktree matters only when a chat's agent works in it, and then that chat should show it, with the right diff.

## Goals

- **Only chats in the sidebar.** They stay grouped by project. A project without an open chat has no group.
- **A chat works in its project folder,** on the branch checked out there, as now.
- **The chat follows its agent.** When the agent moves to a worktree of the same project, the same chat shows that worktree in its sidebar row and header. Changes, comments, opened files and Undo use it too.
- **It is still right later.** Reopening the chat shows the same worktree. When the worktree is gone, the chat shows the project folder again.
- **All of the agent's work.** In a worktree, Changes shows everything since it branched off, committed or not. In the project folder it shows uncommitted edits, as now.
- **The next message works.** A chat whose agent moved to a worktree can go on.

## Non-goals

- Creating worktrees automatically. The agent decides, or the person uses **New worktree from** in the chat menu, which stays.
- Changing what agents may write or which commands need approval.
- Listing or cleaning up worktrees that no chat uses. That is left to Git.

## Constraints

- Paths come from Git, never from an agent's commands. What an agent reports only suggests a folder. Castle follows it only when Git lists it as a worktree of the chat's project.
- A CLI finds a conversation by the folder it started in, so that folder never changes. The worktree is kept beside it.
- Two agents still can't edit one checkout at once. A chat that moved occupies its worktree.
- Undo needs an exact, uncommitted edit from the latest turn, so it isn't offered for committed work.

## Approaches

1. **Follow the agent's reported folder, confirmed by Git (picked).** Uses the folder of its edits and commands, and Claude's own worktree tool. It works for both CLIs and with several chats at once.
2. **Compare Git's worktree list before and after a turn.** Simpler, but it can't tell which of two chats made a worktree, and it misses an agent that enters an existing one.
3. **Only hide the rows.** Smallest, but the chat would still show the wrong branch and diff.

For Changes in a worktree, showing only uncommitted edits was the alternative. It goes blank as soon as the agent commits.

## Calls made while writing this

- **(call)** An edit moves the chat to the checkout it was made in, and so does Claude's worktree tool. A command only moves it into a worktree, never back, as agents also run commands in the project folder while they work elsewhere. Reading a file doesn't move it.
- **(call)** A worktree made with a plain `git worktree add` shows as soon as that command ends. Git's list before and after says which one is new. (Changed after the real run: agents work there through `cd` inside commands, which neither CLI reports.)
- **(call)** Undo starts with the first turn that begins in the worktree. Castle has no clean starting point for the turn that moved there.
- **(call)** The composer's project menu still lists a worktree you opened yourself, because its earlier chats are found there.
- **(call)** The starting point of a worktree is its merge base with the commit checked out in the project folder. Without one, Changes shows uncommitted edits.
- **(call)** **Archive worktree** and the archived worktrees in the sidebar go away, as they only hid rows. Archived threads stay. **Remove worktree…** stays in the menu of a chat that works in one.
- **(call)** The sidebar row and the header mark a worktree with the word "worktree" after the branch.
