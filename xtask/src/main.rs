use std::env;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand, ValueEnum};

#[cfg(feature = "project-tools")]
mod gpui_bundle;
#[cfg(feature = "project-tools")]
mod locations;

#[derive(Debug, Args)]
struct PackageArgs {
    /// Create a zipped distributable.
    #[arg(long)]
    make: bool,
    /// macOS signing identity. Defaults to ad-hoc signing (`-`).
    #[arg(long, default_value = "-")]
    identity: String,
}

#[derive(Debug, Parser)]
#[command(about = "Castle repository automation", version)]
struct Cli {
    #[command(subcommand)]
    command: Task,
}

#[derive(Debug, Subcommand)]
enum Task {
    /// Build Castle or the command-line tools.
    Build {
        #[arg(value_enum, default_value_t)]
        target: BuildTarget,
    },
    /// Check formatting, lint and test the workspace, and build Castle.
    Check,
    /// Test and lint the GPUI app, app model and runtime.
    CheckGpui,
    /// Remove Cargo build output.
    Clean,
    /// Launch Castle. Pass application arguments after `--`.
    Dev {
        #[arg(last = true)]
        args: Vec<OsString>,
    },
    /// Show queued builds, active builds and local cache sizes.
    Doctor {
        /// Include Cargo caches in all linked worktrees.
        #[arg(long)]
        all: bool,
    },
    /// Format the Rust workspace.
    Format {
        #[arg(long)]
        check: bool,
    },
    /// Regenerate the checked-in JSON schema.
    Generate {
        #[command(subcommand)]
        command: GenerateTask,
    },
    /// Install the release app in /Applications (macOS only).
    Install {
        /// Signing identity name or fingerprint. Defaults to the only valid Apple Development identity.
        /// Pass `-` for ad-hoc signing.
        #[arg(long)]
        identity: Option<String>,
    },
    /// Build and install Castle on an iPhone or iPad.
    Ios {
        #[command(subcommand)]
        device: IosDevice,
    },
    /// Choose an iPhone or iPad to install Castle on.
    Mobile {
        #[command(subcommand)]
        command: IosCommand,
    },
    /// Lint the workspace.
    Lint {
        #[arg(value_enum, default_value_t)]
        target: Scope,
    },
    /// Package and sign the macOS app.
    Package(PackageArgs),
    /// Refresh cached coordinates for person records.
    SyncPersonLocations {
        /// Check for stale coordinates without network access or edits.
        #[arg(long)]
        check: bool,
    },
    /// Test the workspace.
    Test {
        #[arg(value_enum, default_value_t)]
        target: Scope,
    },
    /// Validate the configured .castle project.
    ValidateLibrary,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum BuildTarget {
    #[default]
    Gpui,
    Cli,
    Server,
}

#[derive(Debug, Subcommand)]
enum GenerateTask {
    Contracts,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum Scope {
    #[default]
    All,
    /// Check the portable crates without GPUI.
    Native,
    /// Check the GPUI app, app model and runtime.
    Gpui,
}

impl Scope {
    fn packages(self) -> &'static [&'static str] {
        match self {
            Self::All => &["--workspace"],
            Self::Native => &["--workspace", "--exclude", "castle-app"],
            Self::Gpui => &[
                "-p",
                "castle-app",
                "-p",
                "castle-app-model",
                "-p",
                "castle-runtime",
            ],
        }
    }
}

#[derive(Debug, Subcommand)]
enum IosDevice {
    /// Target an iPhone.
    Mobile {
        #[command(subcommand)]
        command: IosCommand,
    },
    /// Target an iPad.
    Tablet {
        #[command(subcommand)]
        command: IosCommand,
    },
}

#[derive(Debug, Subcommand)]
enum IosCommand {
    /// Sign, install, and launch Castle.
    Flash(FlashArgs),
}

#[derive(Debug, Args)]
struct FlashArgs {
    /// Install an unoptimized build for faster compilation.
    #[arg(long)]
    debug: bool,
    /// Select a device by name or UDID.
    #[arg(long)]
    device: Option<String>,
    /// Apple Developer team ID. Defaults to the only team configured in Xcode.
    #[arg(long)]
    team: Option<String>,
}

struct Xtask {
    root: PathBuf,
}

impl Xtask {
    fn run(&self, task: Task) -> Result<()> {
        match task {
            Task::Build { target } => self.build(target),
            Task::Check => {
                self.format(true)?;
                self.lint(Scope::All)?;
                self.test(Scope::All)?;
                self.build(BuildTarget::Gpui)
            }
            Task::CheckGpui => {
                self.test(Scope::Gpui)?;
                self.lint(Scope::Gpui)
            }
            Task::Clean => self.cargo(["clean"]),
            Task::Dev { args } => {
                let run = [
                    "run",
                    "--locked",
                    "-p",
                    "castle-app",
                    "--features",
                    "dev-assets",
                    "--",
                ];
                self.cargo(run.map(OsString::from).into_iter().chain(args))
            }
            Task::Doctor { all } => {
                let mut args = vec!["-B", "scripts/agent_cargo.py", "doctor"];
                if all {
                    args.push("--all");
                }
                self.command("python3", args)
            }
            Task::Format { check } => self.format(check),
            Task::Generate {
                command: GenerateTask::Contracts,
            } => self.cargo([
                "run",
                "--locked",
                "-p",
                "castle-contracts",
                "--bin",
                "export-contracts",
                "--",
                "crates/castle_contracts/castle_contract_schema.json",
            ]),
            Task::Mobile { command } => self.flash("auto", command),
            Task::Ios { device } => match device {
                IosDevice::Mobile { command } => self.flash("mobile", command),
                IosDevice::Tablet { command } => self.flash("tablet", command),
            },
            Task::Lint { target } => self.lint(target),
            #[cfg(feature = "project-tools")]
            Task::Install { identity } => gpui_bundle::install(self, identity),
            #[cfg(feature = "project-tools")]
            Task::Package(args) => gpui_bundle::package(self, args),
            #[cfg(feature = "project-tools")]
            Task::SyncPersonLocations { check } => locations::run(&self.root, check),
            Task::Test { target } => self.test(target),
            // Only project and packaging commands need to compile Castle's
            // storage, networking and Markdown dependencies before they run.
            #[cfg(not(feature = "project-tools"))]
            Task::Install { .. }
            | Task::Package(_)
            | Task::SyncPersonLocations { .. }
            | Task::ValidateLibrary => {
                let run = [
                    "run",
                    "--locked",
                    "-p",
                    "xtask",
                    "--features",
                    "project-tools",
                    "--",
                ];
                self.cargo(
                    run.map(OsString::from)
                        .into_iter()
                        .chain(env::args_os().skip(1)),
                )
            }
            #[cfg(feature = "project-tools")]
            Task::ValidateLibrary => {
                locations::run(&self.root, true)?;
                self.cargo(["run", "--locked", "-p", "castle-cli", "--", "validate"])
            }
        }
    }

