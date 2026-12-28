# Castle

Castle is a local-first Markdown workspace for macOS, iPad and iPhone. The GPUI app
opens portable `.castle` files. Notes, tasks, calendars, canvases, spreadsheets
and attachments work locally. Castle Server provides optional multi-device sync.

## Getting started

Install Xcode and rustup on macOS. Run these commands from the repository root.
Rustup selects the toolchain pinned in `rust-toolchain.toml`.

```sh
cargo xtask dev
cargo xtask dev -- --library /path/to/Journal.castle
```

By default, the development app opens `examples/Library.castle`. Use **Save a copy**
before experimenting if you want to keep the sample unchanged. Set a different
default in `CONFIGURATION.local.md` following the [configuration guide](CONFIGURATION.md).

| Command | Purpose |
| --- | --- |
| `cargo xtask build` | Build Castle without launching it |
| `cargo xtask install` | Build, sign and install the release in `/Applications/Castle.app` on macOS |
| `cargo xtask check` | Check formatting, lint, test the workspace and build the app |
| `cargo xtask test` | Run all Rust tests, including GPUI |
| `cargo xtask validate-library` | Check cached coordinates offline and validate the configured project |
| `cargo xtask package --make` | Sign the macOS app and create a zip in `target/castle-package/` |
| `cargo xtask build cli` | Build the `target/release/castle` command |
| `cargo xtask build server` | Build the optional sync server |

See the [app guide](crates/castle_app/README.md) for signing, simulators and
iPhone and iPad installation. The [architecture](ARCHITECTURE.md) and
[CLI guide](crates/README.md) describe the Rust workspace.
For all UI work, follow [Brick, Castle’s design standard](DESIGN.md).

### Signing local macOS installs

`cargo xtask install` selects your Apple Development certificate when exactly
one is valid. Keeping the same signing identity and bundle ID lets macOS
recognize Castle across updates. After switching from ad-hoc signing, you may
need to grant [Input Monitoring](crates/castle_app/README.md#steam-controller-on-macos)
once more.

If several certificates match, run `security find-identity -v -p codesigning`
and pass the one you want with `cargo xtask install --identity "<name or fingerprint>"`.
If none match, the installer warns and signs ad hoc. To request ad-hoc signing
explicitly, use `cargo xtask install --identity -`. The separate
`cargo xtask package` command still defaults to ad-hoc signing.

## Tasks

See [Scheduling and recovering tasks](docs/tasks.md) for Today, final deadlines, Calendar, repeats, reminders and draft recovery.

## Portable project files

A `.castle` file is Castle's only project format. It contains Markdown, canvases, settings, sheets, and original attachments in a local Turso database. In GPUI, choose **New project**, **Open project**, or **Save a copy**. Use **Add media** to embed an audio or video file and reference its returned path in Markdown. GPUI streams supported media from the open database.

On macOS, you can also double-click a project in Finder after installing the packaged app. On iPhone and iPad, **Open a copy from Files** imports an editable copy into Castle’s Documents folder. Use **Save a copy** to export it to another location in Files.

To delete a note, right-click it or use **Note actions** in the reader, then choose **Move to Trash**. To review deleted notes, tasks, events, and folders, open **Trash** in settings: click the Castle icon, or use the **Settings** tab on iPhone. **Restore** returns an item to its original location. If that path is already in use, move or rename the current item first.

Build the CLI with `cargo xtask build cli` and add `target/release` to your path. To convert a Markdown folder, use `castle project import` once. Each command below is an independent example.

```sh
castle project create Journal.castle
castle project import path/to/markdown-folder Atlas.castle
castle validate --library Atlas.castle
castle project copy Atlas.castle Backup.castle
castle project export Atlas.castle restored-library
```

Choose a new destination for each command. Import and export are data-transfer operations. Castle opens and edits `.castle` files only. A closed project or a successful **Save a copy** can be moved by itself. Use the application's copy action while editing. Castle allows one active owner per project and uses a private temporary directory for existing file-based editors. Search indexes and machine-local preferences can be rebuilt or recreated on another machine.

Open **Sync & devices → Pair device** on your computer, then [scan the QR code on your iPhone or iPad](docs/cloud-sync.md#pair-an-iphone-or-ipad-with-iroh). Castle syncs automatically over Iroh.

## License

Castle is available under the [MIT License](LICENSE).
