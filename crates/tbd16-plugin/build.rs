fn main() {
    #[cfg(target_os = "macos")]
    {
        println!("cargo:rerun-if-changed=macos/tbd16_nsview.m");
        cc::Build::new()
            .file("macos/tbd16_nsview.m")
            .flag("-fobjc-arc")
            .compile("tbd16_nsview");
        println!("cargo:rustc-link-lib=framework=Cocoa");
        println!("cargo:rustc-link-lib=framework=QuartzCore");
        println!("cargo:rustc-link-lib=framework=CoreGraphics");
    }
}
