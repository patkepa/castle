use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand, ValueEnum};

mod gpui_bundle;

#[derive(Debug, Parser)]
#[command(about = "Castle repository automation", version)]
struct Cli {
    #[command(subcommand)]
    command: Task,
}

#[derive(Debug, Subcommand)]
enum Task {
    /// Build an application target or the native CLI.
    Build(BuildArgs),
    /// Run all repository checks used before merging.
    Check,
    /// Run GPUI desktop tests and lints on a desktop build host.
    CheckGpui,
    /// Check application and package dependency boundaries.
    CheckArchitecture,
    /// Remove generated build output and caches.
    Clean(CleanArgs),
    /// Start a development server or the desktop application.
    Dev(DevArgs),
    /// Deploy the private Cloudflare web application.
    Deploy,
    /// Format the Rust workspace.
    Format(FormatArgs),
    /// Generate contracts, snapshots, and application assets.
    Generate(GenerateArgs),
    /// Build and install Castle on an iPhone or iPad.
    Ios(IosArgs),
    /// Run repository linters.
    Lint(LintArgs),
    /// Package the Electron desktop application.
    PackageDesktop,
    /// Create distributables for the Electron desktop application.
    MakeDesktop,
    /// Package and sign the GPUI macOS application.
    PackageGpui(gpui_bundle::PackageArgs),
    /// Migrate legacy library records.
    MigrateRecords(PassthroughArgs),
    /// Preview a production application build.
    Preview(PreviewArgs),
    /// Synchronize cached coordinates for person records.
    SyncPersonLocations(SyncPersonLocationsArgs),
    /// Run repository tests.
    Test(TestArgs),
    /// Type-check TypeScript sources.
    Typecheck,
    /// Validate the configured Markdown library.
    ValidateLibrary,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum BuildTarget {
    #[default]
    Web,
    WebTechnical,
    Viewer,
    Native,
    Gpui,
}

#[derive(Debug, Args)]
struct IosArgs {
    #[command(subcommand)]
    device: IosDevice,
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
    /// Sign, install, and launch an optimized build.
    Flash {
        /// Install an unoptimized build, which compiles faster but renders slowly.
        #[arg(long)]
        debug: bool,
        /// Select a device by name or UDID when multiple devices match.
        #[arg(long)]
        device: Option<String>,
        /// Apple Developer team ID. Defaults to the only team configured in Xcode.
        #[arg(long)]
        team: Option<String>,
    },
}

#[derive(Debug, Args)]
struct BuildArgs {
    #[arg(value_enum, default_value_t)]
    target: BuildTarget,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum CleanTarget {
    #[default]
    All,
    Generated,
    Native,
}

#[derive(Debug, Args)]
struct CleanArgs {
    #[arg(value_enum, default_value_t)]
    target: CleanTarget,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum DevTarget {
    #[default]
    Web,
    Viewer,
    Desktop,
    Gpui,
}

#[derive(Debug, Args)]
struct DevArgs {
    #[arg(value_enum, default_value_t)]
    target: DevTarget,
    /// Arguments forwarded to GPUI after `--` (for example, `--library PATH`).
    #[arg(last = true)]
    args: Vec<OsString>,
}

#[derive(Debug, Args)]
struct FormatArgs {
    /// Check formatting without changing files.
    #[arg(long)]
    check: bool,
}

#[derive(Debug, Args)]
struct GenerateArgs {
    #[command(subcommand)]
    command: Option<GenerateTask>,
}

#[derive(Debug, Subcommand)]
enum GenerateTask {
    /// Generate every desktop development input.
    All,
    /// Export Rust contracts and generate their TypeScript representation.
    Contracts,
    /// Generate a snapshot for an application target.
    Content(GenerateContentArgs),
    /// Generate the Blueprint icon loader.
    Icons,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum ContentTarget {
    #[default]
    Desktop,
    Web,
    WebTechnical,
}

#[derive(Debug, Args)]
struct GenerateContentArgs {
    #[arg(value_enum, default_value_t)]
    target: ContentTarget,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum LintTarget {
    #[default]
    All,
    Web,
    Native,
}

#[derive(Debug, Args)]
struct LintArgs {
    #[arg(value_enum, default_value_t)]
    target: LintTarget,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum PreviewTarget {
    #[default]
    Web,
    Viewer,
}

#[derive(Debug, Args)]
struct PreviewArgs {
    #[arg(value_enum, default_value_t)]
    target: PreviewTarget,
}

#[derive(Debug, Args)]
struct SyncPersonLocationsArgs {
    /// Report stale coordinates without updating the library.
    #[arg(long)]
    check: bool,
}

#[derive(Debug, Args)]
struct PassthroughArgs {
    /// Arguments forwarded to `castle migrate` (for example, `--apply`).
    #[arg(
        value_name = "ARGS",
        allow_hyphen_values = true,
        trailing_var_arg = true
    )]
    args: Vec<OsString>,
}

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum TestTarget {
    #[default]
    All,
    Native,
    Javascript,
    Gpui,
}

#[derive(Debug, Args)]
struct TestArgs {
    #[arg(value_enum, default_value_t)]
    target: TestTarget,
}

struct Xtask {
    root: PathBuf,
}

impl Xtask {
    fn new() -> Self {
        Self {
            root: Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .and_then(Path::parent)
                .expect("xtask must remain under native/xtask")
                .to_path_buf(),
        }
    }

