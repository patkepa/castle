#![cfg(unix)]

use std::{fs, os::unix::fs::PermissionsExt, process::Command};

// Intercept Cargo so these tests never rebuild the workspace or sign a bundle.
fn nested_cargo(args: &[&str]) -> Vec<String> {
    let temp = tempfile::tempdir().unwrap();
    let cargo = temp.path().join("cargo");
    fs::write(
        &cargo,
        r#"#!/bin/sh
set -eu
test -z "${CARGO_MANIFEST_DIR+x}${CARGO_PKG_NAME+x}${CARGO_CRATE_NAME+x}${CARGO_BIN_NAME+x}"
test "$CARGO_BUILD_JOBS" = 3
printf '%s\n' "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .env("CARGO", cargo)
        .env("CARGO_BUILD_JOBS", "3")
        .env("CARGO_CRATE_NAME", "xtask")
        .env("CARGO_BIN_NAME", "xtask")
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn routine_commands_strip_package_metadata_and_preserve_build_settings() {
    assert_eq!(
        nested_cargo(&["test", "gpui"]),
        [
            "test",
            "--locked",
            "-p",
            "castle-app",
            "-p",
            "castle-app-model",
            "-p",
            "castle-runtime"
        ]
    );
}

#[cfg(not(feature = "project-tools"))]
#[test]
fn project_commands_forward_the_original_arguments() {
    for args in [
        &["install", "--identity", "Apple Development: Example (ID)"][..],
        &["package", "--make", "--identity", "-"],
        &["sync-person-locations", "--check"],
        &["validate-library"],
    ] {
        let run = nested_cargo(args);
        assert_eq!(
            &run[..7],
            [
                "run",
                "--locked",
                "-p",
                "xtask",
                "--features",
                "project-tools",
                "--"
            ]
        );
        assert_eq!(&run[7..], args);
    }
}
