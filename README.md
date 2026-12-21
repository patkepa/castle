# Castle

A local-first Markdown knowledge system with three application targets:

- `apps/web`: a read-only Astro site generated from an immutable Castle snapshot.
- `apps/viewer`: the React browser viewer used by GitHub Pages.
- `native/castle_app`: the GPUI application for local authoring on macOS and iOS.

The deployed Astro site is static HTML, CSS, JavaScript, and assets; Rust is only
needed while producing its build input. Generated application DTOs and their
runtime validators are shared through `@castle/contracts`; runtime-neutral
Markdown and route semantics are shared through `@castle/content`.

Browser application code, tests, configuration, and application-specific scripts are
colocated under `apps/viewer` and `apps/web`. Shared packages own their tests
and generators, while the repository root only orchestrates the workspaces.

[Explore the live demo](https://patkepa.github.io/castle/)

## Getting started

Castle requires Node.js, npm, and Rust 1.90 or newer.

```sh
npm install
cargo xtask dev
```

`cargo xtask dev` generates a web snapshot and starts Astro. Use
`cargo xtask dev viewer` for the React viewer.

Start the native app with `cargo xtask dev desktop` or pass a project path with `dev gpui`.

```sh
cargo xtask dev gpui -- --library /path/to/Journal.castle
cargo xtask build gpui
cargo xtask check-gpui
cargo xtask package-gpui
```

See the [native app README](native/castle_app/README.md)
for macOS build requirements.

Production builds follow the same two-stage pipeline:

```sh
cargo xtask generate content web
cargo xtask build web
```

The first command writes an ignored, deny-by-default public snapshot under
`apps/web/public`. Its catalog omits desktop-only metadata and it includes only
referenced raster image assets with approved extensions. Astro consumes that
snapshot and writes the deployable site to `apps/web/dist`.
The GitHub Pages demo uses `cargo xtask build viewer` and publishes
`apps/viewer/dist` from the example library.

Run `cargo xtask --help` to see all repository tasks. Application-specific npm
commands remain in their owning workspace. The root `build:cloudflare` npm hook
is intentionally Node-first so it can bootstrap Rust in the build environment.
Use `cargo xtask clean` to remove generated application output, caches, and the
Rust target directory.

See [ARCHITECTURE.md](ARCHITECTURE.md) for package boundaries.

## License

Castle is available under the MIT License. See `LICENSE`.

## Portable project files

A `.castle` file is Castle's only project format. It contains Markdown, canvases, settings, sheets, and original attachments in a local Turso database. In GPUI, choose **New project**, **Open project**, or **Save a copy**. Use **Add media** to embed an audio or video file and reference its returned path in Markdown. GPUI streams supported media from the open database.

On macOS, you can also double-click a project in Finder after installing the packaged app. On iPhone and iPad, **Open a copy from Files** imports an editable copy into Castle’s Documents folder. Use **Save a copy** to export it to another location in Files.

To delete a note, right-click it or use **Note actions** in the reader, then choose **Move to Trash**. To review deleted notes, tasks, events, and folders, open **Trash** in the sidebar or under **Settings** on iPhone. **Restore** returns an item to its original location. If that path is already in use, move or rename the current item first.

Convert an existing Markdown folder once with the CLI, then open the resulting project file in Castle:

```sh
castle project create Journal.castle
castle project import path/to/markdown-folder Atlas.castle
castle validate --library Atlas.castle
castle project copy Atlas.castle Backup.castle
castle project export Atlas.castle restored-library
```

Choose a new destination for each command. Import and export are data-transfer operations; Castle opens and edits `.castle` files only. A closed project or a successful **Save a copy** can be moved by itself. Use the application's copy action while editing. Castle allows one active owner per project and uses a private temporary directory for existing file-based editors. Search indexes and machine-local preferences can be rebuilt or recreated on another machine.

For private multi-device projects, see [Host a Castle workspace](docs/cloud-sync.md).
