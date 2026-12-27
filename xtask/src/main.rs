use std::env;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand, ValueEnum};

mod gpui_bundle;
mod locations;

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
    /// Test and lint the GPUI app, runtime and portrait player.
    CheckGpui,
    /// Remove Cargo build output.
    Clean,
    /// Launch Castle. Pass application arguments after `--`.
    Dev {
        #[arg(value_enum, default_value_t)]
        target: DevTarget,
        #[arg(last = true)]
        args: Vec<OsString>,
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
    Install,
    /// Build and install Castle on an iPhone or iPad.
    Ios {
        #[command(subcommand)]
        device: IosDevice,
    },
    /// Lint the workspace.
    Lint {
        #[arg(value_enum, default_value_t)]
        target: Scope,
    },
    /// Package and sign the macOS app.
    #[command(alias = "package-gpui")]
    Package(gpui_bundle::PackageArgs),
    /// Forward arguments to castle migrate.
    MigrateRecords {
        #[arg(allow_hyphen_values = true, trailing_var_arg = true)]
        args: Vec<OsString>,
    },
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
    #[value(alias = "desktop")]
    Gpui,
    #[value(alias = "native")]
    Cli,
    Server,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum DevTarget {
    #[default]
    #[value(alias = "desktop")]
    Gpui,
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
    /// Check the GPUI app, runtime and portrait player.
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
                "castle-runtime",
                "-p",
                "live2d-portrait",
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
            Task::Dev { args, .. } => {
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
            Task::Ios { device } => {
                let (family, IosCommand::Flash(flash)) = match device {
                    IosDevice::Mobile { command } => ("mobile", command),
                    IosDevice::Tablet { command } => ("tablet", command),
                };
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
            Task::Lint { target } => self.lint(target),
            Task::Install => gpui_bundle::install(self),
            Task::Package(args) => gpui_bundle::package(self, args),
            Task::MigrateRecords { mut args } => {
                args.insert(0, "migrate".into());
                self.run_binary("castle-cli", args)
            }
            Task::SyncPersonLocations { check } => locations::run(&self.root, check),
            Task::Test { target } => self.test(target),
            Task::ValidateLibrary => {
                locations::run(&self.root, true)?;
                self.run_binary("castle-cli", vec!["validate".into()])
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

    fn run_binary(&self, package: &str, args: Vec<OsString>) -> Result<()> {
        let run = ["run", "--locked", "-p", package, "--"].map(OsString::from);
        self.cargo(run.into_iter().chain(args))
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

    fn command(
        &self,
        program: impl AsRef<OsStr>,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    ) -> Result<()> {
        let mut command = Command::new(program);
        command.args(args).current_dir(&self.root);
        eprintln!("+ {command:?}");
        let status = command
            .status()
            .with_context(|| format!("failed to start {command:?}"))?;
        ensure!(status.success(), "{command:?} failed ({status})");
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
    fn gpui_is_the_default_and_accepts_explicit_aliases() {
        let parse = |args: &[&str]| Cli::try_parse_from(args).unwrap().command;
        assert!(matches!(
            parse(&["xtask", "build"]),
            Task::Build {
                target: BuildTarget::Gpui
            }
        ));
        for target in [None, Some("gpui"), Some("desktop")] {
            let mut command = vec!["xtask", "dev"];
            command.extend(target);
            command.extend(["--", "--library", "/path with spaces/Notes.castle"]);
            let Task::Dev {
                target: DevTarget::Gpui,
                args,
            } = parse(&command)
            else {
                panic!("expected GPUI development target");
            };
            assert_eq!(
                args,
                ["--library", "/path with spaces/Notes.castle"].map(OsString::from)
            );
        }
        for args in [["dev", "web"], ["build", "viewer"], ["test", "javascript"]] {
            assert!(Cli::try_parse_from(["xtask", args[0], args[1]]).is_err());
        }
    }
}