    fn run(&self, task: Task) -> Result<()> {
        match task {
            Task::Build(args) => self.build(args.target),
            Task::Check => self.check(),
            Task::CheckArchitecture => self.node(["scripts/check-architecture.mjs"]),
            Task::Clean(args) => self.clean(args.target),
            Task::Dev(args) => self.dev(args),
            Task::CheckGpui => {
                self.test(TestTarget::Gpui)?;
                self.gpui_cargo([
                    "clippy",
                    "--manifest-path",
                    "native/Cargo.toml",
                    "-p",
                    "castle-desktop",
                    "--all-targets",
                    "--",
                    "-D",
                    "warnings",
                ])
            }
            Task::Deploy => self.deploy(),
            Task::Format(args) => self.format(args.check),
            Task::Generate(args) => self.generate(args.command.unwrap_or(GenerateTask::All)),
            Task::Ios(args) => {
                let (family, command) = match args.device {
                    IosDevice::Mobile { command } => ("mobile", command),
                    IosDevice::Tablet { command } => ("tablet", command),
                };
                let IosCommand::Flash {
                    debug,
                    device,
                    team,
                } = command;
                let mut args = vec!["native/castle_desktop/platform/ios/flash.py", family];
                if debug {
                    args.push("--debug");
                }
                if let Some(device) = device.as_deref() {
                    args.extend(["--device", device]);
                }
                if let Some(team) = team.as_deref() {
                    args.extend(["--team", team]);
                }
                self.command("python3", args)
            }
            Task::Lint(args) => self.lint(args.target),
            Task::PackageDesktop => {
                self.build(BuildTarget::Native)?;
                self.generate(GenerateTask::All)?;
                self.npm(["run", "package", "--workspace", "@castle/desktop"])
            }
            Task::MakeDesktop => {
                self.build(BuildTarget::Native)?;
                self.generate(GenerateTask::All)?;
                self.npm(["run", "make", "--workspace", "@castle/desktop"])
            }
            Task::PackageGpui(args) => gpui_bundle::package(self, args),
            Task::MigrateRecords(args) => {
                let mut command = strings([
                    "run",
                    "--quiet",
                    "--manifest-path",
                    "native/Cargo.toml",
                    "-p",
                    "castle-cli",
                    "--",
                    "migrate",
                ]);
                command.extend(args.args);
                self.cargo(command)
            }
            Task::Preview(args) => self.preview(args.target),
            Task::SyncPersonLocations(args) => self.sync_person_locations(args.check),
            Task::Test(args) => self.test(args.target),
            Task::Typecheck => self.typecheck(),
            Task::ValidateLibrary => self.validate_library(),
        }
    }

