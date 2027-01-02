use std::{
    fs,
    path::{Path, PathBuf},
};

use super::{PackageArgs, Xtask};
use anyhow::{Context, Result, bail};
use castle_core::load_castle_configuration;

#[cfg(not(target_os = "macos"))]
pub(super) fn install(_: &Xtask, _: Option<String>) -> Result<()> {
    bail!(
        "installation on {} is not supported yet (macOS only)",
        std::env::consts::OS
    )
}

#[cfg(target_os = "macos")]
pub(super) fn install(xtask: &Xtask, identity: Option<String>) -> Result<()> {
    let identity = match identity {
        Some(identity) => identity,
        None => default_install_identity()?,
    };
    let app = build_bundle(xtask, &identity)?;
    install_bundle(xtask, &app, Path::new("/Applications"))
}

#[cfg(target_os = "macos")]
fn default_install_identity() -> Result<String> {
    let output = std::process::Command::new("/usr/bin/security")
        .args(["find-identity", "-v", "-p", "codesigning"])
        .output()
        .context("failed to list signing identities in Keychain")?;
    if !output.status.success() {
        bail!(
            "security find-identity failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let identities = String::from_utf8(output.stdout)?;
    match development_identity(&identities)? {
        Some(fingerprint) => Ok(fingerprint.to_owned()),
        None => {
            eprintln!(
                "warning: No valid Apple Development identity found. Signing ad hoc. \
                 macOS may forget Input Monitoring permission after updates."
            );
            Ok("-".into())
        }
    }
}

#[cfg(any(target_os = "macos", test))]
fn development_identity(listing: &str) -> Result<Option<&str>> {
    // security prints: 1) <SHA-1> "Apple Development: Name (ID)"
    // A certificate can appear in more than one keychain.
    let mut matches = listing.lines().filter_map(|line| {
        let (prefix, _) = line.split_once("\"Apple Development: ")?;
        let fingerprint = prefix.split_whitespace().next_back()?;
        (fingerprint.len() == 40 && fingerprint.bytes().all(|b| b.is_ascii_hexdigit()))
            .then_some(fingerprint)
    });
    let Some(first) = matches.next() else {
        return Ok(None);
    };
    if matches.any(|fingerprint| !fingerprint.eq_ignore_ascii_case(first)) {
        bail!(
            "Multiple Apple Development identities found. Run `security find-identity -v -p codesigning` \
             and select one with `cargo xtask install --identity <fingerprint>`."
        );
    }
    Ok(Some(first))
}

#[cfg(target_os = "macos")]
fn install_bundle(xtask: &Xtask, app: &Path, applications: &Path) -> Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};

    let name = app.file_name().context("missing app name")?;
    let destination = applications.join(name);
    let flags = if destination.try_exists()? {
        if destination.is_symlink() || !destination.join("Contents/MacOS/castle-app").is_file() {
            bail!(
                "refusing to replace unrelated item at {}",
                destination.display()
            );
        }
        RenameFlags::EXCHANGE
    } else {
        RenameFlags::NOREPLACE
    };

    // Stage on the destination volume so an update is a single atomic swap.
    let staging = tempfile::tempdir_in(applications)
        .with_context(|| format!("cannot write to {}", applications.display()))?;
    let staged = staging.path().join(name);
    xtask.command("ditto", [app, &staged])?;
    verify_bundle(xtask, &staged)?;
    renameat_with(CWD, &staged, CWD, &destination, flags)
        .with_context(|| format!("failed to install {}", destination.display()))?;
    println!("Installed {}", destination.display());
    Ok(())
}

pub(super) fn package(xtask: &Xtask, args: PackageArgs) -> Result<()> {
    let app = build_bundle(xtask, &args.identity)?;
    if args.make {
        let name = app
            .file_stem()
            .and_then(|s| s.to_str())
            .context("missing app name")?;
        let archive = app.with_file_name(format!("{name}-macOS.zip"));
        if archive.exists() {
            fs::remove_file(&archive)?;
        }
        xtask.command(
            "ditto",
            [
                "-c".into(),
                "-k".into(),
                "--sequesterRsrc".into(),
                "--keepParent".into(),
                app.into_os_string(),
                archive.as_os_str().to_owned(),
            ],
        )?;
        println!("Created native desktop archive: {}", archive.display());
    } else {
        println!("Packaged native desktop app: {}", app.display());
    }
    Ok(())
}

