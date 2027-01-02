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

### Concurrent agents

When agents share a Mac or Linux host, use `./scripts/agent_cargo.py` for
builds, checks, tests and lints from each worktree root. This lets two
checkouts build at a time. Keep each worktree's default `target/` and profile
settings. A new target per task repeats the dependency build, and a shared
one can run stale code.

- Start with `./scripts/agent_cargo.py check --locked -p <package> --tests` or a focused `./scripts/agent_cargo.py test --locked -p <package> <filter>`.
- For note saving and task quick entry, run `./scripts/agent_cargo.py test --locked -p castle-app-model` without building GPUI.
- Use `cargo xtask doctor` to inspect queued agents and build sizes. Add `--all` to scan linked worktrees.
- Run the relevant final check once, e.g. `./scripts/agent_cargo.py xtask check-gpui` or `./scripts/agent_cargo.py xtask check`. The latter covers the app, runtime and portable crates.
- Keep using `cargo xtask format` and `cargo xtask dev` directly. Avoid cleaning another agent's outputs. See [parallel builds](README.md#parallel-builds) for cache reuse and disk usage.

## Coding style

Use four-space indentation and `snake_case` for Rust modules and functions. Run `cargo xtask format` to apply rustfmt.

## GPUI app

Read [DESIGN.md](DESIGN.md) before any UI work. Brick is the only design
standard for every screen, component and state. If an existing view, plan or
toolkit default conflicts with it, follow DESIGN.md. Record new patterns there
and implement them in the shared helpers. Link to it from feature docs.

- Keep state and actions in feature files. Extract large renderers into submodules like `ui/library/view.rs`.
- Use `self.metrics()` for spacing and `self.policy()` for behavior. Extend `ui/form_factor.rs` for device differences.
- Reserve `self.on_phone()` for distinct screens or navigation. After roughly two such branches per renderer, extract a `phone` module like `ui/tasks/phone/`. Keep shell tabs in `ui/phone/`.
- Reserve `#[cfg(target_os = "ios")]` for platform APIs, never layout.
- Reuse `theme.rs`, `ui/brick.rs` and `ui/controls.rs`. Prefer GPUI Kit for standard controls when behavior and accessibility fit, with Brick styling in the shared helpers. Keep the existing Canvas interactions, Markdown reader, and source editor.

## Testing

Keep `#[test]` cases beside the code and integration tests in each crate’s `tests/` directory. Name tests for behavior, such as `recovers_unpublished_chunks_on_reopen`. Markdown fixtures live in `fixtures/markdown/`. CI sets no coverage threshold.

- `cargo xtask test` runs all workspace tests. `cargo xtask test native` skips the GPUI app.
- `cargo xtask check-gpui` tests and lints the app, app model and runtime.

## Commits and pull requests

Use imperative commit subjects like `Remove reading time from note headers and link previews`. In pull requests, summarize behavior changes, list checks run and link relevant issues. For visible UI changes, complete the [Brick review](DESIGN.md#before-merging) and include screenshots.
