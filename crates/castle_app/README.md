# Castle GPUI app

Castle uses the same Rust app on macOS, iPad and iPhone. The Mac and iPad
share a layout with a top bar for switching apps and a sidebar for each app. iPhone uses a tab bar and separate navigation histories.

Browse notes and folders in **Library** (**Documents** on iPhone). Open
**Tasks** (**Todo** on iPhone), **People**, or **Calendar** for their records.
The former Shortcuts collection is ignored. Its files remain in existing
projects and can be retrieved with `castle project export`.

## Castle chat

Open Castle chat in the top bar or **Agents Chat** on iPhone. You can
retrieve local excerpts and follow note citations without an account.

Open **AI settings** to choose how the built-in Rig agent connects.

- **Continue with ChatGPT** opens the browser for sign-in. Eligible requests
  use your ChatGPT plan or credits. Use **Manage usage** to review limits.
- **OpenAI API key** uses your OpenAI API billing account.
- **Anthropic API key** connects to Claude through the Anthropic API. A Claude
  subscription alone does not provide API access.

For either API, paste the key and choose **Save key**. API charges can
include web searches. Castle keeps credentials in Apple Keychain.
**Use local retrieval** switches back to offline search. You can sign
out of ChatGPT or forget an API key independently.

Each question starts fresh. Add notes with `@`, enable **Library search**
for read-only lookups, or enable **Web search** for public sources.
Review the scope and choose **Send question**. If both switches are on,
details from your library could appear in web queries. The switches reset
after sending. See [agent and data access](../../docs/gpui-agent-panel.md).

## Canvas

Double-click empty space and start typing, or right-click to place a card.
Press **F** to place a note or file, then search by title or path. Use the
arrow keys to highlight a result and **Return** to add it. **Esc** cancels
placement or reverts an unapplied inspector edit.

- **⌘F** finds cards on the current board. **Return** or **↓** moves to the
  next match, **↑** to the previous one.
- **Shift+1** fits the board. **Shift+2** fits the selection.
- Arrow keys move selected cards by one board unit. Hold **Shift** to move
  ten units. Dragging a group moves cards fully inside its frame when the
  drag begins. Resizing the frame leaves its contents in place.

Try the standalone [Field visits board](../../examples/canvas/field_visits.canvas)
with **Open .canvas**. It contains three sample locations and a tally.

Use **+** or press **A** to search for an element and add it at the center
of the view. To connect it to another card, drag a connector into empty
space and choose **Add element**. Right-clicking empty space also lets
you place an element there.

- **Map** starts with no locations. Use **Drop pin** and click the map,
  or choose **Coordinates** to enter a label, latitude and longitude.
  Drag a marker to move it. **Pins** lets you focus, edit or remove a
  location. **⌘F** searches pin labels. The active map requests background
  tiles as needed. Pins and coordinates remain available offline.
  **Exporting the board includes exact coordinates.**
- **Field tally** uses the bundled declarative widget example. **Add**
  and **Subtract** change its count. A duplicate keeps an independent count.

Choose **Interact** or double-click to use a widget. Drag its header to move
the card. **Done** returns to the board. **Esc** first cancels any in-progress
action. Change the caption through **Card properties**. Panning and zooming
a map leave the document and its undo history unchanged.

On desktop, press **L** to place a web link. Double-click a link card or
choose **Browse in Canvas** in its inspector to interact with the page.
Up to four cards can browse independently. Use the header to move a card
and the arrows to navigate. **Close** returns to the saved preview.
Navigation is temporary. To change the saved link, edit its URL in the
inspector and click **Apply**. Changing the link or leaving the board ends
the session. **Open link** still opens the saved URL externally.

The browser uses Wry with the system WebView. The desktop backends target
macOS WebKit, Windows WebView2, and Linux X11 with GTK 3 and WebKitGTK 4.1.
The iOS app keeps opening web links externally.

Switching boards saves changes to a library canvas and remembers the view
for this library session. Export or discard changes to a standalone
`.canvas` file before leaving it.

## Develop on macOS

Install Xcode and rustup. In the repository root, rustup selects the version
in `rust-toolchain.toml`. The app uses the workspace toolchain for desktop,
packaging and iOS builds.

```sh
cargo xtask dev
cargo xtask dev -- --library /absolute/path/to/Journal.castle
cargo xtask build
cargo xtask check-gpui
```

`cargo xtask dev` opens `examples/Library.castle` by default. Editing a note
saves changes to that project. Use `-- --library` with a copy to experiment.

