# Repository Guidelines

## Project structure

- The repository root is a Rust workspace. Run commands here with the Rust toolchain pinned in `rust-toolchain.toml`.
- `crates/castle_app` contains the GPUI app. `castle_runtime` owns live sessions, `castle_core` owns Markdown and validation, and `castle_project` owns portable storage.
- `crates/castle_sync` defines the sync protocol. `crates/castle_server` runs the headless service.
- `crates/castle_contracts` owns shared Rust types and their JSON schema. Regenerate the schema with `cargo xtask generate contracts` after changing Rust contract definitions.
- `examples/Library.castle` is the development project. `examples/library/` contains sample import sources. Icons live in `resources/app-icons/`. See `ARCHITECTURE.md` for dependencies.

## Build and development

- `cargo xtask dev` launches GPUI. Use `cargo xtask dev -- --library /path/to/Project.castle` to open a specific project.
- `cargo xtask build` builds Castle. `cargo xtask package` signs a macOS application bundle. See `crates/castle_app/README.md` for iOS targets and platform requirements.
- `cargo xtask check` checks formatting, runs Clippy and the workspace tests, and builds the app.

## Coding style and tests

Use rustfmt and `snake_case` for Rust modules and functions. `cargo xtask format` formats the workspace.

Use `#[test]` and name tests for the behavior they verify. Use `cargo xtask test native` to test without compiling GPUI or `cargo xtask check-gpui` for GPUI and runtime tests and lints.

## GPUI app

`crates/castle_app` builds one binary for macOS, iPad, and iPhone. iPad uses the desktop layout, and only the iPhone uses the phone layout.

- Shared views take their spacing from `self.metrics()` and their behavior from `self.policy()`, both defined in `ui/form_factor.rs`. Add a field there rather than branching on the device.
- Use `self.on_phone()` only where the phone draws a different screen or navigates differently. When a shared renderer needs more than about two such branches, move the phone screen into a `phone` module beside it, such as `ui/tasks/phone/`, or `ui/phone/` for the shell and its tabs.
- Feature files hold state and actions. Put large renderers in submodules, such as `ui/library/view.rs`.
- Use `#[cfg(target_os = "ios")]` only for platform APIs such as touch, haptics, and startup, never to choose a layout.

In `crates/castle_app`, prefer GPUI Kit components for new standard controls, including buttons, checkboxes, selects, menus, and dialogs, when they support the required behavior and accessibility. Style them with Castle’s palette and spacing.

When changing an existing control as part of feature work, use the Kit equivalent if it fits. Keep the existing implementations for Canvas interactions, the Markdown reader, and source editing.

## Commits and pull requests

Use imperative commit subjects such as “Render HTTPS SVG images in GPUI.” In pull requests, summarize the behavior change, list the checks you ran, link related issues when available, and include screenshots for visible UI changes.
