# Repository Guidelines

## Project structure

- `apps/desktop/` contains the Electron app, with the React renderer in `src/` and the Electron process code in `electron/`. `apps/web/` contains the read-only Astro site.
- `native/` is the Rust workspace. `castle_core` owns Markdown parsing and validation, `castle_runtime` manages live library sessions, and `castle_desktop` contains the GPUI app.
- `packages/contracts/` contains shared DTOs and validators. Regenerate them with `cargo xtask generate contracts` after changing their Rust definitions. `packages/content/` owns shared Markdown and routing utilities.
- `examples/library/` contains sample Markdown, Canvas files, and media. Shared app icons live in `resources/app-icons/`. See `ARCHITECTURE.md` for dependency boundaries.

## Build and development

Run commands from the repository root. Install dependencies with `npm ci`. Use the Rust toolchain pinned in `rust-toolchain.toml`. See `native/castle_desktop/README.md` for GPUI toolchain and macOS requirements.

- `cargo xtask dev` generates the web snapshot and starts Astro. Use `cargo xtask dev desktop` for Electron or `cargo xtask dev gpui -- --library /path/to/library` for GPUI.
- `cargo xtask build web` builds the static site. `cargo xtask build viewer` builds the browser viewer used by GitHub Pages.
- `cargo xtask check` checks Rust formatting, runs ESLint and Clippy, runs the standard tests, builds the viewer and web targets, and checks TypeScript.

## Coding style and tests

Use rustfmt and `snake_case` for Rust modules and functions. Use two spaces in TypeScript and JavaScript, and follow nearby filenames. `cargo xtask format` formats Rust.

Use `#[test]` for Rust tests and `test/*.test.js` with Node’s test runner in npm workspaces. Name tests for the behavior they verify. Run `cargo xtask test native` or `cargo xtask test javascript` for focused checks. Run `cargo xtask check-gpui` for GPUI and runtime tests plus desktop Clippy.

## GPUI desktop

In `native/castle_desktop`, prefer GPUI Kit components for new standard controls, including buttons, checkboxes, selects, menus, and dialogs, when they support the required behavior and accessibility. Style them with Castle’s palette and spacing.

When changing an existing control as part of feature work, use the Kit equivalent if it fits. Keep the existing implementations for Canvas interactions, the Markdown reader, and source editing.

## Commits and pull requests

Use imperative commit subjects such as “Render HTTPS SVG images in GPUI.” In pull requests, summarize the behavior change, list the checks you ran, link related issues when available, and include screenshots for visible UI changes.
