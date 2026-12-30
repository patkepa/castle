# Remote Agents on iPad and iPhone

## Use the Mac’s agents

1. [Pair your device](cloud-sync.md#pair-an-iphone-or-ipad-with-iroh) with the
   Mac that runs Castle’s built-in Iroh host. Update Castle on both ends.
2. On the Mac, open **Agents** and sign in to Codex, Claude or both. Select
   a thread or a new chat in the exact folder you want to share.
3. On the Mac, open **Sync & devices**, select the paired device and check
   the path and agents under **Remote Agents**. Choose a permission below.
   Repeat for each device.
4. Open **Agents** in the iPad app switcher or **More → Agents** on iPhone.
   On iPhone you can move Agents into the tab bar. Select a thread, or use
   **New thread** to start work in the shared folder.

| Permission | What the device can do |
| --- | --- |
| View | Read open threads, progress, outstanding requests and changes from the latest turn. |
| Control | Also start a thread, send a follow-up when idle, answer questions and stop the current turn. |
| Control + approve | Also allow once or decline a pending approval with a complete preview. Oversized previews require the Mac. |

**Grant control only to a device you trust.** A prompt can run commands,
modify files and use the Mac’s signed-in agent accounts. Folder selection
controls which threads Castle shares. The CLI’s own permissions determine
which files and tools it can use. Messages sent from a paired device use
default permissions even when the thread has **Full access** on the Mac.
Messages, command descriptions and patches can contain sensitive information.

The Mac must be awake with the hosting window open. You can switch tabs.
The Mac keeps working if a mobile device sleeps or loses its connection.
Choose **Turn off access** on the device’s detail screen to withdraw the
grant without interrupting library sync. Each new grant replaces the previous
folder and permissions for that device. Closing the window, stopping hosting,
changing agent accounts or removing the device ends access. Reopen older
threads on the Mac before viewing them remotely.

## How it works

The [mobile view](../crates/castle_app/src/ui/remote_agents.rs) sends
[versioned requests](../crates/castle_sync/src/agents.rs) over Castle’s
authenticated Iroh connection. The [embedded server](../crates/castle_server/src/agents.rs)
looks up the device from its credential and hands the request to its
bounded, revocable channel. A standalone server has no agent runner.
An [Iroh relay](https://docs.iroh.computer/about/faq) forwards encrypted
traffic. There is no extra port, shell endpoint or model proxy.

The [Mac window](../crates/castle_app/src/ui/coding/remote.rs) serializes
local and mobile actions against the same CLI clients. It verifies the
folder identity and signed-in accounts before showing or changing a thread.
Each turn gets an opaque ID on the Mac before the provider reports its own.
A one-use ticket prevents a lost reply from running the same command twice.
The next snapshot carries the last accepted ticket and thread. An uncertain
command is never queued for automatic delivery.

One foreground watch per view waits for a change or a five-second heartbeat.
After connecting, the [Inbox](../crates/castle_app/README.md#inbox)
keeps watching thread summaries across tabs. Choose **Review request** to
load the selected thread and act on its current request. The inbox uses the
same grant, one-use ticket and request checks as Agents.
On return from [iOS suspension](https://developer.apple.com/forums/thread/799259)
the client requests a fresh view. Drafts remain in memory on the device.
Agents data stays out of project files, sync revisions, presence and exports.
Host-side CLI history and normal desktop recovery still apply.

## Current limits

- Each device sees one folder and up to 100 open threads with submitted
  turns. Threads in a different active worktree are excluded.
- The selected thread shows up to 160 recent entries, 96 KiB of transcript
  and 96 KiB of the latest turn’s diff. Individual messages are capped at
  32 KiB. See the Mac for complete history, step output and larger changes.
- Terminal, attachments, model configuration, worktree administration and
  Git actions stay on the Mac. Opening **Changes** fetches the latest
  turn’s read-only diff. The Mac checks Git status before dispatch so
  the same per-file Undo rules apply as for local messages.
- Castle uses the existing desktop CLI adapters. Before distribution, check
  the Claude adapter against [Anthropic’s authentication rules](https://code.claude.com/docs/en/legal-and-compliance).

## Validation

The app tests exercise the phone and tablet layouts with a simulated host,
and the Mac with recorded adapter commands. The server tests cover local
pairing, grant removal, revocation during a request, normal library sync
and a switch from direct Iroh to a loopback relay. No real provider or
physical mobile device is required for those tests.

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
