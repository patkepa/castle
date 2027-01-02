fn main() {
    if matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("ios" | "macos")
    ) {
        build_swift();
        println!("cargo:rerun-if-changed=platform/calendars.m");
        println!("cargo:rustc-link-lib=framework=EventKit");
        let mut calendars = cc::Build::new();
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
            calendars.flag("-mmacosx-version-min=13.0");
        }
        calendars
            .file("platform/calendars.m")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("castle_calendars");
        println!("cargo:rerun-if-changed=platform/ink_text.m");
        println!("cargo:rustc-link-lib=framework=Vision");
        cc::Build::new()
            .file("platform/ink_text.m")
            .flag("-fobjc-arc")
            .compile("castle_ink_text");
        println!("cargo:rerun-if-changed=platform/task_notifications.m");
        println!("cargo:rustc-link-lib=framework=UserNotifications");
        cc::Build::new()
            .file("platform/task_notifications.m")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("castle_task_notifications");
    }
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("ios") => {
            let sources = [
                "platform/ios/app_swipe.m",
                "platform/ios/canvas_magnify.m",
                "platform/ios/haptics.m",
                "platform/ios/system_events.m",
            ];
            for source in sources {
                println!("cargo:rerun-if-changed={source}");
            }
            println!("cargo:rustc-link-lib=framework=UIKit");
            println!("cargo:rustc-link-lib=framework=Network");
            cc::Build::new()
                .files(sources)
                .flag("-fobjc-arc")
                .compile("castle_app_platform");
            return;
        }
        Ok("macos") => {}
        _ => return,
    }
    // Rust's default macOS deployment target can leave Swift Concurrency
    // linked as @rpath/libswift_Concurrency.dylib for the dictation bridge.
    println!("cargo:rustc-link-arg-bin=castle-app=-Wl,-rpath,/usr/lib/swift");
    // Also supply the usage descriptions to unbundled `cargo xtask dev` builds.
    println!("cargo:rerun-if-changed=platform/macos/dictation.plist");
    println!(
        "cargo:rustc-link-arg-bin=castle-app=-Wl,-sectcreate,__TEXT,__info_plist,{}/platform/macos/dictation.plist",
        env!("CARGO_MANIFEST_DIR")
    );
    let sources = [
        "platform/macos/app_icon.m",
        "platform/macos/keyboard_focus.m",
        "platform/macos/steam_controller.m",
        "platform/macos/canvas_magnify.m",
        "platform/macos/canvas_browser.m",
        "platform/macos/canvas_web_preview.m",
        "platform/macos/media_playback.m",
        "platform/macos/playlist_web_player.m",
    ];
    for source in sources {
        println!("cargo:rerun-if-changed={source}");
    }
    for framework in [
        "AppKit",
        "IOKit",
        "WebKit",
        "AVFoundation",
        "CoreMedia",
        "CoreVideo",
        "QuartzCore",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
    cc::Build::new()
        .files(sources)
        .flag("-fobjc-arc")
        .compile("castle_app_platform");
}

fn build_swift() {
    use std::{env, path::PathBuf, process::Command};

    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        arch => panic!("unsupported Apple architecture: {arch}"),
    };
    let (sdk, platform) = match env::var("TARGET").unwrap().as_str() {
        target if target.ends_with("-darwin") => ("macosx", "macosx13.0"),
        "x86_64-apple-ios" | "aarch64-apple-ios-sim" => ("iphonesimulator", "ios26.0-simulator"),
        _ => ("iphoneos", "ios26.0"),
    };
    // A standalone Command Line Tools installation may not include a matching
    // Swift SDK. Prefer the full toolchain when it is installed.
    let xcode = std::path::Path::new("/Applications/Xcode.app/Contents/Developer");
    let xcrun = |args: &[&str], full: bool| {
        let mut command = Command::new("xcrun");
        if full
            && env::var_os("DEVELOPER_DIR").is_none()
            && xcode.is_dir()
            && Command::new("xcode-select")
                .arg("-p")
                .output()
                .is_ok_and(|o| o.stdout.starts_with(b"/Library/Developer/CommandLineTools"))
        {
            command.env("DEVELOPER_DIR", xcode);
        }
        let out = command.args(["--sdk", sdk]).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    let swift = PathBuf::from(xcrun(&["--find", "swiftc"], true));
    let sdk_root = xcrun(&["--show-sdk-path"], true);
    // The Rust linker must read the .tbd stubs from its own SDK.
    let link_sdk = xcrun(&["--show-sdk-path"], false);
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let object = out.join("castle_swift.o");
    let mut sources = vec!["platform/dictation.swift"];
    if sdk != "macosx" {
        sources.push("platform/ios/pairing_scanner.swift");
        println!("cargo:rustc-link-lib=framework=VisionKit");
    }
    for source in &sources {
        println!("cargo:rerun-if-changed={source}");
    }
    println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");
    let status = Command::new(&swift)
        .args([
            "-parse-as-library",
            "-O",
            "-target",
            &format!("{arch}-apple-{platform}"),
            "-sdk",
            &sdk_root,
        ])
        .arg("-module-cache-path")
        .arg(out.join("swift-cache"))
        .args(["-emit-object", "-whole-module-optimization"])
        .args(sources)
        .arg("-o")
        .arg(&object)
        .status()
        .unwrap();
    assert!(
        status.success(),
        "Castle’s Swift bridges require Xcode 26 or newer"
    );
    cc::Build::new().object(object).compile("castle_swift");
    let lib = swift
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("lib/swift")
        .join(sdk);
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-search=native={link_sdk}/usr/lib/swift");
    println!("cargo:rustc-link-lib=framework=Speech");
    println!("cargo:rustc-link-lib=framework=AVFoundation");
}
