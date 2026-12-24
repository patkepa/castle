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
stdout line. Include the protocol version from the `ready` event in each request.
Responses contain the matching `id` and either `result` or `error`.
While a database checkpoint is pending, a successful response also includes
`checkpointWarning`. The edit is committed. Keep the project and its journal
together while the daemon retries the checkpoint. Do not resubmit the edit.
Use `getState` to check whether the warning has cleared. Explicit `commitProject`
and `saveProjectCopy` requests still require a successful checkpoint.

```json
{"protocolVersion":1,"id":1,"method":"getState","params":{}}
```

The daemon writes a private snapshot under `<cache>/public`. The `ready` event
and `getState` report its location in `publicRoot`. Watch for `contentDelta`,
`snapshotChanged` and `snapshotError` events to follow publication. The GPUI app
uses in-memory snapshots and does not create this export.

Source methods include `readSource`, `saveSource`, `createSource`, `moveSource`,
`deleteSource` and `restoreSource`. Deleted sources remain under
`.castle/trash/` for recovery. Use `refresh` to rebuild the snapshot and
`shutdown` to stop the daemon.

Stdout is reserved for protocol messages. Operational failures and compiler
diagnostics go to stderr.
