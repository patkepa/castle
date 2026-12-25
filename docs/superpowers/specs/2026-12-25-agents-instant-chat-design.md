# Agents opens straight into a chat: design

Approved 25 December 2026.

## Intent

Opening Agents, or starting a new thread there, shows a chat you can type in at once. No connecting screen and no folder to choose first.

## Goals

- **Instant chat.** The composer is there while the CLI connects. A message sent early goes out once the agent is connected and its model is known. Setup appears only when the CLI is missing, signed out or disconnected, and the message returns to the composer.
- **One default folder.** It holds all your projects. Choose it the first time you open Agents, or later in Agent settings. Every new thread starts there.
- **Project dropdown.** It sits beside the model menu and lists the default folder, recent projects and the Git repositories in the default folder. **Other folder…** opens the system picker. Changing project keeps the draft. The project is fixed after the first message.
- **Exact models.** The model menus never offer "Codex default" or "Claude default". Without a saved choice, Castle selects the model set in the CLI's own configuration, or else the CLI's default.
- **No blocking between folders.** A turn in the default folder doesn't block agents in the projects inside it, or the other way round. Several chats in the default folder can also run at once.
- **Less in the way.** Remove **Refresh models** from the model menu, the "Use @ for project files…" line, and **Open Castle checkout** with its code.

## Non-goals

- Changing permissions, or how threads, worktrees and history work.
- Removing **Refresh** from Agent settings. It also updates usage.

## Constraints

- Until you pick a project, an agent can edit everything in the default folder. The first-time prompt says so.
- Two agents in one Git checkout still wait for each other. They would overwrite each other's edits, and **New worktree** offers a way around it.
- Account preferences load only after sign-in, so a choice made while connecting has to survive that.

## Approaches

1. **One default project, with a separate Development folder.** No blocking between projects, but two folder settings.
2. **One folder that holds all projects (picked).** One setting. Its cost was blocking between the folder and its projects, so that rule changes too.

## Calls made while writing this

- **(call)** The existing Development folder setting becomes **Default folder**. Its saved value carries over.
- **(call)** **New thread** starts in the default folder, not in the selected thread's project. Forking and reopening a thread keep its project.
- **(call)** In a new thread the dropdown replaces the folder button in the header. The button returns after the first message.
- **(call)** Chats in the default folder can run at once because every new thread starts there and a folder of projects can't have a worktree. Nothing stops two of them from editing the same file, so pick a project for parallel work on the same code.
- **(call)** An early message that can't be sent, because the CLI turns out to be missing or signed out, goes back to the composer. It is never sent later by itself.