    fn build(&self, target: BuildTarget) -> Result<()> {
        match target {
            BuildTarget::Web => {
                self.sync_person_locations(true)?;
                self.generate_content(ContentTarget::Web)?;
                self.npm(["run", "build", "--workspace", "@castle/web"])
            }
            BuildTarget::WebTechnical => {
                self.generate_content(ContentTarget::WebTechnical)?;
                self.npm(["run", "build", "--workspace", "@castle/web"])
            }
            BuildTarget::Viewer => {
                self.sync_person_locations(true)?;
                self.generate(GenerateTask::Contracts)?;
                self.generate_content(ContentTarget::Desktop)?;
                self.generate(GenerateTask::Icons)?;
                self.npm(["run", "build", "--workspace", "@castle/desktop"])
            }
            BuildTarget::Native => self.cargo([
                "build",
                "--release",
                "--quiet",
                "--manifest-path",
                "native/Cargo.toml",
                "-p",
                "castle-cli",
            ]),
            BuildTarget::Gpui => self.gpui_cargo([
                "build",
                "--manifest-path",
                "native/Cargo.toml",
                "-p",
                "castle-desktop",
            ]),
        }
    }

    fn check(&self) -> Result<()> {
        self.format(true)?;
        self.lint(LintTarget::All)?;
        self.test(TestTarget::All)?;
        self.build(BuildTarget::Viewer)?;
        self.build(BuildTarget::Web)?;
        self.typecheck()
    }

    fn clean(&self, target: CleanTarget) -> Result<()> {
        if matches!(target, CleanTarget::All | CleanTarget::Generated) {
            self.clean_generated()?;
        }
        if matches!(target, CleanTarget::All | CleanTarget::Native) {
            self.cargo(["clean", "--manifest-path", "native/Cargo.toml"])?;
        }
        Ok(())
    }

    fn clean_generated(&self) -> Result<()> {
        for relative in [
            ".vite",
            ".wrangler",
            "gpui/target",
            "out",
            "apps/desktop/.vite",
            "apps/desktop/dist",
            "apps/desktop/out",
            "apps/desktop/public/assets",
            "apps/desktop/public/content-assets",
            "apps/desktop/public/generated",
            "apps/web/.astro",
            "apps/web/.castle",
            "apps/web/apps",
            "apps/web/dist",
            "apps/web/dist-pages",
            "apps/web/dist-technical",
            "apps/web/public/assets",
            "apps/web/public/content-assets",
            "apps/web/public/generated",
        ] {
            let path = self.root.join(relative);
            if !path.exists() {
                continue;
            }
            fs::remove_dir_all(&path)
                .with_context(|| format!("failed to remove {}", path.display()))?;
            println!("Removed {relative}");
        }
        Ok(())
    }

    fn dev(&self, args: DevArgs) -> Result<()> {
        if !matches!(args.target, DevTarget::Gpui) && !args.args.is_empty() {
            bail!("application arguments are supported by `dev gpui`");
        }
        match args.target {
            DevTarget::Web => {
                self.generate_content(ContentTarget::Web)?;
                self.npm(["run", "dev", "--workspace", "@castle/web"])
            }
            DevTarget::Viewer => {
                self.generate(GenerateTask::All)?;
                self.npm(["run", "dev", "--workspace", "@castle/desktop"])
            }
            DevTarget::Desktop => {
                self.generate(GenerateTask::All)?;
                self.npm(["run", "start", "--workspace", "@castle/desktop"])
            }
            DevTarget::Gpui => {
                let mut command = strings([
                    "run",
                    "--manifest-path",
                    "native/Cargo.toml",
                    "-p",
                    "castle-desktop",
                    "--",
                ]);
                command.extend(args.args);
                self.gpui_cargo(command)
            }
        }
    }

    fn deploy(&self) -> Result<()> {
        self.node(["apps/web/scripts/check-private-deploy.mjs"])?;
        self.check()?;
        self.npm([
            "exec",
            "--",
            "wrangler",
            "deploy",
            "--config",
            "apps/web/wrangler.jsonc",
        ])
    }

