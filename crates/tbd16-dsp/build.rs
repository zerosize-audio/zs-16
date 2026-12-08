use std::path::{Path, PathBuf};

const SUBMODULE_HINT: &str = "run `git submodule update --init --recursive` in the workspace root";

/// Upstream directories whose contents are compiled (see cpp/CMakeLists.txt).
const VENDOR_SOURCE_DIRS: &[&str] = &[
    "components/ctagSoundProcessor",
    "components/rapidjson",
    "components/mutable/eurorack/plaits",
    "components/mutable/eurorack/rings",
    "components/mutable/eurorack/tides2",
    "components/mutable/eurorack/clouds",
    "components/mutable/eurorack/braids",
    "components/mutable/eurorack/stmlib",
    "components/moog/MoogLadders/src",
    "simulator/esp-dsp/modules",
    "simulator/fake-idf",
];

/// Nested git submodules of vendor/ctag-tbd that the build needs.
const REQUIRED_SUBMODULES: &[&str] = &[
    "components/mutable/eurorack",
    "components/moog/MoogLadders",
    "simulator/esp-dsp",
];

fn dir_is_non_empty(p: &Path) -> bool {
    std::fs::read_dir(p)
        .map(|mut entries| entries.next().is_some())
        .unwrap_or(false)
}

fn check_vendor_tree(vendor: &Path) {
    if !dir_is_non_empty(vendor) || !vendor.join("components/ctagSoundProcessor").is_dir() {
        panic!(
            "vendor/ctag-tbd is missing or empty ({}) — {SUBMODULE_HINT}",
            vendor.display()
        );
    }
    for sub in REQUIRED_SUBMODULES {
        let p = vendor.join(sub);
        if !dir_is_non_empty(&p) {
            panic!(
                "vendor/ctag-tbd/{sub} is missing or empty ({}) — {SUBMODULE_HINT}",
                p.display()
            );
        }
    }
}

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let cpp_dir = manifest_dir.join("cpp");
    let vendor_dir = manifest_dir.join("../../vendor/ctag-tbd");

    for f in [
        "CMakeLists.txt",
        "ctag_ffi.h",
        "ctag_ffi.cpp",
        "ctag_vst_internal.h",
        "ctag_allocator_vst.cpp",
        "ctag_sample_rom_model_vst.cpp",
        "ctag_data_model_base_vst.cpp",
        "win",
    ] {
        println!("cargo:rerun-if-changed={}", cpp_dir.join(f).display());
    }

    // A failed check panics, and cargo always re-runs a build script whose last run failed.
    check_vendor_tree(&vendor_dir);

    for sub in VENDOR_SOURCE_DIRS {
        let p = vendor_dir.join(sub);
        if p.exists() {
            println!("cargo:rerun-if-changed={}", p.display());
        }
    }

    // Use the *target* platform (build scripts are compiled for the host).
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    let mut config = cmake::Config::new(&cpp_dir);
    config.define("CTAG_ROOT", &vendor_dir).profile("Release");
    println!("cargo:rerun-if-env-changed=CMAKE_GENERATOR");
    if target_env == "msvc" && std::env::var_os("CMAKE_GENERATOR").is_none() {
        // The upstream DSP code is written for GCC and Clang (`__attribute__`, VLAs, template
        // quirks) and does not compile with cl.exe. clang-cl accepts it and still produces
        // MSVC-ABI objects. Needs the "C++ Clang tools for Windows" Visual Studio component.
        // Set CMAKE_GENERATOR (e.g. to Ninja with CC/CXX=clang-cl) to choose another setup.
        config.generator_toolset("ClangCL");
    }
    let dst = config.build();

    println!(
        "cargo:rustc-link-search=native={}",
        dst.join("lib").display()
    );
    println!("cargo:rustc-link-lib=static=ctag_ffi");
    println!("cargo:rustc-link-lib=static=mutable");
    println!("cargo:rustc-link-lib=static=esp_dsp");

    match target_os.as_str() {
        "macos" | "ios" | "freebsd" => println!("cargo:rustc-link-lib=c++"),
        // MSVC links its C++ runtime automatically.
        "windows" if target_env == "msvc" => {}
        _ => println!("cargo:rustc-link-lib=stdc++"),
    }
}
