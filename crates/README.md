# Castle command-line tools

From the repository root, use `cargo xtask build cli` to build
`target/release/castle`, or run the CLI directly with Cargo.

```sh
cargo run --locked -p castle-cli -- --help
cargo run --locked -p castle-cli -- validate
cargo run --locked -p castle-cli -- project import examples/library /tmp/Imported.castle
cargo run --locked -p castle-cli -- build --output target/local-snapshot
```

The default project and repository paths come from
[CONFIGURATION.md](../CONFIGURATION.md). Override them with `--library` and
`--repository`. The `build` command exports a full local snapshot for inspection
or integration. The `--output` flag sets the destination directory. The old `--public` flag remains an alias.
Keep it private because the files contain project data and attachments.
Pass `--generated <path>` for an additional single JSON catalog.

The [GPUI app](castle_app/README.md) opens a project through the runtime.
The optional [sync server](../docs/cloud-sync.md) runs separately.

## CLI daemon protocol

The daemon receives one JSON object per stdin line and emits one JSON object per
stdout line. Requests contain numeric `id`, string `method`, and object
`params`; responses contain the matching `id` and either `result` or `error`.
It emits `ready`, `snapshotChanged`, and `snapshotError` events independently.

Supported methods are `getState`, `readSource`, `saveSource`, `createSource`,
`deleteSource`, `restoreSource`, `refresh`, and `shutdown`. The mutation methods
enforce library path containment, Markdown-only source paths, content revisions,
complete-library validation, atomic replacement, and rollback. Deleted sources
are retained below the ignored `.castle/trash/` directory for recovery.

Stdout is reserved for protocol messages. Operational failures and compiler
diagnostics go to stderr.