    fn build(&self, target: BuildTarget) -> Result<()> {
        match target {
            BuildTarget::Gpui => self.cargo(["build", "--locked", "-p", "castle-app"]),
            BuildTarget::Cli => self.cargo(["build", "--locked", "--release", "-p", "castle-cli"]),
            BuildTarget::Server => {
                self.cargo(["build", "--locked", "--release", "-p", "castle-server"])
            }
        }
    }

    fn format(&self, check: bool) -> Result<()> {
        let mut args = vec!["fmt", "--all"];
        if check {
            args.push("--check");
        }
        self.cargo(args)
    }

    fn test(&self, scope: Scope) -> Result<()> {
        let mut args = vec!["test", "--locked"];
        args.extend_from_slice(scope.packages());
        self.cargo(args)
    }

    fn lint(&self, scope: Scope) -> Result<()> {
        let mut args = vec!["clippy", "--locked", "--all-targets"];
        args.extend_from_slice(scope.packages());
        args.extend(["--", "-D", "warnings"]);
        self.cargo(args)
    }

    fn cargo(&self, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Result<()> {
        self.command(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()), args)
    }

    fn flash(&self, family: &str, IosCommand::Flash(flash): IosCommand) -> Result<()> {
        let mut args = vec!["crates/castle_app/platform/ios/flash.py", family];
        if flash.debug {
            args.push("--debug");
        }
        if let Some(device) = flash.device.as_deref() {
            args.extend(["--device", device]);
        }
        if let Some(team) = flash.team.as_deref() {
            args.extend(["--team", team]);
        }
        self.command("python3", args)
    }

    fn command(
        &self,
        program: impl AsRef<OsStr>,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    ) -> Result<()> {
        let mut command = Command::new(program);
        command.args(args).current_dir(&self.root);
        let invocation = format!("{command:?}");
        eprintln!("+ {invocation}");
        // Cargo exports xtask's package metadata to this process. If it leaks
        // into a nested build, build scripts tracking those variables (ring)
        // see a different environment each time we switch to or from xtask.
        for (key, _) in env::vars_os() {
            if key.to_str().is_some_and(|name| {
                name.starts_with("CARGO_PKG_")
                    || name.starts_with("CARGO_MANIFEST_")
                    || matches!(name, "CARGO_BIN_NAME" | "CARGO_CRATE_NAME")
            }) {
                command.env_remove(key);
            }
        }
        let status = command
            .status()
            .with_context(|| format!("failed to start {invocation}"))?;
        ensure!(status.success(), "{invocation} failed ({status})");
        Ok(())
    }
}

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask must be in the workspace root")
        .to_owned();
    Xtask { root }.run(Cli::parse().command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_auto_selects_by_default_and_accepts_explicit_signing_identities() {
        let parse = |args: &[&str]| {
            let Task::Install { identity } = Cli::try_parse_from(args).unwrap().command else {
                panic!("expected install");
            };
            identity
        };
        assert_eq!(parse(&["xtask", "install"]), None);
        for value in ["Apple Development: Example (TEAM1)", "-"] {
            assert_eq!(
                parse(&["xtask", "install", "--identity", value]).as_deref(),
                Some(value)
            );
        }
    }

    #[test]
    fn defaults_to_gpui_and_forwards_only_arguments_after_the_separator() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).unwrap().command;
        assert!(matches!(
            parse(&["xtask", "build"]),
            Task::Build {
                target: BuildTarget::Gpui
            }
        ));
        let Task::Dev { args } = parse(&[
            "xtask",
            "dev",
            "--",
            "--library",
            "/path with spaces/Notes.castle",
        ]) else {
            panic!("expected dev");
        };
        assert_eq!(
            args,
            ["--library", "/path with spaces/Notes.castle"].map(OsString::from)
        );
        for args in [
            ["dev", "desktop"],
            ["dev", "gpui"],
            ["build", "native"],
            ["build", "desktop"],
            ["package", "--runtime-shaders"],
            ["test", "javascript"],
        ] {
            assert!(Cli::try_parse_from(["xtask", args[0], args[1]]).is_err());
        }
    }
}
