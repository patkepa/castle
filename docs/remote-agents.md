# Remote Agents on iPad and iPhone

## Use the Mac’s agents

1. [Pair your device](cloud-sync.md#pair-an-iphone-or-ipad-with-iroh) with the
   Mac running Castle’s built-in Iroh host. Existing pairings work after
   updating the Mac. There’s no second permission step.
2. If you haven’t used Agents on the Mac before, open **Agents**, choose
   a default folder and sign in to Codex, Claude or both.
3. Open **Agents** in the iPad app switcher or **More → Agents** on iPhone.
   On iPhone you can move Agents into the tab bar. Select a thread, or use
   **New thread** to start work in the shared folder.

[iPhone pairing screen](screenshots/agents/iphone-pairing.png) ·
[Mac confirmation](screenshots/agents/mac-pairing.png)

**Pair only devices you trust.** Paired devices on the host’s account get
**Control + approve** automatically. They can see conversations, send work
that runs commands or edits files, and respond to approval requests. You
still decide each approval. New turns use default permissions even if the
thread has **Full access** on the Mac. Inviting someone to a library project
doesn’t give their account access to Agents.

Castle connects to the Mac’s current Agents folder on the first request.
If the Mac hasn’t opened Agents since launch, Castle uses the saved default
folder without switching tabs. If the Mac is in another worktree, the device
uses the original project folder. Threads in the other worktree stay on the Mac.
Changing threads on the Mac leaves a connected device in its original folder.
To move it, choose a folder in Agents, select the device in **Sync & devices**
and choose **Use current Agents folder** under **Remote Agents**.
Reopen older threads on the Mac before viewing them remotely.

## Optional device limits

On the hosting Mac, open **Sync & devices**, select the device and look
under **Remote Agents**. The Mac remembers these settings across restarts.

| Access | What the device can do |
| --- | --- |
| Control + approve (default) | Control Agents and allow once or decline a pending approval with a complete preview. Oversized previews require the Mac. |
| Control | Read and review changes, attach Castle items, start threads, choose a model and effort, send, queue, steer, answer questions, stop, pin, rename, compact and archive. |
| View | Read and search shared threads, expand plans and tool output, see outstanding requests and inspect changes from the latest turn. |
| Off | Keep library sync without Agents. |

Keep the Mac awake with the hosting window open. The Mac keeps working if
a mobile device sleeps or loses its connection. Closing the window, stopping
hosting or switching agent accounts ends the current session. A paired
device can reconnect automatically when the Mac is ready. **Remove device**
revokes both library and Agents access. Pairing again creates a new device
with default access.

## Work in a conversation

[See iPhone chat](screenshots/agents/iphone.png) ·
[iPhone review](screenshots/agents/iphone-review.png) ·
[Attachment preview](screenshots/agents/iphone-attachment.png) ·
[iPad review](screenshots/agents/ipad-review.png)

The [Brick layout](../DESIGN.md) uses the same Markdown, copy controls,
plans, steps and conversation width as the Mac. Expand a command to read
its output. **Search** filters the thread list by title and finds text in
the loaded conversation. **Changes** opens the latest turn’s diff next to chat
on a wide iPad. On narrower screens, choose **Chat** to return.

Choose a model or effort in the composer. You can also use `/model <name>`,
`/effort <level>`, `/diff` and `/compact`. With a keyboard, use ⌘F to
search, ⇧⌘[ and ⇧⌘] to move between threads, and ⌘. to stop a turn.
Use the thread menu to pin, rename, compact or archive an idle thread.

While the agent works, **Steer** adds instructions to the current turn
when it uses default permissions. **Queue** saves up to eight follow-ups
for the Mac to send in order. The device sees only its own queue. Edit
returns a message to the composer after the Mac confirms removal.
Resume a paused queue on the device that queued it. Use the Mac for a
queue containing local messages or messages from different devices.

## Review a change

Open **Changes** and tap the comment icon beside a file to comment on
the file. Select lines to comment on a range. You can fold files or
collapse the entire patch. A comment stays in the device draft until you
send, queue or steer. Tap its chip to revise or delete it. You can send a
review on its own. Each comment includes its file and any original line
numbers in the message.

If the Mac sends a new patch, comments whose lines changed appear under
the file heading. Comments on missing files stay above the patch. Clipped
or unrecognized patches and View grants allow reading only. A review
message asks the agent to make changes. Git and file operations stay on
the Mac.

## Attach from Castle

Choose **+** beside the model, select a category and search the library
open on the device. Tap a task, note, person, event or canvas to attach
its current text. Canvas includes cards, positions and connections.
Drawings and images stay on the device. Selecting the same item again
updates its snapshot. Tap the chip to preview the text or the cross to
remove it.

Send a message or review with the items. The receiving Mac passes their
text as reference material to the selected agent. Pick only content you
want to share with that provider. A message can carry up to eight items
of up to 32,000 bytes each, with a combined 64 KiB limit including titles.
Editing a queued message restores its snapshots. A Mac that predates
attachment support leaves the **+** control hidden.

## How it works

The [mobile view](../crates/castle_app/src/ui/remote_agents.rs) sends
[versioned requests](../crates/castle_sync/src/agents.rs) over Castle’s
authenticated Iroh connection. The [embedded server](../crates/castle_server/src/agents.rs)
looks up the device from its credential and hands the request to its
bounded, revocable channel. Only a watch from a paired device on the
host’s account can open a session. The host stores optional device limits
in `agent-access.json` in its private server directory. A standalone server
has no agent runner.
An [Iroh relay](https://docs.iroh.computer/about/faq) forwards encrypted
traffic. There is no extra port, shell endpoint or model proxy.

The [Mac window](../crates/castle_app/src/ui/coding/remote.rs) serializes
local and mobile actions against the same CLI clients. It verifies the
folder identity and signed-in accounts before showing or changing a thread.
Each turn gets an opaque ID on the Mac before the provider reports its own.
A one-use ticket prevents a lost reply from running the same command twice.
The next snapshot carries the last accepted ticket and thread. An uncertain
command is never queued for automatic delivery.

Optional snapshot fields add model choices and structured lines to the
original messages. A client paired with an older Mac keeps the basic chat
and approval controls. The Mac rechecks the original grant, account and
checkout before sending each queued follow-up. Revoking or replacing
access cancels outstanding queued work for that grant. It does not stop
a turn that has already started. Queued device messages stay out of the
Mac’s draft recovery files.

One foreground watch per view waits for a change or a five-second heartbeat.
On return from [iOS suspension](https://developer.apple.com/forums/thread/799259)
the client requests a fresh view. Drafts remain in memory on the device.
Agents data stays out of project files, sync revisions, presence and exports.
Host-side CLI history and normal desktop recovery still apply.

## Current limits

- Each device sees one folder and up to 100 open threads with submitted
  turns. Threads in a different active worktree are excluded.
- The selected thread shows up to 160 recent entries, 96 KiB of transcript
  and 96 KiB of the latest turn’s diff. Individual messages are capped at
  32 KiB. Tool details have a separate 48 KiB budget with up to 16 KiB
  per step. See the Mac for complete history, output and larger changes.
- Terminal, filesystem and image attachments, account settings, worktree
  administration and Git actions stay on the Mac. Opening **Changes**
  fetches the latest turn’s diff. The Mac checks Git status before dispatch so
  the same per-file Undo rules apply as for local messages.
- Castle uses the existing desktop CLI adapters. Before distribution, check
  the Claude adapter against [Anthropic’s authentication rules](https://code.claude.com/docs/en/legal-and-compliance).

## Validation

The app tests exercise the phone and tablet layouts with a simulated host,
and the Mac with recorded adapter commands. The server tests cover local
automatic pairing access, saved limits, revocation during a request, library sync
and a switch from direct Iroh to a loopback relay. No real provider or
physical mobile device is required for those tests.

On a Mac with Metal, run
`cargo test -p castle-app --bin castle-app -- render_synced_chats render_paired_agents --ignored`
to capture chat and pairing screenshots in `target/agents-review/`.

For a device check, start a turn on the Mac, lock the iPhone, switch networks,
answer from iPad and reopen the phone. Check that the three screens agree.
Repeat with a large diff during an attachment upload, a sleeping Mac, a
host restart and device revocation.

## Earlier transport experiment

These measurements come from a separate prototype. The shipping protocol
uses bounded snapshots instead of the prototype’s event pages.

An isolated Rust test added four calls to Castle’s existing Iroh transport
to watch a thread, send a prompt, decide a file approval and stop a turn.
It used Castle’s actual pairing, server and coding adapters with scripted
Codex and Claude children over stdio. The two logical mobile clients had
different device credentials and shared one client endpoint on one Mac.

| Test | Result for each adapter |
| --- | --- |
| Drop the direct connection after three text updates, pause 450 ms and reconnect through a local relay | All 100 updates arrived in order. The first catch-up page recovered 24 missed events in the recorded run. |
| Add 80 ms of delay per subsequent watch and sync a note concurrently | The client caught up in batches. The note was the only project revision. |
| Retry a send and decide an approval twice | The original send ran once. The valid decision produced a diff. The second decision was rejected. |
| Send a follow-up and try to stop the previous turn | The stale stop failed. Stopping the current turn succeeded. |
| Compare permissions | A read-only client saw the same completed turn and could neither send nor approve. An ungranted device could not read. Revocation cut off an outstanding watch and further sends. |

For 100 reads of a completed thread on each warm connection, the 95th
percentile was 5.2 ms direct and 7.9 ms relayed for the 2,256-byte Codex
fixture, and 1.4 ms direct and 1.8 ms relayed for the 2,426-byte Claude
fixture. These figures measure local request overhead only. Neither provider
was contacted and the relay ran on the same Mac.
