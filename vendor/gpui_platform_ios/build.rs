fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("ios") {
        return;
    }
    let source = "src/ios/file_picker.m";
    println!("cargo:rerun-if-changed={source}");
    println!("cargo:rustc-link-lib=framework=UniformTypeIdentifiers");
    cc::Build::new()
        .file(source)
        .flag("-fobjc-arc")
        .flag("-fblocks")
        .compile("gpui_file_picker");
}