fn build_bundle(xtask: &Xtask, identity: &str) -> Result<PathBuf> {
    let root = &xtask.root;
    if !cfg!(target_os = "macos") {
        bail!("native desktop packaging currently supports macOS only");
    }
    let target_dir = root.join("target");
    let build = vec![
        "build".into(),
        "--release".into(),
        "--locked".into(),
        "--manifest-path".into(),
        "Cargo.toml".into(),
        "-p".into(),
        "castle-app".into(),
        "--target-dir".into(),
        target_dir.as_os_str().to_owned(),
    ];
    xtask.cargo(build)?;

    let configuration = load_castle_configuration(root)?;
    validate_bundle_name(&configuration.application_name)?;
    let package_root = target_dir.join("castle-package");
    let app_name = format!("{}.app", configuration.application_name);
    let app = package_root.join(&app_name);
    if app.exists() {
        fs::remove_dir_all(&app).with_context(|| format!("failed to replace {}", app.display()))?;
    }
    let contents = app.join("Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    fs::create_dir_all(&macos)?;
    fs::create_dir_all(&resources)?;

    let binary = target_dir.join("release/castle-app");
    let packaged_binary = macos.join("castle-app");
    fs::copy(&binary, &packaged_binary).with_context(|| {
        format!(
            "failed to copy {} into the application bundle",
            binary.display()
        )
    })?;
    fs::copy(
        root.join("resources/app-icons/castle.icns"),
        resources.join("Castle.icns"),
    )?;
    for license in ["blueprint-icons-LICENSE", "lobe-icons-LICENSE"] {
        fs::copy(
            root.join("crates/castle_app/assets").join(license),
            resources.join(license),
        )?;
    }
    fs::write(
        contents.join("Info.plist"),
        desktop_info_plist(
            &configuration.application_name,
            &configuration.application_bundle_id,
            env!("CARGO_PKG_VERSION"),
        ),
    )?;

    xtask.command(
        "codesign",
        [
            "--force".into(),
            "--deep".into(),
            "--sign".into(),
            identity.into(),
            app.as_os_str().to_owned(),
        ],
    )?;
    verify_bundle(xtask, &app)?;
    Ok(app)
}

fn verify_bundle(xtask: &Xtask, app: &Path) -> Result<()> {
    xtask.command(
        "codesign",
        [
            "--verify".into(),
            "--deep".into(),
            app.as_os_str().to_owned(),
        ],
    )
}

fn validate_bundle_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.contains('\0')
    {
        bail!("application.name is not safe for a macOS bundle name");
    }
    Ok(())
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn desktop_info_plist(name: &str, bundle_id: &str, version: &str) -> String {
    let name = xml_escape(name);
    let bundle_id = xml_escape(bundle_id);
    let version = xml_escape(version);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>en</string>
  <key>CFBundleDisplayName</key><string>{name}</string>
  <key>CFBundleExecutable</key><string>castle-app</string>
  <key>CFBundleIconFile</key><string>Castle</string>
  <key>CFBundleIdentifier</key><string>{bundle_id}</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>{name}</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>{version}</string>
  <key>CFBundleVersion</key><string>{version}</string>
  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleURLName</key><string>{bundle_id}.links</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>CFBundleURLSchemes</key><array><string>castle</string></array>
    </dict>
  </array>
  <key>UTExportedTypeDeclarations</key>
  <array>
    <dict>
      <key>UTTypeIdentifier</key><string>{bundle_id}.project</string>
      <key>UTTypeDescription</key><string>Castle Project</string>
      <key>UTTypeIconFile</key><string>Castle.icns</string>
      <key>UTTypeConformsTo</key><array><string>public.data</string></array>
      <key>UTTypeTagSpecification</key>
      <dict><key>public.filename-extension</key><array><string>castle</string></array></dict>
    </dict>
  </array>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key><string>Castle Project</string>
      <key>CFBundleTypeIconFile</key><string>Castle.icns</string>
      <key>CFBundleTypeRole</key><string>Editor</string>
      <key>LSItemContentTypes</key><array><string>{bundle_id}.project</string></array>
      <key>LSHandlerRank</key><string>Owner</string>
    </dict>
    <dict>
      <key>CFBundleTypeName</key><string>OpenDocument Spreadsheet</string>
      <key>CFBundleTypeRole</key><string>Editor</string>
      <key>CFBundleTypeExtensions</key><array><string>ods</string></array>
      <key>LSHandlerRank</key><string>Alternate</string>
    </dict>
  </array>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSCalendarsFullAccessUsageDescription</key><string>Castle reads the calendars you choose to show their events on this device. It never changes your calendars.</string>
  <key>NSCalendarsUsageDescription</key><string>Castle reads the calendars you choose to show their events on this device. It never changes your calendars.</string>
  <key>NSMicrophoneUsageDescription</key><string>Castle uses the microphone to dictate text on this device when you start dictation.</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_one_development_certificate_even_across_keychains() -> Result<()> {
        let fingerprint = "0123456789ABCDEF0123456789ABCDEF01234567";
        let listing = format!(
            r#"  1) AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA "Developer ID Application: Example (TEAM1)"
  2) {fingerprint} "Apple Development: Example Developer (TEAM1)"
  3) {fingerprint} "Apple Development: Example Developer (TEAM1)"
     3 valid identities found"#
        );
        assert_eq!(development_identity(&listing)?, Some(fingerprint));
        Ok(())
    }

    #[test]
    fn ignores_distribution_identities_and_invalid_fingerprints() -> Result<()> {
        assert_eq!(development_identity("0 valid identities found")?, None);
        let listing = r#"  1) AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA "Apple Distribution: Example"
  2) invalid "Apple Development: Example""#;
        assert_eq!(development_identity(listing)?, None);
        Ok(())
    }

    #[test]
    fn requires_a_choice_for_distinct_certificates_with_the_same_name() {
        let listing = r#"  1) AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA "Apple Development: Example"
  2) BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB "Apple Development: Example""#;
        let error = development_identity(listing).unwrap_err();
        assert!(error.to_string().contains("--identity"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn installs_and_replaces_only_a_verified_castle_bundle() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let xtask = Xtask { root: root.into() };
        let applications = root.join("Applications");
        let app = root.join("Castle.app");
        let installed = applications.join("Castle.app");
        fs::create_dir(&applications)?;
        fs::create_dir_all(app.join("Contents/MacOS"))?;
        fs::copy("/usr/bin/true", app.join("Contents/MacOS/castle-app"))?;
        fs::write(
            app.join("Contents/Info.plist"),
            desktop_info_plist("Castle", "app.castle.desktop", "1.0"),
        )?;
        xtask.command("codesign", ["--force", "--sign", "-", "Castle.app"])?;

        fs::write(&installed, "unrelated")?;
        assert!(install_bundle(&xtask, &app, &applications).is_err());
        assert_eq!(fs::read_to_string(&installed)?, "unrelated");
        fs::remove_file(&installed)?;

        install_bundle(&xtask, &app, &applications)?;
        fs::write(installed.join("obsolete"), "old")?;
        install_bundle(&xtask, &app, &applications)?;
        assert!(!installed.join("obsolete").exists());
        fs::write(app.join("Contents/MacOS/castle-app"), "invalid")?;
        assert!(install_bundle(&xtask, &app, &applications).is_err());
        verify_bundle(&xtask, &installed)
    }

    #[test]
    fn native_bundle_plist_has_stable_identity() {
        let plist = desktop_info_plist("Castle & Notes", "app.castle.desktop", "1.2.3");
        assert!(plist.contains("app.castle.desktop"));
        assert!(plist.contains("Castle &amp; Notes"));
        assert!(plist.contains("castle-app"));
        assert!(plist.contains("1.2.3"));
        assert!(
            plist.contains("<key>CFBundleURLSchemes</key><array><string>castle</string></array>")
        );
        assert!(plist.contains("<key>CFBundleDocumentTypes</key>"));
        assert!(plist.contains("<string>ods</string>"));
        assert!(!plist.contains("<string>md</string>"));
        assert!(!plist.contains("<string>mdx</string>"));
        assert!(plist.contains("<key>CFBundleIconFile</key><string>Castle</string>"));
        assert!(plist.contains("<key>UTTypeIconFile</key><string>Castle.icns</string>"));
        assert!(plist.contains("<key>CFBundleTypeIconFile</key><string>Castle.icns</string>"));
        assert!(
            plist.contains("<key>public.filename-extension</key><array><string>castle</string>")
        );
        assert_eq!(
            plist
                .matches("<string>app.castle.desktop.project</string>")
                .count(),
            2
        );
        assert!(validate_bundle_name("Castle").is_ok());
        assert!(validate_bundle_name("../Castle").is_err());
    }
}