The app reads and writes through a background library session. Open an
existing project from **Switch library** in settings (the Castle icon), create an empty one, or use the
[CLI](../README.md) to import a Markdown folder.

## Package for macOS

The package command creates and verifies an ad-hoc-signed app bundle.

```sh
cargo xtask package
# Also create target/castle-package/Castle-macOS.zip:
cargo xtask package --make
```

Pass `--identity "Developer ID Application: …"` to sign with a distribution
identity. The default `-` identity is appropriate for local smoke testing.

On first launch the bundled app opens the library chooser. On later launches
it reopens the most recently used library if it is available. Double-clicking
a `.castle` file in Finder opens that project through the same library switcher.
Rebuild the app bundle with `cargo xtask package` to update its file associations.
The bundle stores its desktop state and caches under `~/Library/Application Support/Castle/castle_data`.
Use `--cache` or the absolute `CASTLE_DESKTOP_DATA_ROOT` environment variable
to select a different data directory.

GPUI Kit enables runtime Metal shaders for macOS builds. The package command
continues to accept `--runtime-shaders` for existing build scripts.

## iPhone and iPad devices

On a Mac with Xcode, its Metal Toolchain component, XcodeGen, and an Apple
Developer team configured in Xcode, connect and unlock a device with Developer
Mode enabled. Run the following commands from the repository root.

```sh
rustup target add aarch64-apple-ios
cargo xtask ios mobile flash  # iPhone
cargo xtask ios tablet flash  # iPad
```

The command builds, signs, installs, and launches Castle. It prefers a USB
device and accepts `--device NAME_OR_UDID` if several devices match. Use
`--team TEAM_ID` when Xcode has multiple Apple Developer teams configured.
The iPhone and iPad builds use separate bundle IDs.
It installs an optimized build, since an unoptimized one stutters while
scrolling and animating. Pass `--debug` for a faster compile when frame rate
does not matter.

On iPhone, the bottom tabs open Todo, Calendar, Documents, People, and
Agents Chat.
The chat tab opens note citations in Documents.

In **Switch Library**, **Open a copy from Files** imports a project into
Castle’s Documents folder. New and recovered projects also live there.
Reopen a local project from recents to keep editing the same copy. **Save a copy**
and **Export pending edits** let you choose a destination in Files.

### Developing phone screens

Desktop and iPad share the shell in `src/ui/top_bar.rs` and `src/ui/sidebar.rs`.
Each app supplies its sidebar's contents from its own `sidebar` module. The iPhone shell in `src/ui/phone/`
owns the bottom tabs, their route histories, and document navigation. Each
route maps explicitly to a phone tab in `phone/navigation.rs`.

Change the Todo screen in `src/ui/tasks/phone.rs`, the Calendar screen in
`src/ui/calendar/phone.rs`, and the People contact book and graph in
`src/ui/people/phone.rs`. Each composes its own layout and calls the shared
feature's state and edit commands. For example, a phone agenda can replace the
day grid there while continuing to use the calendar event editor and save path.
The phone chat destination and desktop chat overlay share the conversation
and composer.

## iPhone and iPad simulators

Build the GPUI app on Apple silicon with Xcode, the Metal
Toolchain component, an iOS 26+ simulator runtime, and the pinned Rust toolchain.

```sh
rustup target add aarch64-apple-ios-sim
bash crates/castle_app/platform/ios/package-simulator.sh mobile
xcrun simctl install "$IPHONE_SIMULATOR_UDID" target/castle-iphone-simulator/Castle.app
xcrun simctl launch "$IPHONE_SIMULATOR_UDID" app.castle.iphone
```

Use the UDID of a booted iPhone from `xcrun simctl list devices booted`.
For iPad, pass `tablet` to the packager, install `castle-ipad-simulator/Castle.app`
on a booted iPad, and launch `app.castle.ipad`.

The app copies `examples/Library.castle` into its sandbox on first launch. Reinstalling
over an existing installation preserves edits to that copy. Mobile builds use lexical search.

## Editing notes

Markdown notes open in place on Mac, iPhone and iPad. Click or tap the text to
edit it. A new note opens with the cursor in the body. Castle saves automatically.
Use ⌘S to save immediately. Built-in help and MDX files open in the reader.

See the [device checks](../../docs/superpowers/specs/2026-12-22-unified-note-editor-design.md#device-checks)
for keyboard, selection and VoiceOver scenarios.
