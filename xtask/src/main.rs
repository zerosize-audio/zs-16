//! `cargo run -p xtask -- bundle-all` builds every plugin format and copies the factory assets
//! into each bundle. Any other command goes to `nih_plug_xtask` (`bundle`, `bundle-universal`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const PLUGIN_PACKAGE: &str = "tbd16-plugin";
const BUNDLE_NAME: &str = "ZS-16";
const STANDALONE: &str = "tbd16-standalone";

fn main() -> nih_plug_xtask::Result<()> {
    let mut args = std::env::args().skip(1).peekable();
    if args.peek().map(String::as_str) == Some("bundle-all") {
        return bundle_all().map_err(|e| std::io::Error::other(e.to_string()).into());
    }
    nih_plug_xtask::main_with_args("cargo xtask", args)
}

fn bundle_all() -> Result<()> {
    let ws_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace root")
        .to_path_buf();
    let target_dir = target_dir(&ws_root);
    let bundled_dir = target_dir.join("bundled");

    println!("==> [1/4] VST3 and CLAP (release)");
    nih_plug_xtask::main_with_args(
        "cargo xtask",
        ["bundle", PLUGIN_PACKAGE, "--release"].map(String::from),
    )
    .map_err(|e| e.to_string())?;

    println!("==> [2/4] Standalone app (release)");
    run(Command::new("cargo").current_dir(&ws_root).args([
        "build",
        "--release",
        "--bin",
        STANDALONE,
    ]))?;
    let standalone = bundled_dir.join(exe_name(STANDALONE));
    fs::copy(
        target_dir.join("release").join(exe_name(STANDALONE)),
        &standalone,
    )?;

    let mut bundles = vec![
        bundled_dir.join(format!("{BUNDLE_NAME}.vst3")),
        bundled_dir.join(format!("{BUNDLE_NAME}.clap")),
    ];
    if cfg!(target_os = "macos") {
        println!("==> [3/4] Audio Unit v2 ({BUNDLE_NAME}.component)");
        bundles.push(assemble_auv2(&target_dir, &bundled_dir)?);
    } else {
        println!("==> [3/4] Audio Unit v2: macOS only, skipped");
    }

    println!("==> [4/4] Factory assets and code signing");
    let sd_src = ws_root.join("vendor/ctag-tbd/sdcard_image");
    let rom_src = ws_root.join("vendor/ctag-tbd/tools/sample-tools/sample-rom.tbd");
    if !sd_src.is_dir() || !rom_src.is_file() {
        return Err(format!(
            "factory assets not found under {}; run `git submodule update --init --recursive`",
            ws_root.join("vendor/ctag-tbd").display()
        )
        .into());
    }
    // A loose copy next to the standalone app and the CLAP: the standalone finds assets beside its
    // executable, and a release archive of `bundled/` is then complete as it is.
    copy_sdcard_image(&sd_src, &bundled_dir.join("sdcard_image"))?;
    fs::copy(&rom_src, bundled_dir.join("sample-rom.tbd"))?;
    for bundle in &bundles {
        // Linux and Windows CLAP plugins are single files with nowhere to put assets; they fall
        // back to $TBD16_SDCARD_ROOT and the user directories.
        if !bundle.is_dir() {
            println!(
                "    {} is a single file; no assets embedded",
                bundle.display()
            );
            continue;
        }
        let res_dir = bundle.join("Contents/Resources");
        copy_sdcard_image(&sd_src, &res_dir.join("sdcard_image"))?;
        fs::copy(&rom_src, res_dir.join("sample-rom.tbd"))?;
    }
    if cfg!(target_os = "macos") {
        // Resources go in before signing: the signature seals them. Each bundle holds a single
        // binary, its main executable, so no `--deep` is needed.
        for path in bundles.iter().chain([&standalone]) {
            codesign(path)?;
        }
    }

    // The dadamachines WebUI must never ship. Fail loudly if a `www` folder slipped in anywhere.
    if let Some(www) = find_dir_named(&bundled_dir, "www")? {
        return Err(format!("{} must not be redistributed", www.display()).into());
    }

    println!("\nBundles in {}:", bundled_dir.display());
    for path in bundles.iter().chain([&standalone]) {
        println!("  {}", path.display());
    }
    println!(
        "  {} (factory assets)",
        bundled_dir.join("sdcard_image").display()
    );
    Ok(())
}

