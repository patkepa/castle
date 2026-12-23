fn main() {
    if matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("ios" | "macos")
    ) {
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
            let sources = ["platform/ios/canvas_magnify.m", "platform/ios/haptics.m"];
            for source in sources {
                println!("cargo:rerun-if-changed={source}");
            }
            println!("cargo:rustc-link-lib=framework=UIKit");
            cc::Build::new()
                .files(sources)
                .flag("-fobjc-arc")
                .compile("castle_app_platform");
            return;
        }
        Ok("macos") => {}
        _ => return,
    }
    let sources = [
        "platform/macos/app_icon.m",
        "platform/macos/canvas_magnify.m",
        "platform/macos/canvas_browser.m",
        "platform/macos/canvas_web_preview.m",
        "platform/macos/external_chat_prompt.m",
        "platform/macos/media_playback.m",
        "platform/macos/playlist_web_player.m",
    ];
    for source in sources {
        println!("cargo:rerun-if-changed={source}");
    }
    for framework in [
        "AppKit",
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
