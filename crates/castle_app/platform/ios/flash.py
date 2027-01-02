#!/usr/bin/env python3
import argparse
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[4]
TARGET_DIR = ROOT / "target"
RUST_TARGET = "aarch64-apple-ios"
MINIMUM_OS = "26.0"
FAMILIES = {
    "mobile": ("iPhone", 1, "app.castle.iphone"),
    "tablet": ("iPad", 2, "app.castle.ipad"),
}


def run(*args, **kwargs):
    return subprocess.run(args, cwd=ROOT, check=True, **kwargs)


def choose_device(devices):
    print("Choose a device for Castle:")
    for index, device in enumerate(devices, 1):
        hardware = device["hardwareProperties"]
        connection = device["connectionProperties"]
        transport = connection.get("transportType", "unknown")
        print(f'  {index}. {device["deviceProperties"]["name"]} '
              f'({hardware["deviceType"]}, {transport}, {hardware["udid"]})')
    while True:
        try:
            choice = input("Device number (q to cancel): ").strip()
        except (EOFError, KeyboardInterrupt):
            raise SystemExit("Cancelled. Use --device NAME_OR_UDID for noninteractive installs.")
        if choice.lower() == "q":
            raise SystemExit(0)
        if choice in {str(i) for i in range(1, len(devices) + 1)}:
            return devices[int(choice) - 1]
        print(f"Enter a number from 1 to {len(devices)}.")


def select_device(family, selector):
    types = [entry[0] for entry in FAMILIES.values()] if family == "auto" else [FAMILIES[family][0]]
    device_type = " or ".join(types)
    listing = run(
        "xcrun", "devicectl", "list", "devices", "--quiet", "--json-output", "-",
        stdout=subprocess.PIPE,
    )
    matches = [
        device for device in json.loads(listing.stdout)["result"]["devices"]
        if device["hardwareProperties"].get("reality") == "physical"
        and device["hardwareProperties"].get("deviceType") in types
        and (device["connectionProperties"].get("pairingState") == "paired"
             or device["connectionProperties"].get("transportType") == "wired")
    ]
    if selector:
        matches = [
            device for device in matches
            if selector.casefold() in {
                device["identifier"].casefold(),
                device["hardwareProperties"]["udid"].casefold(),
                device["deviceProperties"]["name"].casefold(),
            }
        ]
    elif family != "auto":
        wired = [
            device for device in matches
            if device["connectionProperties"].get("transportType") == "wired"
        ]
        matches = wired or matches

    if not matches:
        suffix = f" matching {selector!r}" if selector else ""
        raise ValueError(f"No physical {device_type}{suffix} found. Connect and unlock it.")
    if family == "auto" and not selector:
        return choose_device(matches)
    if len(matches) > 1:
        choices = ", ".join(
            f'{device["deviceProperties"]["name"]} ({device["hardwareProperties"]["udid"]})'
            for device in matches
        )
        raise ValueError(f"Multiple {device_type} devices match. Use --device with one of {choices}")
    return matches[0]


def signing_team(explicit_team):
    if explicit_team:
        teams = {explicit_team}
    else:
        preferences = run(
            "defaults", "export", "com.apple.dt.Xcode", "-",
            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )
        accounts = plistlib.loads(preferences.stdout).get("IDEProvisioningTeamByIdentifier", {})
        teams = {team["teamID"] for entries in accounts.values() for team in entries}
    if len(teams) != 1:
        raise ValueError("Select your Apple Developer team with --team or sign in to Xcode.")
    team = teams.pop()
    if not re.fullmatch(r"[A-Z0-9]{10}", team):
        raise ValueError("The signing team must be a 10-character Apple Developer team ID.")
    return team


