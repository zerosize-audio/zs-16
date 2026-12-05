use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() -> nih_plug_xtask::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|s| s.as_str()) == Some("bundle-all") {
        bundle_all().map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
        return Ok(());
    }
    nih_plug_xtask::main()
}

fn bundle_all() -> Result<(), Box<dyn std::error::Error>> {
    let ws_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace root")
        .to_path_buf();

    println!("==> [1/4] Bundling VST3 & CLAP via nih_plug_xtask (release)...");
    let status = Command::new("cargo")
        .current_dir(&ws_root)
        .args(["run", "-p", "xtask", "--", "bundle", "tbd16-plugin", "--release"])
        .status()?;
    if !status.success() {
        return Err("nih_plug_xtask bundle failed".into());
    }

    println!("==> [2/4] Building Standalone binary (release)...");
    let status = Command::new("cargo")
        .current_dir(&ws_root)
        .args(["build", "--release", "--bin", "tbd16-standalone"])
        .status()?;
    if !status.success() {
        return Err("standalone release build failed".into());
    }

    let bundled_dir = ws_root.join("target/bundled");
    let vst3_bundle = bundled_dir.join("ZS-16.vst3");
    let clap_bundle = bundled_dir.join("ZS-16.clap");
    let au_bundle = bundled_dir.join("ZS-16.component");

    #[cfg(target_os = "macos")]
    {
        println!("==> [3/4] Assembling macOS Audio Unit v2 bundle (ZS-16.component)...");
        let dylib_src = ws_root.join("target/release/libtbd16_plugin.dylib");
        if !dylib_src.exists() {
            return Err(format!("Missing release dylib: {}", dylib_src.display()).into());
        }
        if au_bundle.exists() {
            fs::remove_dir_all(&au_bundle)?;
        }
        let macos_dir = au_bundle.join("Contents/MacOS");
        let res_dir = au_bundle.join("Contents/Resources");
        fs::create_dir_all(&macos_dir)?;
        fs::create_dir_all(&res_dir)?;
        fs::copy(&dylib_src, macos_dir.join("ZS-16"))?;
        fs::write(au_bundle.join("Contents/PkgInfo"), "BNDL????")?;
        fs::write(au_bundle.join("Contents/Info.plist"), AUV2_INFO_PLIST)?;
    }

    println!("==> [4/4] Embedding factory SD-card assets & sample-rom.tbd + codesigning...");
    let sd_src = ws_root.join("vendor/ctag-tbd/sdcard_image");
    let srom_src = ws_root.join("vendor/ctag-tbd/tools/sample-tools/sample-rom.tbd");

    for bundle in [&vst3_bundle, &clap_bundle, &au_bundle] {
        if !bundle.exists() {
            continue;
        }
        let res_dir = bundle.join("Contents/Resources");
        fs::create_dir_all(&res_dir)?;
        if sd_src.exists() {
            let sd_dst = res_dir.join("sdcard_image");
            fs::create_dir_all(&sd_dst)?;
            for entry in fs::read_dir(&sd_src)? {
                let entry = entry?;
                // sdcard_image/www is dadamachines' proprietary WebUI, not GPL: never redistribute it.
                if entry.file_name() == "www" {
                    continue;
                }
                let dst = sd_dst.join(entry.file_name());
                if entry.file_type()?.is_dir() {
                    copy_dir_recursive(&entry.path(), &dst)?;
                } else {
                    fs::copy(entry.path(), dst)?;
                }
            }
        }
        if srom_src.exists() {
            fs::copy(&srom_src, res_dir.join("sample-rom.tbd"))?;
        }
        #[cfg(target_os = "macos")]
        {
            let _ = Command::new("codesign")
                .args(["--force", "--deep", "--sign", "-"])
                .arg(bundle)
                .status();
        }
    }

    // Copy standalone binary into target/bundled/ for convenience
    let standalone_src = ws_root.join("target/release/tbd16-standalone");
    if standalone_src.exists() {
        fs::copy(&standalone_src, bundled_dir.join("tbd16-standalone"))?;
    }

    println!("\nAll ZS-16 bundles ready in {}:", bundled_dir.display());
    println!("  - {}", vst3_bundle.display());
    println!("  - {}", clap_bundle.display());
    println!("  - {}", au_bundle.display());
    println!("  - {}", bundled_dir.join("tbd16-standalone").display());
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &dst_path)?;
        } else {
            fs::copy(entry.path(), dst_path)?;
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
const AUV2_INFO_PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>English</string>
    <key>CFBundleExecutable</key>
    <string>ZS-16</string>
    <key>CFBundleIdentifier</key>
    <string>com.zerosize-audio.zs16.au</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>ZS-16</string>
    <key>CFBundlePackageType</key>
    <string>BNDL</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1.0</string>
    <key>CFBundleSignature</key>
    <string>????</string>
    <key>CFBundleVersion</key>
    <string>0.1.0</string>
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
            <string>zerosize-audio: ZS-16</string>
            <key>sandboxSafe</key>
            <true/>
            <key>subtype</key>
            <string>ZS16</string>
            <key>type</key>
            <string>aumu</string>
            <key>version</key>
            <integer>65536</integer>
        </dict>
    </array>
</dict>
</plist>
"#;