    fn format(&self, check: bool) -> Result<()> {
        let mut args = vec!["fmt", "--manifest-path", "native/Cargo.toml", "--all"];
        if check {
            args.push("--");
            args.push("--check");
        }
        self.cargo(args)
    }

    fn generate(&self, task: GenerateTask) -> Result<()> {
        match task {
            GenerateTask::All => {
                self.sync_person_locations(false)?;
                self.generate(GenerateTask::Contracts)?;
                self.generate_content(ContentTarget::Desktop)?;
                self.generate(GenerateTask::Icons)
            }
            GenerateTask::Contracts => {
                self.cargo([
                    "run",
                    "--quiet",
                    "--manifest-path",
                    "native/Cargo.toml",
                    "-p",
                    "castle-contracts",
                    "--bin",
                    "export-contracts",
                    "--",
                    "packages/contracts/src/castle_contract_schema.json",
                ])?;
                self.npm(["run", "generate", "--workspace", "@castle/contracts"])
            }
            GenerateTask::Content(args) => self.generate_content(args.target),
            GenerateTask::Icons => {
                self.npm(["run", "generate:icons", "--workspace", "@castle/desktop"])
            }
        }
    }

    fn generate_content(&self, target: ContentTarget) -> Result<()> {
        let (profile, public, extra): (&str, &str, &[&str]) = match target {
            ContentTarget::Desktop => ("desktop", "apps/desktop/public", &[]),
            ContentTarget::Web => ("public", "apps/web/public", &[]),
            ContentTarget::WebTechnical => (
                "public",
                "apps/web/public",
                &["--library", "examples/technical-docs", "--repository", "."],
            ),
        };
        let mut args = vec![
            "run",
            "--release",
            "--quiet",
            "--manifest-path",
            "native/Cargo.toml",
            "-p",
            "castle-snapshot",
            "--",
            "build",
            "--profile",
            profile,
        ];
        args.extend_from_slice(extra);
        args.extend_from_slice(&["--public", public]);
        self.cargo(args)?;
        self.node(["scripts/check-snapshot-profile.mjs", profile, public])
    }

    fn lint(&self, target: LintTarget) -> Result<()> {
        match target {
            LintTarget::All => {
                self.lint(LintTarget::Web)?;
                self.lint(LintTarget::Native)
            }
            LintTarget::Web => {
                self.node(["scripts/check-architecture.mjs"])?;
                self.npm([
                    "exec",
                    "--",
                    "eslint",
                    "--max-warnings=0",
                    "apps",
                    "packages",
                    "scripts",
                ])
            }
            LintTarget::Native => self.cargo([
                "clippy",
                "--manifest-path",
                "native/Cargo.toml",
                "--workspace",
                "--exclude",
                "castle-desktop",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ]),
        }
    }

    fn preview(&self, target: PreviewTarget) -> Result<()> {
        let workspace = match target {
            PreviewTarget::Web => "@castle/web",
            PreviewTarget::Viewer => "@castle/desktop",
        };
        self.npm(["run", "preview", "--workspace", workspace])
    }

    fn sync_person_locations(&self, check: bool) -> Result<()> {
        let config = castle_core::load_castle_configuration(&self.root)?;
        let mut opened = if castle_project::is_project(&config.library_path) {
            Some(castle_project::Library::open_for_compilation(
                &config.library_path,
            )?)
        } else {
            None
        };
        let root = opened
            .as_ref()
            .map(|library| library.root())
            .unwrap_or(&config.library_path);
        let mut args = vec![
            OsString::from("scripts/sync-person-locations.mjs"),
            OsString::from("--library"),
            root.as_os_str().to_owned(),
        ];
        if check {
            args.push("--check".into());
        }
        self.node(args)?;
        if !check && let Some(library) = &mut opened {
            library.commit()?;
        }
        Ok(())
    }

