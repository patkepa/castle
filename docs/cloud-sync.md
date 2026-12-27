# Host a Castle workspace

Castle Server hosts private projects for Castle on macOS, iPhone and iPad. Each device keeps a portable local project. The service operator can read project contents.

For a new personal setup, [pair with Iroh](#pair-an-iphone-or-ipad-with-iroh). If you already run Tailscale, [use a private HTTPS address](#use-tailscale-serve). Both options use the same Castle accounts, permissions, device list and offline recovery.

## Upgrade from the browser client

Before replacing a server that still serves the browser client, save any open drafts. Check **each browser profile and installed app** that was used to edit a project. Pending edits live on that device and a server backup cannot capture them.

1. Open each project in the old client. Choose **Project settings → Sync now** and verify that the changes reach another device.
2. If changes remain pending, choose **Export local changes** and keep `castle-local-changes.json` in a private location. Keep a separate export for each project and browser profile.
3. In Castle, choose **Switch Library → Import recovery archive**, select the JSON export and give the recovered project a new filename. The CLI equivalent is `castle project import-recovery castle-local-changes.json Recovered.castle`.
4. Check the recovered notes and tasks before removing browser data. Copy any edits you need back to the shared project. The importer takes the latest pending text for each item. It skips cached server content and attachments. Use **Review conflicts** on the shared project for conflicts already recorded by the server.

Back up the server database before upgrading. The new server serves only the synchronization and authenticated project export APIs. Browser sessions and installed browser apps can no longer sync. Connect the GPUI app with a new ticket and revoke old browser devices in **Manage devices**.

## Pair an iPhone or iPad with Iroh

### Host from the desktop app

1. Open a local project on your computer. Choose **Cloud projects → Host this project and pair**. Check the project name above the button. Castle starts the server, signs this computer into its own hosted account, enables sync for that project and displays a QR code. There is no separate install, terminal command or ticket to copy.
2. Scan with Camera on your iPhone or iPad. Open Castle, compare the Iroh server ID on both screens and tap **Request pairing**.
3. If both screens show the same six digits, choose **Codes match · Approve** on the computer. Open the project on your new device. Allow the initial upload and download to finish. For another device choose **Pair a device** to get a fresh code.

Without an open project, use **Start hosting and pair**. You can enable sync later for each local project. If the current project already syncs with a different server, its connection stays unchanged. Pairing from an existing server session grants access to that account. Choose **Connect to another server** to switch to the desktop host controls.

Keep Castle running and the computer awake for remote access. Hosting resumes on the next Castle launch. **Stop hosting** stops the server and disables automatic startup while keeping the database, identity and device list. **Resume hosting** brings an existing hosted project back online. Cancelling a QR request leaves hosting enabled. To remove an individual device, use **Manage devices**.

The desktop server uses Iroh and an in-process connection. It opens no HTTP port or administrative socket. Its data is separate from any command-line server. The packaged Mac app stores it in `~/Library/Application Support/Castle/Server`. Development builds on Mac use the adjacent `Development Server` folder. An explicit desktop data root uses its `server` subfolder. Quit Castle before backing up the whole folder, including the database, journal and private identity. Keep the backup private. Restore it as a unit with Castle closed. A second Castle instance cannot host the same directory.

### Work together

Update Castle on both devices and on the host. Open the same synced project on each device. Changes save locally and transfer automatically while the host is reachable. On larger screens the top bar shows the other device’s name or a count of active devices. Open **Cloud projects** to see their names and what they have open.

- Open the same project canvas on both devices. Move the pointer or draw with Apple Pencil. The other screen shows a labeled pointer and the stroke as it forms. Each device keeps its own pan and zoom. A standalone canvas opened from outside the project stays private.
- Open the same note to see the other device’s caret. Text follows after a short pause or during continuous typing. Castle can combine changes to different parts of a paragraph. If edits overlap, the editor or **Review conflicts** lets you choose what to keep.
- You can keep editing offline. On reconnect, Castle sends pending changes and catches up on missed revisions. Live pointers and stroke previews require a connection. Older hosts still exchange saved revisions.

Other project members can see your device name and active project location, including the note or canvas you have open. This also applies to viewers. Only writers can send ink previews. The host keeps these updates in memory. They expire after ten seconds without a heartbeat and stay out of project files, backups and change history.

### Pairing and account access

The QR holds a server address and a random, five-minute request ID. Opening a link displays a review first. Only the first scanner to request pairing can reserve it. Only the original signed-in device can approve that reservation. If the code differs, cancel it and start again. A new code supersedes the old one. The new device generates its own credential, which Castle saves to Keychain on Apple devices after approval.

**Pairing grants full account access**, including the ability to pair more devices. Use a project invitation for someone else. If approval was interrupted or a device is lost, check **Manage devices** and revoke the unwanted entry. Revocation stops future access and leaves downloaded files on that device.

### Run a separate server instead

Use this option for an always-on machine that should keep syncing when the desktop app quits. If you already have a command-line workspace, use its existing database and account.

Update Castle on the computer and mobile devices together with Castle Server. Run the server on a computer that can stay awake and online. Build from the repository root and keep the database on durable local storage.

```sh
cargo xtask build server
mkdir -p "$HOME/castle-cloud"
chmod 700 "$HOME/castle-cloud"
target/release/castle-server --database "$HOME/castle-cloud/workspace.db" serve --iroh
```

Leave this running. On Unix, open another terminal in the same repository and issue a single-use ticket for your account. On a host without the Unix administration socket, issue the ticket before starting the server.

```sh
target/release/castle-server --database "$HOME/castle-cloud/workspace.db" login-ticket alice
```

1. On the computer, choose **Cloud projects → Use local CLI server**. Enter the ticket and choose **Connect**. The app uses `http://127.0.0.1:8941` locally. On subsequent connections leave the ticket blank.
2. Open the project you want to share with your devices and choose **Enable sync for this project** if needed. Let the first upload finish.
3. Choose **Pair a device**. Scan the QR code with Camera on the phone or iPad and open Castle. Compare the full Iroh server ID on both screens, then tap **Request pairing**.
4. Only if the six digits match on both screens, choose **Codes match · Approve** on the computer. Keep both apps open until the project list appears. Open the project on the new device. Generate a fresh QR code for each additional device.

### What keeps sync working away from home

- The QR identifies the server by its persistent public key. Iroh uses authenticated QUIC, with a relay path available while trying to establish a direct route. A relay forwards encrypted traffic. Castle Server still sees the project. No Tailscale app, public HTTP listener or router port forwarding is required.
- The server publishes its relay information via n0 address lookup. The mobile app resolves the ID and does not publish its own lookup record. Discovery and relay operators can observe routing metadata. Someone who knows the server ID can attempt a connection. Castle restricts unpaired peers to claiming or cancelling a pairing. Administrative commands and HTTP exports stay off Iroh.
- Keep the server running under a process supervisor for unattended use. A sleeping host cannot accept sync. iOS can [suspend the app in the background](https://developer.apple.com/documentation/uikit/preparing-your-ui-to-run-in-the-background). Castle saves edits locally, retries failed transfers and requests a fresh sync on foregrounding or a usable network change. It can resume from the last acknowledged revision even if the old connection is gone. **Retry sync** is available after a transfer error.
- A fresh connection by server ID depends on discovery and a reachable relay. The [public Iroh relays](https://docs.iroh.computer/add-a-relay) are rate limited and intended for development. For regular use, provision managed or self-hosted relays. Supply a comma-separated list such as `--iroh-relays https://relay1.example.org,https://relay2.example.org` after `serve --iroh`. To set home relays on clients as well, set `CASTLE_IROH_RELAYS` to that list **when building** the app and server. The server flag overrides its build default. This changes relay selection and still uses n0 discovery.
- **Back up the identity separately.** The server creates `workspace.db.iroh-key` beside the database. Keep it private (mode 600 on Unix). The database backup command excludes it. Restore the key alongside the restored database under the matching name, for example `backup.db.iroh-key`. Run only one server with that identity. Losing the key changes the server ID and requires fresh pairing.
- Existing projects retain their saved endpoint. For a computer already using an HTTPS address, pairing from that session shares the HTTPS address. To issue an Iroh QR from that host, choose **Connect to another server → Use local CLI server** and sign in locally to the same database and account. Before opening a new replica on mobile, sync or export pending edits from the old one. Castle keeps replicas and credentials separate by endpoint.

### Check the handoff on real devices

Start with a test project. After the first download, turn off Wi-Fi on a cellular phone or move a Wi-Fi-only iPad to a hotspot. Edit on mobile, then edit a different note on the computer. Confirm both changes arrive and the status returns to **Synced**. Repeat once with the phone offline during the edit and Castle backgrounded before reconnecting. Reopen Castle, check that the edit arrives once, then restart the server with the same database and key. No new QR should be needed. Finally revoke the test device and confirm subsequent sync requests require sign-in.

## Use Tailscale Serve

For an existing tailnet, run the same server command without `--iroh`. Connect the computer and mobile devices to the same tailnet and restrict access to the intended devices. Check existing Serve settings before dedicating a free HTTPS port to Castle.

```sh
tailscale serve status
tailscale serve --bg --https=8443 http://127.0.0.1:8941
```

Use [Tailscale Serve](https://tailscale.com/docs/features/tailscale-serve) for tailnet-only access. Avoid public Funnel. In **Cloud projects**, choose **Find Tailscale server on this computer** or enter the full HTTPS origin, then use a local ticket to sign in and follow the same QR steps. Discovery reads the local Serve configuration and accepts a dedicated private HTTPS route to the default loopback listener. On iOS, enable [VPN On Demand](https://tailscale.com/docs/features/client/ios-vpn-on-demand) for Wi-Fi and cellular if you want automatic reconnects.

## Use another HTTPS proxy

Start Castle Server with `serve` and forward HTTPS to `127.0.0.1:8941`. For example, with Caddy, replace the example hostname with a domain pointed at your server.

```caddyfile
castle.example.org {
    reverse_proxy 127.0.0.1:8941
}
```

Run the server under your usual process supervisor. Keep the data directory on durable local storage and restrict operating-system access to the service account. Use the same URL on each device. For QR pairing use a dedicated HTTPS origin without a path prefix. A LAN-only hostname will stop working off that LAN.

## Connect with a ticket over HTTP on loopback or HTTPS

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

**Update the sync server before editing canvases across devices.** Older
servers can combine individual coordinates from different edits or ask you
to choose a whole board. Updated servers merge independent cards, edges and
strokes by ID, including ink on cards. Incompatible edits to the same card,
conflicting stacking order or an edge pointing to a removed card require
review. Receiving a shared edit resets older undo steps so undoing pending
work cannot restore an obsolete copy over someone else's changes.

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

The Iroh test pairs over direct loopback QUIC, restarts the server with the same key and only a local test relay, verifies automatic two-way edits and transient presence, sends a duplicate edit and verifies revocation. The multi-replica integration tests create temporary projects, start a loopback service, exercise disconnected editing, retry uploads, recover conflicts, check authorization and restore a server backup.

```sh
cargo test --locked -p castle-sync -p castle-project -p castle-server
```
