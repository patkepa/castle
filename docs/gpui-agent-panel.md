# Agents

The [Agents tab](../crates/castle_app/src/ui/coding.rs) is a native client of
[Codex App Server](https://developers.openai.com/codex/app-server/) and of
the [Claude CLI](#claude). Either works without the other. Opening the tab
connects to both over stdio. The first time, it only asks for the
[default folder](#projects-and-worktrees). After that, the composer opens
immediately. If you send a message while the agent is connecting, Castle
delivers it when the agent is ready. If the agent can’t run, the
message returns to the composer. A new thread’s model menu lists both agents’
models, and the choice also picks the agent. An agent that isn’t ready
shows its next setup step there instead. After the first message the agent
stays with the thread. There is no Castle coding daemon or model proxy.
On iPhone and iPad, [Remote Agents](remote-agents.md) controls these same
Mac sessions through the embedded Iroh host. Pairing enables control and
the ability to answer approval requests. A device can open the Mac’s
saved default folder even while another tab is active.

The sections below describe Codex. [Claude](#claude) lists what differs.

Codex owns tool execution, context management and stored history.
Castle requests the chosen model, effort and sandbox policy for each turn.
Ask for a plan, a review or an implementation in the same conversation.

## Account and permissions

The [shared launcher](../crates/castle_runtime/src/ai/cli/process.rs) looks for
`codex` on PATH and in common standalone and Homebrew locations. Use a
recent CLI supporting `app-server --forced-login-method chatgpt` and the v2
protocol (developed against 0.180.0). The [shared Codex connection](../crates/castle_runtime/src/ai/cli/codex.rs)
initializes the client and calls `account/read`. It accepts a ChatGPT
account only. Browser sign-in uses `account/login/start` and a matching
completion notification, then checks the account again. Codex stores and
refreshes credentials. Signing in affects the shared CLI account.
[ChatGPT plan usage](https://developers.openai.com/codex/auth/) is subject
to the account’s limits.

Use `/permissions`, the permissions menu in the composer or **Agent settings → Permissions**
to choose how much access to give Codex or Claude. You can change it during a turn.
The new choice applies to the next turn, including a queued follow-up.
A running turn and messages that steer it keep their original permissions.
Stop the turn to end its current access. Castle remembers it for that thread, project folder and agent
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
a known patch. If a request interrupts a draft, Return alone leaves the
request open. Click a button or use **Tab** to focus it and **Return** to
choose. The draft returns after the decision. With an empty composer,
**Return** still chooses **Allow once** when the request has focus.
Castle also supports non-secret questions with suggested or
typed answers. Persistent write grants, extra permission profiles and MCP
forms are declined. Unsupported callbacks return an error.

## Running and reviewing work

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
  turn, **Queue for later** schedules a follow-up. **Steer now** or
  **⌘Return** sends a correction to the running turn with either setting.
  Narrow windows shorten the labels to **Queue** and **Steer**.
- Type `/` at the start of the message to see commands. Type to filter,
  use ↑ or ↓ to choose, **Tab** to complete, and **Escape** to close the
  list. Tab never sends a request or applies a setting.
  - Type `/eff` and press **Tab** to see the current model’s reasoning
    options. Press **Return** or click a value to apply it. You can also
    enter a whole command such as `/effort high` if the model supports it.
  - **/model** lists both agents’ models in a new chat. If an ID appears
    twice, the other agent’s entry includes its name. After the first
    message, you can only choose models from the thread’s agent.
  - **/permissions full** asks for confirmation. **/permissions default**
    restores the usual restrictions. Like the model and effort, this
    choice applies to the current thread. You can set it while the agent works.
  - **/settings** opens Agent settings, **/diff** shows Changes and
    **/compact** asks the agent to compact the current conversation.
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
  - Commands leave attachments and unsent diff comments in the composer.
- While an agent works, the end of the conversation names the current step and
  counts the time. Finished steps fold into one line, such as “Edited 3 files,
  ran 2 commands”. Select it to see each step and its output. Steps omit
  failure badges and counts. If the agent can’t finish a turn, the error
  stays in the conversation.
- Your [messages](../DESIGN.md#motion-and-layout) have a lighter background
  than the agent’s replies. Point at a message or tab to its **Copy** button
  to copy just that message, including the original Markdown. On iPad
  and iPhone, **Copy** is always visible.
- Point at a completed turn to edit the prompt in a fork, save the answer as
  a note or create a task. The latest turn keeps those actions visible.
- When a local turn hits a usage limit, Castle shows the reset time and
  sends a continuation in the same chat when usage returns. Keep Castle
  open. You can switch chats, choose **Cancel auto-resume**, or send a
  message yourself to replace the scheduled continuation. Drafts stay
  untouched and the queue stays paused. If the agent supplies no reset
  time, resume manually.
- **Stop** interrupts the turn and leaves applied edits in place. After
  interruption or failure, the paused queue shows every message in order.
  **Edit** moves a message back into an empty composer. **Remove** drops
  just that message. Choose **Resume queue** to send the remaining messages
  in order, or **Send next** if only one remains. Pending requests stay
  with the originating thread.
- Click the line counts in the header to open **Changes**.
  It shows Git status for the project, including changes present
  before the latest turn. In a worktree it also includes commits made since the
  worktree branched off. It opens beside the conversation when the window
  has room, with every file in one scroll. The arrow beside a file’s name folds it.
  Files with more than 500 changed lines start folded. The diff updates as
  Codex finishes each edit. The summary calls out files that already had
  edits when the latest turn started. A clock marks each one.
  Drag across lines and press **⌘C** to copy the text without line numbers
  or diff markers. [Added and modified images](screenshots/agents/mac-image-changes.png)
  appear under their filenames.
  Click an image to open it at a larger size.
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
  share files, so one agent can overwrite another’s edits. A new chat
  shows a reminder when another chat is working in the same checkout.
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

## Threads, projects and context

A new thread starts on first send. The sidebar groups open threads by
project and shows waiting, working and unread states. While an agent works,
its row shows the current action and, when available, the file it’s reading
or editing. Click **Agents** in
the top bar to jump to a thread needing input or an unread result.

When you return to **Agents** after reopening Castle, each agent restores its
open chats as it connects to the same account. Castle keeps the sidebar order
and selects the chat you were reading. Drafts return to their composers and
queues stay paused. Quitting stops running work. Reopening a chat loads its
history without sending a message.

Choose **Close thread** to leave a conversation in **Recent** for its
project. Archived threads stay under **Archived**. A chat needs its original
folder and the agent’s stored history to reopen.

Click **+** beside **Search** at the top of the sidebar to start a thread.
The composer’s project menu lets you change projects until the first message.
It keeps the draft and removes files attached from the previous project.
**Search** uses loaded messages and thread titles. Load earlier turns or
older threads to extend the results.

Open a Markdown link in a reply or click a Markdown file attached to your
draft. In **Changes**, switch between [**Preview**](screenshots/agents/mac-markdown-preview.png)
for formatted text and [**Source**](screenshots/agents/mac-markdown-source.png)
for the original Markdown. Links to specific lines open in
**Source**. You can select and copy text in either view.

Click a local HTML, image, video or audio link in an agent’s reply to
[preview it in the right panel](screenshots/agents-preview.png). The same works for those files attached
to your draft. At narrow widths the preview takes the transcript’s place
above the composer. Press Escape or click **Close preview** to dismiss it.
Switching threads closes the preview and stops playback.

The [Brick](../DESIGN.md) toolbar lets you fit an image to the panel or
view it at full size. Videos and audio use the Mac player. For HTML, use
**Reload preview** after an edit or **View source** to read the file in
**Changes**. Reports can include inline scripts, styles and images, and
load local assets from their own folder and its subfolders. External
resources and navigation to other pages are blocked in the preview.

Castle follows links only after a click. Local links must point inside the
project or its active worktree. Direct HTTPS links to supported images,
audio and video also work. Ordinary web pages open in the browser, and
source links open in **Changes**.

For a new local thread, Castle shows the first line while the agent works.
When the first turn succeeds, Castle asks the same signed-in CLI for a
short title in your language. This uses a little extra quota on that
account. It sends excerpts of your message and the agent's reply to
GPT-6 Luna for Codex or Haiku 5.5 for Claude. Castle adds no attachments,
review comments or tool logs to the request. If the task fails or that
model is unavailable, the first line stays. Castle saves the title locally
for that account. A manual rename always wins. Existing threads keep their
names.

Select the thread’s title to rename it. Use the pin and archive icons
on the right of the header or right-click the header to fork, compact
or close the thread. Closing releases it without deleting Codex history.
On a reconnect, Castle reads the stored turns before sending a follow-up.

Castle keeps open chat IDs and folders, agent settings, thread model
choices, pinned items, project context, drafts and queued messages in a
local JSON cache for each CLI account, outside Castle libraries and sync.
The cache may contain source, attached library text and Canvas diagrams.
To find a draft that didn’t reopen, start a new thread, right-click its
header and choose **Projects…**. Review the draft before sending.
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

## Local terminal

The [terminal](../crates/castle_app/src/ui/coding/terminal.rs) opens on demand
in the selected chat’s working folder. Click **Terminal** beside **Usage**
to open it. **⌘J** and **Control + backtick** both toggle the panel.
Drag its top edge to resize it. Select text and use ⌘C or ⌘V to copy or paste.
Control-C interrupts a foreground command.

Use **+** to open another shell for this checkout. Click a tab or press
**Ctrl Tab** or **Ctrl Shift Tab** to move between shells. End and Restart
affect the selected tab. Hiding the panel or switching chats
keeps its processes and scrollback. Return to that checkout to resume. After
`exit`, **Restart** opens a fresh shell. Closing the window, ending the
terminal or removing its worktree closes the session.

Start a local chat draft with `!`, for example `!cargo test`. Choose
**Run locally** or use the usual send shortcut. The command runs in a
fresh terminal in the chat’s working folder, even during an agent turn.
Use one line. The agent doesn’t receive the command or its output.

Commands run with your local shell’s permissions. The agent’s approval rules
apply only to the agent. Castle keeps terminal output and keystrokes out of
agent messages, saved drafts and library sync. Your shell can still save its
own history, and agents working in the same folder can see file changes.

## Projects and worktrees

Click a project name in the sidebar to browse the selected chat’s checkout.
The disclosure arrow still folds the chats. Open a folder, use the back
arrow to go up a level or click a file for a [read-only preview](../DESIGN.md#motion-and-layout).
Refresh to see new files. The browser lists untracked files too and skips
Git metadata and symbolic links.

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
GPUI actions and events from transport details. Agents and
[automatic titles](ai-tasks.md#shared-desktop-connections) use the same CLI
launchers, account checks, model catalogs and usage reports. Keep
workspaces, thread actions and approval handling in the coding adapters.

## Claude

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

**Account.** Castle has no Claude sign-in and never reads credentials. The
[shared probe](../crates/castle_runtime/src/ai/cli/claude.rs) asks a
short-lived `claude` process for the account, models and usage. Only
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

## Verification

To check Agents without spending credits, run `cargo xtask check-gpui`. A
scripted child process for each agent exercises JSON lines over real pipes. Protocol tests
cover sign-in, billing isolation, concurrent turns, history and cancellation.
A GPUI test uses a temporary library and simulated coding events.

For a live check, launch `cargo xtask dev -- --library /path/to/Copy.castle`,
open Agents and select a disposable checkout. Ask Codex to add a small test
and run it. Compare the displayed changes with the working tree, interrupt
a follow-up, then reopen the folder and resume the thread. Repeat with
Claude. This uses the signed-in ChatGPT and Claude accounts.

### Answering questions

When an agent asks a question, choose a [numbered answer](../DESIGN.md#motion-and-layout)
or type your own. With the conversation focused, press **1** through **9**
to choose an option or **0** to write a reply. In the answer field, numbers
are text. Press **⌘ Return** or **Ctrl Return** to send. Castle collects all
answers for the request before returning them to the agent.