    fn test(&self, target: TestTarget) -> Result<()> {
        match target {
            TestTarget::All => {
                self.test(TestTarget::Native)?;
                self.test(TestTarget::Javascript)
            }
            TestTarget::Native => self.cargo([
                "test",
                "--manifest-path",
                "native/Cargo.toml",
                "--workspace",
                "--exclude",
                "castle-desktop",
            ]),
            TestTarget::Javascript => self.npm(["run", "test", "--workspaces", "--if-present"]),
            TestTarget::Gpui => self.gpui_cargo([
                "test",
                "--manifest-path",
                "native/Cargo.toml",
                "-p",
                "castle-desktop",
                "-p",
                "castle-runtime",
            ]),
        }
    }

    fn typecheck(&self) -> Result<()> {
        self.npm(["run", "typecheck", "--workspace", "@castle/desktop"])?;
        self.npm(["exec", "--", "tsc", "-p", "config/typescript/scripts.json"])
    }

    fn validate_library(&self) -> Result<()> {
        self.sync_person_locations(true)?;
        self.cargo([
            "run",
            "--release",
            "--quiet",
            "--manifest-path",
            "native/Cargo.toml",
            "-p",
            "castle-cli",
            "--",
            "validate",
        ])
    }

    fn cargo<I, S>(&self, args: I) -> Result<()>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let cargo = env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
        self.command(cargo, args)
    }

    fn gpui_cargo<I, S>(&self, args: I) -> Result<()>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut command = strings(["run", "stable", "cargo"]);
        command.extend(args.into_iter().map(|arg| arg.as_ref().to_owned()));
        self.command("rustup", command)
    }

    fn node<I, S>(&self, args: I) -> Result<()>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.command("node", args)
    }

    fn npm<I, S>(&self, args: I) -> Result<()>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.command("npm", args)
    }

    fn command<P, I, S>(&self, program: P, args: I) -> Result<()>
    where
        P: AsRef<OsStr>,
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let args = args
            .into_iter()
            .map(|arg| arg.as_ref().to_os_string())
            .collect::<Vec<_>>();
        eprintln!(
            "+ {} {}",
            program.as_ref().to_string_lossy(),
            args.iter()
                .map(|arg| shell_arg(arg))
                .collect::<Vec<_>>()
                .join(" ")
        );
        let status = Command::new(&program)
            .args(&args)
            .current_dir(&self.root)
            .status()
            .with_context(|| format!("failed to start {}", program.as_ref().to_string_lossy()))?;
        ensure_success(program.as_ref(), status)
    }
}

fn shell_arg(value: &OsStr) -> String {
    let value = value.to_string_lossy();
    if value
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || "-._/@:".contains(character))
    {
        value.into_owned()
    } else {
        format!("'{value}'")
    }
}

fn ensure_success(program: &OsStr, status: ExitStatus) -> Result<()> {
    if status.success() {
        Ok(())
    } else if let Some(code) = status.code() {
        bail!("{} exited with status {code}", program.to_string_lossy())
    } else {
        bail!("{} was terminated by a signal", program.to_string_lossy())
    }
}

fn strings<const N: usize>(values: [&str; N]) -> Vec<OsString> {
    values.into_iter().map(OsString::from).collect()
}

fn main() -> Result<()> {
    Xtask::new().run(Cli::parse().command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpui_targets_preserve_main_defaults() {
        let build = Cli::try_parse_from(["xtask", "build"]).unwrap();
        assert!(matches!(
            build.command,
            Task::Build(BuildArgs {
                target: BuildTarget::Web
            })
        ));
        let dev = Cli::try_parse_from(["xtask", "dev", "desktop"]).unwrap();
        assert!(matches!(
            dev.command,
            Task::Dev(DevArgs {
                target: DevTarget::Desktop,
                ..
            })
        ));
        let gpui = Cli::try_parse_from([
            "xtask",
            "dev",
            "gpui",
            "--",
            "--library",
            "/path with spaces",
        ])
        .unwrap();
        let Task::Dev(DevArgs {
            target: DevTarget::Gpui,
            args,
        }) = gpui.command
        else {
            panic!("expected GPUI development target");
        };
        assert_eq!(args, strings(["--library", "/path with spaces"]));
    }
}
