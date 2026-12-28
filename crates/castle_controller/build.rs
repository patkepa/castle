fn main() {
    println!("cargo:rerun-if-changed=platform/controller.m");
    if matches!(
        std::env::var("CARGO_CFG_TARGET_OS").as_deref(),
        Ok("ios" | "macos")
    ) {
        println!("cargo:rustc-link-lib=framework=GameController");
        println!("cargo:rustc-link-lib=framework=Foundation");
        cc::Build::new()
            .file("platform/controller.m")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("castle_controller");
    }
}
