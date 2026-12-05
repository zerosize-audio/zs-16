fn main() {
    // `cfg!(target_os)` in a build script describes the host; the target comes from Cargo.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    println!("cargo:rerun-if-changed=macos/tbd16_nsview.m");
    cc::Build::new()
        .file("macos/tbd16_nsview.m")
        .flag("-fobjc-arc")
        .compile("tbd16_nsview");
    println!("cargo:rustc-link-lib=framework=Cocoa");
    println!("cargo:rustc-link-lib=framework=QuartzCore");
    println!("cargo:rustc-link-lib=framework=CoreGraphics");
}
