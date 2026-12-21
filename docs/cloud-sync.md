# Host a Castle workspace

Castle Server hosts private projects for the desktop apps, iPhone, iPad and browsers. Each native client keeps a portable project on its own device. The browser keeps an editable replica in IndexedDB. The service operator can read project contents.

## Start the server

Build from the repository root with its Rust toolchain. The server requires a persistent, writable directory for the database, its journal and the local administration socket.

```sh
cargo build --locked --release --manifest-path native/Cargo.toml -p castle-server
mkdir -p "$HOME/castle-cloud"
chmod 700 "$HOME/castle-cloud"
native/target/release/castle-server --database "$HOME/castle-cloud/workspace.db" serve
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
2. On native Castle, open **Cloud projects**, enter the server URL and ticket, then choose **Connect**. On a browser, visit the server URL and sign in with the ticket.
3. To host an existing library, open the local project in Castle and choose **Enable sync for this project**. Connect on a second device and choose the project. Its first download requires connectivity.
4. Open the project from recents when offline. Search, edit Markdown or update tasks. **Saved on this device** indicates a durable local save. **Synced** indicates that the device has received the server’s acknowledgement.

```sh
native/target/release/castle-server --database "$HOME/castle-cloud/workspace.db" login-ticket alice
```

On Android, use the browser’s install action to open Castle as a standalone app. On iOS, the browser workspace also supports Add to Home Screen.

Share tickets privately. Native clients store their server-specific credential in Keychain, Windows Credential Manager or the Linux Secret Service. Linux desktops require `secret-tool`. The browser uses a secure, HTTP-only cookie and retains its local data in that browser profile.

### Physical iPhone on a private LAN

For a local test with your own certificate authority, set `CASTLE_LOCAL_TLS_ENDPOINT` to the exact HTTPS URL and `CASTLE_LOCAL_TLS_CA_PEM` to the public CA certificate when building the phone app. The server certificate must include the hostname or IP address used in that URL. This build trusts the supplied CA only for that endpoint. Start the server behind a TLS proxy reachable from the phone and allow Castle local network access in iOS.

Connect using **More → Cloud projects** and a one-time ticket. For a development install through Xcode, you can also copy the ticket into the app container as `Documents/castle-local.ticket` and launch with `CASTLE_LOCAL_PROJECT` set to the project ID. Castle consumes the ticket, stores the device credential in Keychain, downloads the replica and opens it. Subsequent launches reopen the local project from recents.

## Share a project

In the browser's **Project settings**, the owner can issue an editor or viewer invitation. The recipient signs in with a device ticket for their own account and uses **Join project**. Editors can change content and viewers can read it. **Manage devices** revokes a device's future server access. Revocation leaves previously downloaded data on that device.

**Change history** shows the accepted changes in server order. **Review conflicts** on the native project panel or the browser's project settings shows both versions of overlapping edits. Selecting a version records a new revision. Unrelated Markdown edits and independent task fields merge automatically.

## Attachments, recovery and backups

Native clients download text immediately and fetch large audio/video chunks on demand. **Offline attachments** lets you cache an entire attachment before disconnecting. Browser users can keep an attachment offline in **Documents**. A downloaded `.castle` export includes the attachment bytes. **Save a copy** creates an independent local project with a new UUID.

If a device loses write access before it can upload, its outbox remains durable. Use **Export pending edits** in native Castle to save a portable recovery archive containing the queued changes and their binary chunks. The browser offers **Export local changes** in project settings.

To recover a native archive, choose **Switch Library → Import recovery archive**, select the exported `.castle` file, then choose a new project filename. Castle verifies the attachment data and opens an independent local project with the latest surviving version of each pending item. The archive, original project, and sync queue stay intact. Unchanged items are absent and pending deletions are skipped. References to unchanged items may need the original project.

The CLI can also export and import a native recovery archive. Use a fresh destination for each command.

```sh
castle project recover Journal.castle Pending.castle
castle project import-recovery Pending.castle Recovered.castle
```

For a server backup, stop the process, take a checkpointed backup, and restart it. The destination must be a new file. To restore, run the service against the backup in a private directory. The backup includes project history, content, memberships and device credential hashes. A portable project export is suitable for recovering the contents of a single project.

```sh
native/target/release/castle-server --database "$HOME/castle-cloud/workspace.db" backup "$HOME/castle-cloud/backup.db"
native/target/release/castle-server --database "$HOME/castle-cloud/backup.db" serve --listen 127.0.0.1:8942
```

## Implementation

- `native/castle_project` upgrades a project to version 2 on opt-in. Entry identities, parent versions, the outbox and the last confirmed cursor live in the project database. Local content and pending operations share a transaction. Attachment chunks are retained while a queued change references them.
- `native/castle_sync` defines the protocol, credential handling and three-way merge. The server uses per-entry ancestry for reconciliation and a separate ordered cursor for catch-up. A repeated operation ID returns its original acknowledgement.
- `native/castle_server` owns the authenticated HTTP API, ordered revision history, object storage, project snapshots and the install-free browser client. Native clients transfer missing chunks by SHA-256 digest.
- Open native clients and visible browser tabs keep an authenticated change request pending for up to 25 seconds. A committed edit wakes clients watching that project. They fetch revisions after their last saved cursor, including any missed while offline. Older servers and interrupted notification connections fall back to periodic sync.
- The project owner applies incoming changes and refreshes the compiler and editor working directory. Background network transfers let local saves continue while the server is unreachable.
- `apps/web` continues to publish static read-only snapshots. The authenticated browser client ships with Castle Server.

The multi-replica integration tests create temporary projects, start a loopback service, exercise disconnected editing, retry uploads, recover conflicts, check authorization and restore a server backup.

```sh
cargo test --locked --manifest-path native/Cargo.toml -p castle-sync -p castle-project -p castle-server
```
