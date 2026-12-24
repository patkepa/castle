# Repository Guidelines

## Project structure

Castle is a Rust workspace. See [ARCHITECTURE.md](ARCHITECTURE.md) for crate dependencies.

- `crates/castle_app` contains GPUI views and platform integrations. `castle_runtime` manages live sessions.
- `castle_core` handles Markdown and validation, `castle_project` stores portable projects, and `castle_index` powers search.
- `castle_sync` defines the protocol. `castle_server` runs the headless service.
- After changing shared Rust types in `castle_contracts`, run `cargo xtask generate contracts` and commit the regenerated JSON schema.
- Import samples live in `examples/library/`, app assets in `crates/castle_app/assets/`, and icons in `resources/app-icons/`.

## Build and development

On macOS, install Xcode and rustup. Run commands from the workspace root with the toolchain pinned in `rust-toolchain.toml`.

- `cargo xtask dev` opens `examples/Library.castle` by default. Edits persist. Use `cargo xtask dev -- --library /path/to/Copy.castle` to experiment on a copy.
- `cargo xtask build` builds the app. `cargo xtask package` signs a macOS bundle. See the [app guide](crates/castle_app/README.md) for iOS targets.
- `cargo xtask check` checks formatting, runs Clippy with warnings as errors, tests the workspace, and builds the app.

## Coding style

Use four-space indentation and `snake_case` for Rust modules and functions. Run `cargo xtask format` to apply rustfmt.

## GPUI app

macOS and iPad share the desktop layout. Only iPhone uses the phone layout.

- Keep state and actions in feature files. Extract large renderers into submodules like `ui/library/view.rs`.
- Use `self.metrics()` for spacing and `self.policy()` for behavior. Extend `ui/form_factor.rs` for device differences.
- Reserve `self.on_phone()` for distinct screens or navigation. After roughly two such branches per renderer, extract a `phone` module like `ui/tasks/phone/`. Keep shell tabs in `ui/phone/`.
- Reserve `#[cfg(target_os = "ios")]` for platform APIs, never layout.
- Prefer GPUI Kit when adding or updating standard controls if behavior and accessibility fit. Apply Castle’s palette and spacing. Keep the existing Canvas interactions, Markdown reader, and source editor.

## Testing

Keep `#[test]` cases beside the code and integration tests in each crate’s `tests/` directory. Name tests for behavior, such as `recovers_unpublished_chunks_on_reopen`. Markdown fixtures live in `fixtures/markdown/`. CI sets no coverage threshold.

- `cargo xtask test` runs all workspace tests. `cargo xtask test native` skips the GPUI app.
- `cargo xtask check-gpui` tests and lints the app and runtime.

## Commits and pull requests

Use imperative commit subjects like `Remove reading time from note headers and link previews`. In pull requests, summarize behavior changes, list checks run, link relevant issues, and include screenshots for visible UI changes.
