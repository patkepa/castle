use std::fs;

use anyhow::{Context, Result, bail};
use castle_core::load_castle_configuration;
use clap::Args;

use super::Xtask;

#[derive(Debug, Args)]
pub(super) struct PackageArgs {
    /// Create a zipped distributable.
    #[arg(long)]
    make: bool,
    /// macOS signing identity. Defaults to ad-hoc signing (`-`).
    #[arg(long, default_value = "-")]
    identity: String,
    /// Accepted for compatibility. GPUI Kit enables runtime Metal shaders on macOS.
    #[arg(long = "runtime-shaders")]
    _runtime_shaders: bool,
}

pub(super) fn package(xtask: &Xtask, args: PackageArgs) -> Result<()> {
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
            args.identity.into(),
            app.as_os_str().to_owned(),
        ],
    )?;
    xtask.command(
        "codesign",
        [
            "--verify".into(),
            "--deep".into(),
            app.as_os_str().to_owned(),
        ],
    )?;

    if args.make {
        let archive_name = format!("{}-macOS.zip", configuration.application_name);
        let archive = package_root.join(&archive_name);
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
      <key>CFBundleTypeName</key><string>JSON Canvas</string>
      <key>CFBundleTypeRole</key><string>Editor</string>
      <key>CFBundleTypeExtensions</key><array><string>canvas</string></array>
      <key>LSHandlerRank</key><string>Alternate</string>
    </dict>
    <dict>
      <key>CFBundleTypeName</key><string>OpenDocument Spreadsheet</string>
      <key>CFBundleTypeRole</key><string>Editor</string>
      <key>CFBundleTypeExtensions</key><array><string>ods</string></array>
      <key>LSHandlerRank</key><string>Alternate</string>
    </dict>
    <dict>
      <key>CFBundleTypeName</key><string>Markdown</string>
      <key>CFBundleTypeRole</key><string>Editor</string>
      <key>CFBundleTypeExtensions</key><array><string>md</string><string>mdx</string></array>
      <key>LSHandlerRank</key><string>Alternate</string>
    </dict>
  </array>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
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
