use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let cpp_dir = manifest_dir.join("cpp");

    println!("cargo:rerun-if-changed={}", cpp_dir.join("CMakeLists.txt").display());
    println!("cargo:rerun-if-changed={}", cpp_dir.join("ctag_ffi.h").display());
    println!("cargo:rerun-if-changed={}", cpp_dir.join("ctag_ffi.cpp").display());
    println!("cargo:rerun-if-changed={}", cpp_dir.join("ctag_allocator_vst.cpp").display());
    println!("cargo:rerun-if-changed={}", cpp_dir.join("ctag_sample_rom_model_vst.cpp").display());

    let dst = cmake::Config::new(&cpp_dir)
        .profile("Release")
        .build();

    println!("cargo:rustc-link-search=native={}", dst.join("lib").display());
    println!("cargo:rustc-link-lib=static=ctag_ffi");
    println!("cargo:rustc-link-lib=static=mutable");
    println!("cargo:rustc-link-lib=static=esp_dsp");

    #[cfg(target_os = "macos")]
    println!("cargo:rustc-link-lib=c++");
    #[cfg(target_os = "linux")]
    println!("cargo:rustc-link-lib=stdc++");
}
