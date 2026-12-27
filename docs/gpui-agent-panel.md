# Castle chat and Agents

Castle chat uses Rig on macOS, iPad and iPhone. Chat users
need no command-line tools, plug-ins or local model installation. Local
retrieval works offline. For model answers, select a connection under
[AI settings](../crates/castle_app/src/ui/ai_chat/settings.rs).

[Agents](#agents) connects separately to the local Codex and Claude CLIs on
desktop.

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

## Agents

The [Agents tab](../crates/castle_app/src/ui/coding.rs) is a native client of
[Codex App Server](https://developers.openai.com/codex/app-server/) and of
the [Claude CLI](#claude). Either works without the other. Opening the tab
connects to both over stdio. The first time, it only asks for the
[default folder](#projects-and-worktrees). After that it shows a chat at
once. A message sent before
that finishes goes out when its agent is ready. If the agent can’t run, the
message returns to the composer. A new thread’s model menu lists both agents’
models, and the choice also picks the agent. An agent that isn’t ready
shows its next setup step there instead. After the first message the agent
stays with the thread. There is no Castle coding daemon or model proxy.
On iPhone and iPad, [Remote Agents](remote-agents.md) controls these same
Mac sessions through the embedded Iroh host. Castle chat remains separate.

The sections below describe Codex. [Claude](#claude) lists what differs.

### Why use a coding runtime?

The original prototype ran a second Rig agent through Castle chat. Even
with ChatGPT selected, Castle chose a model, rewrote Responses requests,
replayed up to eight exchanges and supplied its own editing and check
tools. Its fixed command list excluded Castle’s own `cargo xtask` workflow.
It also lost tool context between messages.

[OpenCode](https://opencode.ai/docs/providers/#chatgpt) illustrates the
sign-in experience. [T3 Code’s Codex provider](https://github.com/pingdotgg/t3code/blob/main/apps/server/src/provider/CodexProvider.ts)
uses the app-server protocol. Castle follows that integration approach.
Codex owns tool execution, context management and stored history.
Castle requests the chosen model, effort and sandbox policy for each turn.
Ask for a plan, a review or an implementation in the same conversation.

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
to the account’s limits. Castle chat settings do not control Agents.

Use the [permissions menu in the composer](screenshots/agent-composer.png) or
[**Agent settings → Permissions**](screenshots/agent-permissions.png)
to choose how much access to give Codex or Claude. Change it while the thread
is idle. The choice applies when you send a message, including a queued
follow-up. Castle remembers it for that thread, project folder and agent
account on this device. New threads and forks start with default permissions.

- **Default permissions** allow edits to project files and sandboxed
  commands. Codex uses workspace writes, restricted network access and
  on-request approvals. An agent in the default folder can edit every
  project in it.
- **Full access** lets the agent run commands, use the network and change
  files outside the project without routine approvals. Only enable it for
  trusted work. After you confirm, the composer shows **Full access**.
  Choose **Default permissions** there to turn it off. Agent questions
  and restrictions imposed by the CLI or your organization still apply.

Castle checks the permissions Codex reports when opening a thread and
reopens it when the mode changes. If a thread fails to reopen with full
access, Castle clears that grant so you can try again with default
permissions. Full access requests Codex’s
[`danger-full-access` mode](https://developers.openai.com/codex/agent-approvals-security/)
with the approval policy set to `never`.
Messages sent from a paired device always use default permissions.

The sandbox can allow reads outside the project. Local CLI configuration,
project instructions, tools, hooks and command rules can affect execution.
Files in the checkout, including any `.castle` files, may be accessible
to Codex.

Castle shows one-time command and network decisions and file approvals with
a known patch. It also supports non-secret questions with suggested or
typed answers. Persistent write grants, extra permission profiles and MCP
forms are declined. Unsupported callbacks return an error.

### Running and reviewing work

- After sign-in, right-click the chat header or open the selected thread’s
  **…** menu in the sidebar for **Agent settings**. **New Codex threads** sets
  this account’s defaults on this device. Until you choose one, Castle uses
  the model from `config.toml`, or else the one Codex marks as its default.
  Select a model to see the reasoning efforts it offers.
  **This thread** and the composer menus change only the selected thread.
  Existing queued messages retain their original model and effort. **Refresh**
  requests available models and usage again.
- By default, **Return** sends a new turn or queues a follow-up.
  **Shift-Return** adds a line. Turn off **Send with Return** to add
  a line with Return and send with **⌘Return** while idle. During a
  turn, **Queue** schedules a follow-up and **⌘Return** steers the
  current turn with either setting.
- Type `/` at the start of the message to see **/review** and **/commit**.
  Type to filter, use ↑ or ↓ to choose, **Tab** to complete, and **Escape**
  to close the list. Tab never sends a request.
  - **/review** opens the base branch picker. Filter by name and press
    **Return** or click a branch to start the review in this chat. The list
    includes local and remote-tracking branches already on disk. Codex uses
    its inline reviewer. If the chat followed an agent into another checkout,
    Castle gives the reviewer the worktree path and base explicitly. Claude
    receives the same comparison as a read-only review request.
  - Send **/commit** to ask the agent to create one local commit. It is
    instructed to commit staged changes first or, if nothing is staged,
    stage only the task’s changes. It should ask if the scope is unclear
    and leave unrelated edits alone. The instructions exclude pushing and
    amending. **Draft commit** in Changes still only asks for a message.
  - Both commands wait for an explicit send or selection while the agent
    is idle. Attachments and unsent diff comments stay in the composer.
- While an agent works, the end of the conversation names the current step and
  counts the time. Finished steps fold into one line, such as “Edited 3 files,
  ran 2 commands”. Select it to see each step and its output. The agent’s
  answer stays in view, and a failed step is counted on the folded line.
- Point at an answer for its actions: copy, edit the prompt again, save a
  note or create a task. The latest answer always shows them.
- **Stop** interrupts the turn and leaves applied edits in place. After
  interruption or failure, review the paused queue before choosing
  **Send next**. Pending requests stay with the originating thread.
- Click the green and red line counts in the header to open **Changes**.
  It shows Git status for the project, including changes present
  before the latest turn. In a worktree it also includes commits made since the
  worktree branched off. It opens beside the conversation when the window
  has room, with every file in one scroll. The arrow beside a file’s name folds it.
  Files with more than 500 changed lines start folded. The diff updates as
  Codex finishes each edit. A clock marks a file that was edited before the
  latest turn.
  **Draft commit** and **Draft PR** prepare prompts for review.
  Neither action commits, pushes or publishes.
- To comment, point at a line and press **+**, or use the comment button on a
  file. Type and press **Return**. If the line changes later, the comment moves
  to the top of its file. Comments from any number of files collect in the
  composer. The next message sends
  them as text below your note, each with its path and line numbers.
  A comment still being typed goes too. Unsent comments are saved with the
  text draft and return as text after a restart.
- Threads can run at the same time in the same folder or checkout. They
  share files, so one agent can overwrite another’s edits.
  To keep edits separate, right-click the header and choose **New worktree from**.
  Git creates a sibling checkout and a local branch named `castle-…` from
  HEAD or the chosen branch. Uncommitted edits stay in the original checkout.
  Closing the thread leaves the worktree and branch in place.
- A file’s own **…** menu opens the file or undoes the latest turn’s edits to
  it. Undo requires a repository opened at its root, a clean file before
  the latest turn, unchanged HEAD and branch, and an unstaged patch
  matching the turn. In a worktree, the file also can’t have commits since it
  branched off, and Undo starts with the first turn that begins there. Castle
  checks the preview again before reversing it.
  For other changes, review the diff and use Git directly.

### Threads, projects and context

A new thread starts on first send. The sidebar groups open threads by
project and shows waiting, working and unread states. Click **Agents** in
the top bar to jump to a thread needing input or an unread result.
Click **+** beside **Search** at the top of the sidebar to start a thread.
The composer’s project menu lets you change projects until the first message.
It keeps the draft and removes files attached from the previous project.
**Search** uses loaded messages and thread titles. Load earlier turns or
older threads to extend the results.

Select the thread’s title to rename it. Use the pin and archive icons
on the right of the header or right-click the header to fork, compact
or close the thread. Closing releases it without deleting Codex history.
On a reconnect, Castle reads the stored turns before sending a follow-up.

Castle keeps agent settings, thread model choices, pinned items, project
context, drafts and queued messages in a local JSON cache for each
CLI account, outside Castle libraries and sync. The cache may contain
source, attached library text and Canvas diagrams.
To restore a draft, start a new thread, right-click its header and choose
**Projects…**. Review the draft before sending.
Clipboard images expire on close. Optional notifications in the packaged
Mac app report a status without including project or conversation text.

Type `@` or open **+** to choose **Files**, **Tasks**, **Canvas**, **Notes**,
**Events** or **People**. Type to narrow either list. Use ↑ and ↓ to
highlight a result, Return or Tab to choose it, and Escape to go back.
**Files** starts with up to 256 visible files and folders in the project root.
Typing a path there asks the CLI for matches. All library searches stay
in Castle. Agents receive no library search tool.

Each library item becomes a removable attachment. Click its name to
preview what will go to the agent. **Implement with an agent…** attaches
the task and prepares a draft. Dropping a note, person or Canvas tab uses
the same attachments. Choosing the item again refreshes its snapshot.
Queued messages keep the version you attached. Each snapshot can contain
up to 32,000 bytes of text.

Tasks include descriptions, Markdown bodies with checklists, status,
deadlines, people and task relationships. Notes include their Markdown
body. Events include the schedule, description and participants. People
include only the name, company and department.

Canvas supplies a simplified diagram, card text, positions, groups and
labelled connections. File cards identify the linked document without
including its contents. Choose the active selection to share just those
cards, the cards inside selected groups and the connections between them.
Dropping a Canvas tab uses its selection when available.

**Save draft as context** in Agent settings stores text for that project.
Use **Insert context** or the composer’s **+** menu to add it to a draft.
Review any private material before sending. **Save note** asks
before storing a response in the current library. **New task** opens an
editable task form.

### Local terminal

The [terminal](../crates/castle_app/src/ui/coding/terminal.rs) opens on demand
in the selected chat’s working folder. Click **Terminal** beside **Usage**
to open it. **⌘J** and **Control + backtick** both toggle the panel.
Drag its top edge to resize it. Select text and use ⌘C or ⌘V to copy or paste.
Control-C interrupts a foreground command.

Each checkout has one shell per window. Hiding the panel or switching chats
keeps its processes and scrollback. Return to that checkout to resume. After
`exit`, **Restart** opens a fresh shell. Closing the window, ending the
terminal or removing its worktree closes the session.

Commands run with your local shell’s permissions. The agent’s approval rules
apply only to the agent. Castle keeps terminal output and keystrokes out of
agent messages, saved drafts and library sync. Your shell can still save its
own history, and agents working in the same folder can see file changes.

### Projects and worktrees

**Default folder** in Agent settings is where your first chat starts.
**New thread** uses the folder where the selected chat began, even if its
agent has since moved to a worktree. You can pick another project in the
composer before sending.

Castle looks for Git repositories directly inside the default folder, without
searching deeper. [Git’s own list](../crates/castle_runtime/src/coding/git/worktrees.rs)
says which worktrees belong to a repository, so they can be anywhere on disk
and made by any tool. Castle checks again when the window becomes active and
when a turn ends.

The sidebar shows a project while it has an open thread, and lists only
threads. A hidden project still shows when one of its agents works or needs
input. Archiving a thread uses Codex’s own archive, and for Claude only changes
Castle’s list. Castle can restore the threads it archived since this list was
added.

A thread starts in its project’s folder and [follows its agent](../crates/castle_runtime/src/coding/place.rs)
to another checkout of the same project:

- An edit moves the thread to the checkout that holds the file, and so does
  Claude’s own worktree tool. A command that ran `git worktree add` moves it to
  the worktree of that name that Git lists since. A Codex command moves it into the worktree it
  ran in, but never back. Reading a file moves nothing. Neither CLI reports a
  `cd` inside a command, so work done only that way in an older worktree
  doesn’t move the thread.
- What an agent reports only suggests a folder. The thread moves when Git lists
  that folder for the project. A file in another repository moves nothing.
- Git status, Changes, Undo and links to files use the worktree. The CLI still
  gets the folder the thread started in, as it finds the conversation by it.
- Changes compares the worktree with the last commit it shares with the one
  checked out in the project’s folder. Without a shared commit it shows
  uncommitted edits.
- Reopening a thread or forking all of it keeps the worktree. A fork from an
  earlier message starts in the project’s folder, as the agent can have moved
  later. If the worktree is gone, the thread is back in its project’s folder.
  Castle checks this when you return to it, before each message and with every
  Git refresh.

**Remove worktree…** runs `git worktree remove`, never for the original
checkout. It is unavailable while an agent works there or a message is
unsent. Castle first shows how many uncommitted changes would go, and says
when commits are on no branch. If the worktree changes before you answer, or
contains another worktree, nothing is removed. Files Git ignores are deleted
without being counted. A thread that moved there stays open and returns to its
project’s folder. One that started there closes. The CLIs keep those
conversations, but Castle can’t reopen them without the folder.
Worktrees that no thread uses are left to Git.

The default folder and hidden projects are saved on
this device in `code/projects.json`, apart from any agent account.

The [runtime interface](../crates/castle_runtime/src/coding.rs) separates
GPUI actions and events from transport details. Keep provider-specific
requests out of the composer and library chat.

### Claude

The [adapter](../crates/castle_runtime/src/coding/claude.rs) runs the
installed, unmodified `claude` CLI and exchanges JSON lines with it. The
messages follow the types published with the Claude Agent SDK. They were
checked against CLI 2.1.358. A later CLI can change them.

> [!IMPORTANT]
> Anthropic [does not let third-party apps](https://code.claude.com/docs/en/legal-and-compliance)
> offer Claude.ai login or route requests through users’ plan credentials.
> People may sign in to Claude Code themselves. The documentation does not
> say how this applies to an app that drives the user’s own CLI. Ask
> Anthropic before distributing Castle with this feature.

**Account.** Castle has no Claude sign-in and never reads credentials. It
asks a short-lived `claude` process for the account, models and usage. Only
a Claude subscription is accepted. Castle removes API keys and provider
settings from the environment it passes on, and refuses an account that
reports either. The check repeats when a thread’s process starts, before
the first message is sent. After an account change, Castle closes that
account’s threads.

**Processes.** Each thread starts a process when you send its first
message, search in **Files** or type `$`. Changing the model, effort or permissions
restarts it and resumes the conversation. Quitting Castle interrupts
running turns. If Castle crashes or is forced to quit, Claude can still finish its current
turn. Background tasks and scheduled wake-ups are off, so no work starts
after a turn ends.

**Permissions.** By default Castle requests `acceptEdits` and the CLI’s
sandbox. Claude can ask before using the network, running unsandboxed
commands or editing files outside the project. **Full access** requests
[`bypassPermissions`](https://code.claude.com/docs/en/permission-modes)
with the sandbox off. Castle stops the turn if the CLI doesn’t confirm
the selected mode and sandbox setting.
**Allow once** never saves a rule. Your `CLAUDE.md`, settings, permission
rules, hooks, plugins and MCP servers apply as in Terminal, so a rule of
your own can allow more.

**History.** The CLI stores conversations in `~/.claude/projects` in an
[undocumented format](../crates/castle_runtime/src/coding/claude/history.rs).
Castle reads it to reopen or fork a thread and skips what it doesn’t
recognize. The sidebar lists only Claude threads started in Castle.
Archiving one removes it from that list and leaves Claude’s copy. The CLI
[deletes old conversations](https://code.claude.com/docs/en/settings) by
itself, after 30 days by default.

**Settings.** Models, defaults, pins and drafts belong to each agent’s
account. Without a saved default, Castle uses the model from Claude Code’s own
settings. **Send with Return**, notifications, recent projects and project
context apply to both. Claude and Codex can [share a checkout](#running-and-reviewing-work).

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

To check Agents without spending credits, run `cargo xtask check-gpui`. A
scripted child process for each agent exercises JSON lines over real pipes. Protocol tests
cover sign-in, billing isolation, concurrent turns, history and cancellation.
A GPUI test uses a temporary library and simulated coding events.

For a live check, launch `cargo xtask dev -- --library /path/to/Copy.castle`,
open Agents and select a disposable checkout. Ask Codex to add a small test
and run it. Compare the displayed changes with the working tree, interrupt
a follow-up, then reopen the folder and resume the thread. Repeat with
Claude. This uses the signed-in ChatGPT and Claude accounts.
