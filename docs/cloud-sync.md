# Host a Castle workspace

Castle Server hosts private projects for Castle on macOS, iPhone and iPad. Each device keeps a portable local project. The service operator can read project contents.

## Upgrade from the browser client

Before replacing a server that still serves the browser client, save any open drafts. Check **each browser profile and installed app** that was used to edit a project. Pending edits live on that device and a server backup cannot capture them.

1. Open each project in the old client. Choose **Project settings → Sync now** and verify that the changes reach another device.
2. If changes remain pending, choose **Export local changes** and keep `castle-local-changes.json` in a private location. Keep a separate export for each project and browser profile.
3. In Castle, choose **Switch Library → Import recovery archive**, select the JSON export and give the recovered project a new filename. The CLI equivalent is `castle project import-recovery castle-local-changes.json Recovered.castle`.
4. Check the recovered notes and tasks before removing browser data. Copy any edits you need back to the shared project. The importer takes the latest pending text for each item. It skips cached server content and attachments. Use **Review conflicts** on the shared project for conflicts already recorded by the server.

Back up the server database before upgrading. The new server serves only the synchronization and authenticated project export APIs. Browser sessions and installed browser apps can no longer sync. Connect the GPUI app with a new ticket and revoke old browser devices in **Manage devices**.

## Start the server

Build from the repository root with its Rust toolchain. The server requires a persistent, writable directory for the database, its journal and the local administration socket.

```sh
cargo xtask build server
mkdir -p "$HOME/castle-cloud"
chmod 700 "$HOME/castle-cloud"
target/release/castle-server --database "$HOME/castle-cloud/workspace.db" serve
```

The service listens on `127.0.0.1:8941`. For remote devices, put an HTTPS reverse proxy in front of this listener. For example, with Caddy, replace the example hostname with a domain pointed at your server.

```caddyfile
castle.example.org {
    reverse_proxy 127.0.0.1:8941
}
```

Run the server under your usual process supervisor. Keep the data directory on durable local storage and restrict operating-system access to the service account. Use the same URL on each device. Loopback HTTP is supported for development.

## Connect a device

1. Issue a single-use ticket on the host. Repeat for each device, using the same account name for devices belonging to one person. Unix hosts accept this command while the service is running.
2. In Castle, open **Cloud projects**, enter the server URL and ticket, then choose **Connect**.
3. To host an existing library, open the local project in Castle and choose **Enable sync for this project**. Connect on a second device and choose the project. Its first download requires connectivity.
4. Open the project from recents when offline. Search, edit Markdown or update tasks. **Saved on this device** indicates a durable local save. **Synced** indicates that the device has received the server’s acknowledgement.

```sh
target/release/castle-server --database "$HOME/castle-cloud/workspace.db" login-ticket alice
```

Share tickets privately. Castle on Apple devices stores its server-specific credential in Keychain.

### Physical iPhone on a private LAN

For a local test with your own certificate authority, set `CASTLE_LOCAL_TLS_ENDPOINT` to the exact HTTPS URL and `CASTLE_LOCAL_TLS_CA_PEM` to the public CA certificate when building the phone app. The server certificate must include the hostname or IP address used in that URL. This build trusts the supplied CA only for that endpoint. Start the server behind a TLS proxy reachable from the phone and allow Castle local network access in iOS.

Connect using **More → Cloud projects** and a one-time ticket. For a development install through Xcode, you can also copy the ticket into the app container as `Documents/castle-local.ticket` and launch with `CASTLE_LOCAL_PROJECT` set to the project ID. Castle consumes the ticket, stores the device credential in Keychain, downloads the replica and opens it. Subsequent launches reopen the local project from recents.

## Share a project

In **Cloud projects**, the owner opens **Members** for a project, chooses **Invite editor** or **Invite viewer**, and copies the single-use invitation code. The recipient connects with a device ticket for their own account, enters the code and chooses **Join project**. Editors can change content and viewers can read it. The owner can change a member’s role or remove access.

**Manage devices** lists the devices for your account. Choose **Sign out here** or **Revoke access** and confirm. A revoked device keeps any data it has already downloaded.

**Change history** lists the most recent changes first. Choose **Older changes** for earlier entries. **Review conflicts** shows both versions of overlapping edits. Choose **Next conflicts** to review another page. Selecting a version records a new revision. Unrelated Markdown edits and independent task fields merge automatically. If merging would exceed the 16 MiB document limit, Castle asks you to choose a version and keeps that version intact.

**Update the sync server before editing widgets across devices.** Older
servers can combine individual lines of structured data such as latitude
and longitude from different edits. On an updated server, if two devices
change a board differently and any version contains `castleElement`, choose
one complete version in **Review conflicts**. This applies even when the
edits touch different cards. Matching and one-sided changes still sync
automatically.

**Update the sync server before drawing on the calendar or notes across
devices.** An updated server keeps the strokes from both devices, and a
stroke erased on one of them stays erased. An older server can ask you to
choose one version when two devices draw on the same month or note while
offline.

## Attachments, recovery and backups

Native clients download text immediately and fetch large audio/video chunks on demand. **Offline attachments** lets you cache an entire attachment before disconnecting. A downloaded `.castle` export includes the attachment bytes. **Save a copy** creates an independent local project with a new UUID.

If a device loses write access before it can upload, its outbox remains durable. Use **Export pending edits** in native Castle to save a portable recovery archive containing the queued changes and their binary chunks.

To recover a native archive, choose **Switch Library → Import recovery archive**, select the exported `.castle` file, then choose a new project filename. Castle verifies the attachment data and opens an independent local project with the latest surviving version of each pending item. The archive, original project, and sync queue stay intact. Unchanged items are absent and pending deletions are skipped. References to unchanged items may need the original project.

The CLI can also export and import a native recovery archive. Use a fresh destination for each command.

```sh
castle project recover Journal.castle Pending.castle
castle project import-recovery Pending.castle Recovered.castle
```

For a server backup, stop the process, take a checkpointed backup, and restart it. The destination must be a new file. To restore, run the service against the backup in a private directory. The backup includes project history, content, memberships and device credential hashes. A portable project export is suitable for recovering the contents of a single project.

```sh
target/release/castle-server --database "$HOME/castle-cloud/workspace.db" backup "$HOME/castle-cloud/backup.db"
target/release/castle-server --database "$HOME/castle-cloud/backup.db" serve --listen 127.0.0.1:8942
```

## Implementation

- `crates/castle_project` upgrades a project to version 2 on opt-in. Entry identities, parent versions, the outbox and the last confirmed cursor live in the project database. Local content and pending operations share a transaction. Attachment chunks are retained while a queued change references them.
- `crates/castle_sync` defines the protocol, credential handling and three-way merge. The server uses per-entry ancestry for reconciliation and a separate ordered cursor for catch-up. A repeated operation ID returns its original acknowledgement.
- `crates/castle_server` owns the authenticated HTTP API, ordered revision history, object storage, project snapshots and authenticated exports. Native clients transfer missing chunks by SHA-256 digest.
- Open clients keep an authenticated change request pending for up to 25 seconds. A committed edit wakes clients watching that project. They fetch revisions after their last saved cursor, including any missed while offline. Older servers and interrupted notification connections fall back to periodic sync.
- The project owner applies incoming changes and refreshes the compiler and editor working directory. Background network transfers let local saves continue while the server is unreachable.

The multi-replica integration tests create temporary projects, start a loopback service, exercise disconnected editing, retry uploads, recover conflicts, check authorization and restore a server backup.

```sh
cargo test --locked -p castle-sync -p castle-project -p castle-server
```
