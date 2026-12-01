fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let source = "platform/macos/canvas_web_preview.m";
    println!("cargo:rerun-if-changed={source}");
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=framework=WebKit");
    cc::Build::new()
        .file(source)
        .flag("-fobjc-arc")
        .compile("castle_canvas_web_preview");
}
