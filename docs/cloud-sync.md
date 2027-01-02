# Sync & devices

Castle saves edits on the device you’re using. Once you pair devices, changes move automatically over Iroh. Keep Castle open on the host computer and keep it awake while you work together. You can keep editing offline. Castle catches up when the host is reachable again.

The host and all devices must support `castle/sync/2` over Iroh. Castle opens only format 5 projects and recovery archives.

## Pair an iPhone or iPad with Iroh

1. Open the project you want on your computer. Choose **Sync & devices → Pair device**. The first time, Castle starts hosting that project. If you already host other projects, enable **Sync local project** for this one first.
2. Open **Sync & devices** in Castle on your iPhone or iPad. On iPhone, find it in **Settings**. On iPad, tap the project name in the top bar.
3. Tap [**Scan QR code**](../DESIGN.md#touch-navigation), allow camera access and point the camera at the code on your computer. Compare the Iroh ID on both screens and tap **Continue** if it matches.
4. Check that the six digits match. Choose **Codes match, approve** on the computer. Castle automatically opens the same project on the new device. Your previous project stays on that device.

If you prefer to keep camera access off for Castle, scan the code with the Camera app and open the link in Castle.

Keep both apps open for the first transfer. If the device is already paired, you can scan a fresh code to open the project without pairing again. If you have unsaved edits, finish saving them before switching.

Pairing connects your devices to the account. Each project has its own files. To switch later, go to **Sync & devices** and choose **Open** next to a synced project. If two projects have the same name, match the short ID beside the name on both screens. Castle remembers the display name in **Recent projects** so you can find your copy offline.

If Castle reports an older project version after an update, choose **Open** in **Sync & devices**. Castle upgrades a downloaded format 2 or 4 copy beside the original and keeps its pending edits, conflicts and offline attachments. The upgrade needs space for a second copy. For a standalone file, use the [project migration instructions](../README.md#migrate-an-older-project).

When a new device pairs without a specific project, Castle opens the only available project or lets you choose if there are several. An already paired device only switches when the code identifies a project.

Each QR code expires after five minutes. Cancel if the digits differ or you don’t recognize the request. Canceling a code leaves hosting enabled. **Pair only your own devices.** Pairing grants access to the whole account, including the ability to add more devices and control Agents on the hosting Mac. To share one project with another account on the same host, use **More options → Members** and send an editor or viewer invitation privately.

## See who’s connected

On Mac or iPad, select the project name or icon in the top bar. The **Sync & devices** row shows the sync status or who’s here. Select it to see the device list. On iPhone, open **Settings → Sync & devices**. The list refreshes while it’s open.

- **This device** identifies the screen you’re using. Select it to change the name others see next to your cursor. The device type stays visible.
- **Online** means the device contacted the host within the last 15 seconds. **Offline** means it’s still paired and has gone quiet. If Castle can’t reach the host, other devices’ status is **Unknown**.
- A device working in the same project can show its current note, canvas or section. Other active project members appear separately. You can see their display names without managing their devices.
- Select a lost or unused device and confirm **Remove device** to revoke access. **Unpair this device** removes the one you’re using. Downloaded files remain on it.

Open the same canvas on two devices to see labeled pointers and strokes as they form. Each device keeps its own pan and zoom. In a shared note you can see the other device’s caret. Text follows after a short pause or during continuous typing. Use **Review conflicts** if edits overlap.

Project members, including viewers, can see the display name, device type and active project location. Only writers can send ink previews. The host keeps these updates in memory. They expire after ten seconds without a heartbeat and stay out of project files, backups and history.

## Share Agents with iPad or iPhone

Paired devices automatically get [Remote Agents](remote-agents.md) on the
hosting Mac, including the ability to approve requests. Existing pairings
work too. Open **Agents** on iPad or **More → Agents** on iPhone. Keep the
Mac awake and the window open. To restrict access without unpairing, choose
the device in **Sync & devices** on the Mac and select **View**, **Control**
or **Off** under **Remote Agents**. The standalone host only supports sync.

## Keeping your work

Use **More options** for history, project sharing, offline attachments, pending edits and host controls. Text downloads immediately. To cache a large attachment before disconnecting, choose **Offline attachments** and **Keep offline**. **Stop hosting** retains the database and pairings and disables automatic startup. **Resume sync** brings the host back online.

### Recover pending edits

Choose **Export pending edits** to save the queued changes and their binary chunks. Choose **Switch Library → Import recovery archive**, select the exported `.castle` file and choose a new project filename. The new project contains the latest surviving version of each pending item. Unchanged items and pending deletions are omitted. The original, queue and archive stay intact. Review the recovered items before copying them into the shared project.

The equivalent commands use fresh destination files.

```sh
castle project recover Journal.castle Pending.castle
castle project import-recovery Pending.castle Recovered.castle
```

### Back up a desktop host

Quit Castle and copy the entire private host folder, including its database, journal and Iroh identity. Restore it as a unit with Castle closed. The packaged Mac app uses `~/Library/Application Support/Castle/Server`. Development builds use the adjacent `Development Server` folder. An explicit data root uses its `server` subfolder.

## Standalone Iroh host

The desktop app already includes hosting. For a separate, always-on host, start the service from a private terminal.

```sh
cargo build --release --locked -p castle-server
mkdir -p "$HOME/castle-cloud"
chmod 700 "$HOME/castle-cloud"
target/release/castle-server --database "$HOME/castle-cloud/workspace.db" serve --pair alice
```

Scan the QR code, verify the host ID and enter the six digits from your device in the terminal. Press Return with no digits to cancel. For subsequent launches, use `serve` without `--pair`. Additional devices can pair through Castle. The standalone host has its own database and identity.

Iroh uses authenticated QUIC and can relay encrypted traffic while establishing a direct route. The host can read the project. Discovery and relay operators can observe routing metadata. The host publishes its relay information via n0 address lookup. The default public relays are intended for development. To configure dedicated relays, pass `--iroh-relays https://relay1.example.org,https://relay2.example.org` after `serve`, or set `CASTLE_IROH_RELAYS` when building the app and server.

Stop the standalone host before backing up or exporting. Keep the files private and choose new destinations. A backup includes history, memberships and device credential hashes. A project export includes the current files and attachment bytes.

```sh
target/release/castle-server --database "$HOME/castle-cloud/workspace.db" backup "$HOME/castle-cloud/backup.db"
target/release/castle-server --database "$HOME/castle-cloud/workspace.db" export PROJECT_ID Journal.castle
```

**Back up the identity separately.** The backup command excludes `workspace.db.iroh-key`. Restore it beside the restored database under the matching name, for example `backup.db.iroh-key`, with mode 600 on Unix. Run only one host with that identity. Losing the key changes the host ID and requires fresh pairing.