def prepare_project(directory, device_family, bundle_id, team, profile):
    with Path(__file__).with_name("Info.plist").open("rb") as source:
        info = plistlib.load(source)
    info.pop("UIDeviceFamily")
    info["CFBundleIdentifier"] = bundle_id
    info["CFBundleURLTypes"][0]["CFBundleURLName"] = bundle_id
    if device_family == 1:
        info["UISupportedInterfaceOrientations"].remove("UIInterfaceOrientationPortraitUpsideDown")
    with (directory / "Info.plist").open("wb") as target:
        plistlib.dump(info, target)

    (directory / "App").mkdir()
    (directory / "App/main.m").write_text("int main(void) { return 0; }\n")
    shutil.copytree(ROOT / "resources/app-icons/Assets.xcassets", directory / "App/Assets.xcassets")
    shutil.copyfile(ROOT / "examples/Library.castle", directory / "Library.castle")
    shutil.copyfile(TARGET_DIR / RUST_TARGET / profile / "castle-app", directory / "castle-app")

    # Xcode provisions and signs the app after this phase installs the Rust binary.
    project = {
        "name": "CastleDevice",
        "options": {"deploymentTarget": {"iOS": MINIMUM_OS}},
        "targets": {
            "Castle": {
                "type": "application",
                "platform": "iOS",
                "sources": ["App"],
                "settings": {"base": {
                    "PRODUCT_BUNDLE_IDENTIFIER": bundle_id,
                    "INFOPLIST_FILE": "Info.plist",
                    "ASSETCATALOG_COMPILER_APPICON_NAME": "AppIcon",
                    "EXECUTABLE_NAME": "castle-app",
                    "TARGETED_DEVICE_FAMILY": str(device_family),
                    "ENABLE_DEBUG_DYLIB": "NO",
                    "ENABLE_USER_SCRIPT_SANDBOXING": "NO",
                    "DEVELOPMENT_TEAM": team,
                    "CODE_SIGN_STYLE": "Automatic",
                }},
                "postBuildScripts": [{
                    "name": "Package Castle GPUI",
                    "basedOnDependencyAnalysis": False,
                    "script": (
                        'set -eu\n'
                        'cp "$SRCROOT/castle-app" "$TARGET_BUILD_DIR/$EXECUTABLE_PATH"\n'
                        'cp "$SRCROOT/Library.castle" '
                        '"$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH/"\n'
                    ),
                }],
            },
        },
    }
    spec = directory / "project.json"
    spec.write_text(json.dumps(project))
    run("xcodegen", "generate", "--spec", spec)


def flash(args):
    if sys.platform != "darwin" or shutil.which("xcodegen") is None:
        raise ValueError("Flashing requires macOS with Xcode and XcodeGen (brew install xcodegen).")
    # Command Line Tools alone lack devicectl. Respect custom Xcode selections.
    xcode = Path("/Applications/Xcode.app/Contents/Developer")
    if "DEVELOPER_DIR" not in os.environ and xcode.is_dir():
        selected = run("xcode-select", "-p", stdout=subprocess.PIPE, text=True)
        if selected.stdout.strip() == "/Library/Developer/CommandLineTools":
            os.environ["DEVELOPER_DIR"] = str(xcode)
    device = select_device(args.family, args.device)
    device_type = device["hardwareProperties"]["deviceType"]
    _, device_family, bundle_id = next(entry for entry in FAMILIES.values() if entry[0] == device_type)
    team = signing_team(args.team)
    udid = device["hardwareProperties"]["udid"]
    name = device["deviceProperties"]["name"]
    print(f"Building Castle for {name} ({device_type})", flush=True)
    if device["connectionProperties"].get("pairingState") != "paired":
        run("xcrun", "devicectl", "manage", "pair", "--device", udid, "--timeout", "40")

    # An unoptimized build lays out and paints each frame several times more
    # slowly, which shows on the device as stutter while scrolling and sliding.
    profile = "debug" if args.debug else "release"
    run(
        sys.executable, ROOT / "scripts/agent_cargo.py", "build", "--locked",
        "--target-dir", TARGET_DIR, "--target", RUST_TARGET, "--package", "castle-app",
        "--bin", "castle-app", *([] if args.debug else ["--release"]),
        env=dict(os.environ, IPHONEOS_DEPLOYMENT_TARGET=MINIMUM_OS,
                 CARGO_PROFILE_DEV_DEBUG="0", CARGO_PROFILE_DEV_INCREMENTAL="false"),
    )
    with tempfile.TemporaryDirectory(prefix="castle-ios-") as workspace:
        directory = Path(workspace)
        prepare_project(directory, device_family, bundle_id, team, profile)
        run(
            "xcodebuild", "-project", directory / "CastleDevice.xcodeproj",
            "-scheme", "Castle", "-configuration", "Debug", "-destination", f"id={udid}",
            "-derivedDataPath", directory / "build", "-allowProvisioningUpdates",
            "-allowProvisioningDeviceRegistration", "-quiet", "build",
        )
        app = directory / "build/Build/Products/Debug-iphoneos/Castle.app"
        run("codesign", "--verify", "--strict", app)
        run("xcrun", "devicectl", "device", "install", "app", "--device", udid, app)
        run("xcrun", "devicectl", "device", "process", "launch", "--device", udid, bundle_id)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Install Castle on a physical iPhone or iPad.")
    parser.add_argument("family", choices=["auto", *FAMILIES])
    parser.add_argument("--device", help="device name or UDID")
    parser.add_argument("--team", help="Apple Developer team ID")
    parser.add_argument("--debug", action="store_true",
                        help="install an unoptimized build, which compiles faster")
    try:
        flash(parser.parse_args())
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(f"Castle iOS install failed: {error}")