fn find_dir_named(root: &Path, name: &str) -> std::io::Result<Option<PathBuf>> {
    if !root.is_dir() {
        return Ok(None);
    }
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == name) {
                return Ok(Some(path));
            }
            if let Some(found) = find_dir_named(&path, name)? {
                return Ok(Some(found));
            }
        }
    }
    Ok(None)
}

/// Honours `CARGO_TARGET_DIR` the way Cargo does.
fn target_dir(ws_root: &Path) -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => ws_root.join(dir),
        None => ws_root.join("target"),
    }
}

fn exe_name(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{cmd:?} failed with {status}").into())
    }
}

fn assemble_auv2(target_dir: &Path, bundled_dir: &Path) -> Result<PathBuf> {
    let dylib = target_dir.join("release/libtbd16_plugin.dylib");
    if !dylib.is_file() {
        return Err(format!("missing release dylib {}", dylib.display()).into());
    }
    let bundle = bundled_dir.join(format!("{BUNDLE_NAME}.component"));
    if bundle.exists() {
        fs::remove_dir_all(&bundle)?;
    }
    let macos_dir = bundle.join("Contents/MacOS");
    fs::create_dir_all(&macos_dir)?;
    fs::copy(&dylib, macos_dir.join(BUNDLE_NAME))?;
    fs::write(bundle.join("Contents/PkgInfo"), "BNDL????")?;
    fs::write(bundle.join("Contents/Info.plist"), auv2_info_plist())?;
    Ok(bundle)
}

/// Copies the factory SD-card image, leaving out `www`: dadamachines' WebUI is proprietary and
/// not covered by the GPL, so it must not be redistributed.
fn copy_sdcard_image(src: &Path, dst: &Path) -> std::io::Result<()> {
    if dst.exists() {
        fs::remove_dir_all(dst)?;
    }
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        if entry.file_name() == "www" {
            continue;
        }
        copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
    }
    Ok(())
}

fn copy_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    if !src.is_dir() {
        return fs::copy(src, dst).map(drop);
    }
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
    }
    Ok(())
}

/// Ad-hoc signs `path`, then checks the signature.
fn codesign(path: &Path) -> Result<()> {
    run(Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(path))?;
    run(Command::new("codesign")
        .args(["--verify", "--strict"])
        .arg(path))
}

/// The AU version is the crate version packed as 0xMMMMmmpp.
fn auv2_info_plist() -> String {
    let version = env!("CARGO_PKG_VERSION");
    let mut parts = version
        .split(['.', '-', '+'])
        .map(|p| p.parse::<u32>().unwrap_or(0));
    let (major, minor, patch) = (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    );
    let packed = (major << 16) | (minor << 8) | patch;
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>English</string>
    <key>CFBundleExecutable</key>
    <string>{BUNDLE_NAME}</string>
    <key>CFBundleIdentifier</key>
    <string>com.zerosize-audio.zs16.au</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>{BUNDLE_NAME}</string>
    <key>CFBundlePackageType</key>
    <string>BNDL</string>
    <key>CFBundleShortVersionString</key>
    <string>{version}</string>
    <key>CFBundleSignature</key>
    <string>????</string>
    <key>CFBundleVersion</key>
    <string>{version}</string>
    <key>CSResourcesFileMapped</key>
    <true/>
    <key>AudioComponents</key>
    <array>
        <dict>
            <key>description</key>
            <string>16-track groovebox on the CTAG TBD DSP engine (TBD-compatible)</string>
            <key>factoryFunction</key>
            <string>GetPluginFactoryAUV2</string>
            <key>manufacturer</key>
            <string>Zrsz</string>
            <key>name</key>
            <string>zerosize-audio: {BUNDLE_NAME}</string>
            <key>sandboxSafe</key>
            <true/>
            <key>subtype</key>
            <string>ZS16</string>
            <key>type</key>
            <string>aumu</string>
            <key>version</key>
            <integer>{packed}</integer>
        </dict>
    </array>
</dict>
</plist>
"#
    )
}
