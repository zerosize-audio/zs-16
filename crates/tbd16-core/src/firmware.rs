use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// Largest firmware image (.uf2 / .bin) that will be read.
pub const MAX_FIRMWARE_BYTES: u64 = 64 * 1024 * 1024;
/// Largest JSON manifest/preset/project file that will be read.
pub const MAX_JSON_BYTES: u64 = 8 * 1024 * 1024;

/// Reads `path` fully, failing if it is larger than `cap` bytes.
pub(crate) fn read_capped(path: &Path, cap: u64, what: &str) -> Result<Vec<u8>, String> {
    let len = std::fs::metadata(path)
        .map_err(|e| format!("Failed to read {what}: {e}"))?
        .len();
    if len > cap {
        return Err(format!(
            "{what} too large ({} MB > {} MB)",
            len / (1024 * 1024),
            cap / (1024 * 1024)
        ));
    }
    let f = std::fs::File::open(path).map_err(|e| format!("Failed to read {what}: {e}"))?;
    let mut buf = Vec::with_capacity(len as usize);
    f.take(cap + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Failed to read {what}: {e}"))?;
    if buf.len() as u64 > cap {
        return Err(format!("{what} too large"));
    }
    Ok(buf)
}

/// Reads at most the first `n` bytes of `path` (for magic-number sniffing).
fn read_header(path: &Path, n: u64) -> Result<Vec<u8>, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut buf = Vec::with_capacity(n as usize);
    f.take(n).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

/// Resolves a path referenced by a firmware manifest relative to the manifest's folder.
///
/// Only relative paths made of normal components are accepted (no absolute paths, drive
/// prefixes or `..`), and the canonicalized result must stay inside the canonicalized folder
/// (so symlinks cannot escape it either). The target must exist.
pub fn resolve_manifest_relative_path(base_dir: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel_path = Path::new(rel);
    if rel.is_empty()
        || !rel_path
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(format!(
            "Manifest path '{rel}' must be relative and stay inside its folder"
        ));
    }
    let base = base_dir
        .canonicalize()
        .map_err(|e| format!("Manifest folder not accessible: {e}"))?;
    let full = base
        .join(rel_path)
        .canonicalize()
        .map_err(|e| format!("Manifest path '{rel}' not found: {e}"))?;
    if !full.starts_with(&base) {
        return Err(format!("Manifest path '{rel}' escapes the manifest folder"));
    }
    Ok(full)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FirmwareKind {
    BuiltInGrooveBox,
    BuiltInCtagPlugin(String),
    ExternalDylib(PathBuf),
    Uf2Binary {
        path: PathBuf,
        family: String,
        blocks: usize,
        payload_bytes: usize,
        base_addr: u32,
    },
    Esp32Bin {
        path: PathBuf,
        project_name: String,
        version: String,
        idf_version: String,
        size_bytes: usize,
    },
    JsonBundle {
        path: PathBuf,
        bundle_type: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FirmwareInfo {
    pub name: String,
    pub version: String,
    pub kind: FirmwareKind,
    pub sample_rom_name: String,
    pub sample_rom_bytes: usize,
    pub active_plugin_id: String,
    pub notes: String,
}

impl Default for FirmwareInfo {
    fn default() -> Self {
        Self {
            name: "GrooveBoxRack".to_string(),
            version: "0.9.0-ctag".to_string(),
            kind: FirmwareKind::BuiltInGrooveBox,
            sample_rom_name: "sample-rom.tbd".to_string(),
            sample_rom_bytes: 0,
            active_plugin_id: "GrooveBoxRack".to_string(),
            notes: "Native ctag-tbd DSP + Rust RP2350 UI".to_string(),
        }
    }
}

/// Optional JSON firmware manifest format (`*.tbd-fw.json` or `manifest.json`)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FirmwareManifestJson {
    pub name: Option<String>,
    pub version: Option<String>,
    pub plugin_id: Option<String>,
    pub sample_rom: Option<String>,
    pub preset_index: Option<i32>,
    pub dylib: Option<String>,
    pub track_machines: Option<Vec<(u8, String)>>,
    pub params: Option<serde_json::Value>,
}

#[derive(Debug, Clone)]
pub enum LoadedArtifact {
    SampleRom {
        path: PathBuf,
        size_bytes: usize,
    },
    WavSample {
        path: PathBuf,
    },
    DynamicDsp {
        path: PathBuf,
    },
    Uf2Firmware {
        path: PathBuf,
        family: String,
        blocks: usize,
        payload_bytes: usize,
        base_addr: u32,
        detected_plugin: Option<String>,
    },
    Esp32Firmware {
        path: PathBuf,
        project_name: String,
        version: String,
        idf_version: String,
        size_bytes: usize,
        detected_plugin: Option<String>,
    },
    JsonManifest {
        path: PathBuf,
        manifest: FirmwareManifestJson,
    },
    JsonPreset {
        path: PathBuf,
        raw_json: String,
    },
    SdCardDir {
        path: PathBuf,
    },
}

/// Inspects any user-supplied TBD-16 firmware, sample ROM, kit/preset JSON,
/// dynamic DSP module (.dylib/.so), RP2350 .uf2, ESP32-P4 .bin, or SD card folder.
pub fn inspect_firmware_path(path: &Path) -> Result<LoadedArtifact, String> {
    if !path.exists() {
        return Err(format!("Path does not exist: {}", path.display()));
    }

    if path.is_dir() {
        if path.join("factory/synthdefinitions.json").exists()
            || path
                .join("sdcard_image/factory/synthdefinitions.json")
                .exists()
        {
            let root = if path.join("sdcard_image").exists() {
                path.join("sdcard_image")
            } else {
                path.to_path_buf()
            };
            return Ok(LoadedArtifact::SdCardDir { path: root });
        }
        return Err("Directory does not contain TBD-16 factory/synthdefinitions.json".to_string());
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    match ext.as_str() {
        "tbd" | "srom" => {
            let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
            Ok(LoadedArtifact::SampleRom {
                path: path.to_path_buf(),
                size_bytes: meta.len() as usize,
            })
        }
        "wav" => Ok(LoadedArtifact::WavSample {
            path: path.to_path_buf(),
        }),
        "dylib" | "so" | "dll" => Ok(LoadedArtifact::DynamicDsp {
            path: path.to_path_buf(),
        }),
        "uf2" => parse_uf2(path),
        "bin" => parse_esp32_bin(path),
        "json" => parse_json_artifact(path),
        _ => {
            // Try sniffing magic bytes (only the header is read)
            let bytes = read_header(path, 4)?;
            if bytes.len() >= 4 && &bytes[0..4] == b"UF2\n" {
                parse_uf2(path)
            } else if !bytes.is_empty() && bytes[0] == 0xE9 {
                parse_esp32_bin(path)
            } else if bytes.first().copied() == Some(b'{') {
                parse_json_artifact(path)
            } else {
                Err(format!(
                    "Unsupported file type '.{ext}'. Supported: .tbd, .json, .uf2, .bin, .dylib/.so"
                ))
            }
        }
    }
}

fn parse_uf2(path: &Path) -> Result<LoadedArtifact, String> {
    let data = read_capped(path, MAX_FIRMWARE_BYTES, "UF2")?;
    if data.len() < 512 || !data.len().is_multiple_of(512) {
        return Err(format!(
            "Invalid UF2 size ({} bytes; must be multiple of 512)",
            data.len()
        ));
    }

    let magic0 = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let magic1 = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    let magic_end = u32::from_le_bytes([data[508], data[509], data[510], data[511]]);
    if magic0 != 0x0A32_4655 || magic1 != 0x9E5D_5157 || magic_end != 0x0AB1_6F30 {
        return Err("Invalid UF2 magic header".to_string());
    }

    let flags = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
    let base_addr = u32::from_le_bytes([data[12], data[13], data[14], data[15]]);
    let num_blocks = u32::from_le_bytes([data[24], data[25], data[26], data[27]]) as usize;
    let family_id = if (flags & 0x0000_2000) != 0 {
        u32::from_le_bytes([data[28], data[29], data[30], data[31]])
    } else {
        0
    };

    let family = match family_id {
        0xE48B_FF59 => "RP2350-ARM-S".to_string(),
        0xE48B_FF5A => "RP2350-RISCV".to_string(),
        0xE48B_FF5B => "RP2350-ARM-NS".to_string(),
        0xE48B_FF56 => "RP2040".to_string(),
        0xE48B_FF57 => "RP2350-ABS".to_string(),
        0 => "Generic-UF2".to_string(),
        other => format!("0x{other:08X}"),
    };

    let mut payload_bytes = 0usize;
    let mut payload_all = Vec::new();
    for chunk in data.as_chunks::<512>().0 {
        let p_sz = u32::from_le_bytes([chunk[16], chunk[17], chunk[18], chunk[19]]) as usize;
        let clamped = p_sz.min(476);
        payload_bytes += clamped;
        if payload_all.len() < 262_144 {
            payload_all.extend_from_slice(&chunk[32..32 + clamped]);
        }
    }

    let detected_plugin = sniff_ctag_plugin_name(&payload_all);

    Ok(LoadedArtifact::Uf2Firmware {
        path: path.to_path_buf(),
        family,
        blocks: num_blocks.max(data.len() / 512),
        payload_bytes,
        base_addr,
        detected_plugin,
    })
}

fn parse_esp32_bin(path: &Path) -> Result<LoadedArtifact, String> {
    let data = read_capped(path, MAX_FIRMWARE_BYTES, ".bin")?;
    if data.len() < 32 {
        return Err("Binary file too small to be ESP32-P4 firmware".to_string());
    }

    // Search for esp_app_desc_t magic 0xABCD5432 (little-endian: 32 54 CD AB)
    let mut project_name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ESP32-P4-FW")
        .to_string();
    let mut version = "unknown".to_string();
    let mut idf_version = "ESP-IDF".to_string();

    let magic = [0x32u8, 0x54, 0xCD, 0xAB];
    if let Some(pos) = data.windows(4).position(|w| w == magic) {
        // esp_app_desc_t layout:
        // +0: magic (4), +4: secure_ver (4), +8: reserv1 (8),
        // +16: version[32], +48: project_name[32], +80: time[16], +96: date[16], +112: idf_ver[32]
        if pos + 144 <= data.len() {
            let ver_s = read_cstr(&data[pos + 16..pos + 48]);
            let proj_s = read_cstr(&data[pos + 48..pos + 80]);
            let idf_s = read_cstr(&data[pos + 112..pos + 144]);
            if !ver_s.is_empty() {
                version = ver_s;
            }
            if !proj_s.is_empty() {
                project_name = proj_s;
            }
            if !idf_s.is_empty() {
                idf_version = idf_s;
            }
        }
    }

    let detected_plugin = sniff_ctag_plugin_name(&data);

    Ok(LoadedArtifact::Esp32Firmware {
        path: path.to_path_buf(),
        project_name,
        version,
        idf_version,
        size_bytes: data.len(),
        detected_plugin,
    })
}

fn parse_json_artifact(path: &Path) -> Result<LoadedArtifact, String> {
    let bytes = read_capped(path, MAX_JSON_BYTES, "JSON")?;
    let raw = String::from_utf8(bytes).map_err(|_| "JSON is not valid UTF-8".to_string())?;
    let val: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid JSON: {e}"))?;

    if val.get("plugin_id").is_some()
        || val.get("sample_rom").is_some()
        || val.get("dylib").is_some()
        || val.get("track_machines").is_some()
    {
        let manifest: FirmwareManifestJson =
            serde_json::from_value(val).map_err(|e| format!("Invalid firmware manifest: {e}"))?;
        Ok(LoadedArtifact::JsonManifest {
            path: path.to_path_buf(),
            manifest,
        })
    } else {
        Ok(LoadedArtifact::JsonPreset {
            path: path.to_path_buf(),
            raw_json: raw,
        })
    }
}

fn read_cstr(slice: &[u8]) -> String {
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).trim().to_string()
}

fn sniff_ctag_plugin_name(data: &[u8]) -> Option<String> {
    if data
        .windows(b"GrooveBoxRack".len())
        .any(|w| w == b"GrooveBoxRack")
    {
        return Some("GrooveBoxRack".to_string());
    }
    for known in [
        "DrumRack", "MIPlaits", "MIBraids", "MIRings", "MIClouds", "TBD03",
    ] {
        if data.windows(known.len()).any(|w| w == known.as_bytes()) {
            return Some(known.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io_jobs::PreparedLoad;
    use crate::test_util::unique_temp_dir;

    #[test]
    fn manifest_paths_cannot_escape_the_manifest_folder() {
        let root = unique_temp_dir("manifest");
        let fw = root.join("fw");
        std::fs::create_dir_all(fw.join("lib")).unwrap();
        std::fs::write(fw.join("lib/ok.dylib"), b"not really a dylib").unwrap();
        std::fs::write(root.join("evil.dylib"), b"outside").unwrap();

        assert!(resolve_manifest_relative_path(&fw, "lib/ok.dylib").is_ok());
        assert!(resolve_manifest_relative_path(&fw, "./lib/ok.dylib").is_ok());
        for bad in [
            "../evil.dylib",
            "lib/../../evil.dylib",
            "",
            root.join("evil.dylib").to_str().unwrap(),
        ] {
            assert!(
                resolve_manifest_relative_path(&fw, bad).is_err(),
                "accepted {bad:?}"
            );
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("evil.dylib"), fw.join("link.dylib")).unwrap();
            let err = resolve_manifest_relative_path(&fw, "link.dylib").unwrap_err();
            assert!(err.contains("escapes"), "{err}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn manifest_with_traversing_dylib_is_rejected_before_loading() {
        let root = unique_temp_dir("manifest_load");
        let fw = root.join("fw");
        std::fs::create_dir_all(&fw).unwrap();
        std::fs::write(root.join("evil.dylib"), b"outside").unwrap();
        let manifest = fw.join("firmware.json");
        std::fs::write(&manifest, br#"{"name":"x","dylib":"../evil.dylib"}"#).unwrap();
        let err = PreparedLoad::prepare(&manifest).unwrap_err();
        assert!(err.contains("inside its folder"), "{err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn oversized_firmware_json_is_rejected() {
        let root = unique_temp_dir("big_json");
        let p = root.join("huge.json");
        let f = std::fs::File::create(&p).unwrap();
        f.set_len(MAX_JSON_BYTES + 1).unwrap();
        assert!(inspect_firmware_path(&p).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// One 512-byte UF2 block carrying `payload` (at most 476 bytes).
    fn uf2_block(flags: u32, family: u32, n_blocks: u32, payload: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 512];
        b[0..4].copy_from_slice(&0x0A32_4655u32.to_le_bytes());
        b[4..8].copy_from_slice(&0x9E5D_5157u32.to_le_bytes());
        b[8..12].copy_from_slice(&flags.to_le_bytes());
        b[12..16].copy_from_slice(&0x1000_0000u32.to_le_bytes());
        b[16..20].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        b[24..28].copy_from_slice(&n_blocks.to_le_bytes());
        b[28..32].copy_from_slice(&family.to_le_bytes());
        b[32..32 + payload.len()].copy_from_slice(payload);
        b[508..512].copy_from_slice(&0x0AB1_6F30u32.to_le_bytes());
        b
    }

    /// An ESP32 image with an app descriptor (version, project, IDF version) and `extra` after it.
    fn esp32_image(extra: &[u8]) -> Vec<u8> {
        let mut d = vec![0xE9u8, 0, 0, 0];
        d.resize(64, 0);
        let pos = d.len();
        d.resize(pos + 144, 0);
        d[pos..pos + 4].copy_from_slice(&[0x32, 0x54, 0xCD, 0xAB]);
        d[pos + 16..pos + 21].copy_from_slice(b"1.2.3");
        d[pos + 48..pos + 55].copy_from_slice(b"tbd-p4 ");
        d[pos + 112..pos + 119].copy_from_slice(b"v5.4.1\0");
        d.extend_from_slice(extra);
        d
    }

    #[test]
    fn every_artifact_kind_is_recognised() {
        let root = unique_temp_dir("artifacts");
        let w = |name: &str, bytes: &[u8]| {
            let p = root.join(name);
            std::fs::write(&p, bytes).unwrap();
            p
        };

        let p = w("kit.tbd", &[1, 2, 3]);
        assert!(matches!(
            inspect_firmware_path(&p),
            Ok(LoadedArtifact::SampleRom { size_bytes: 3, .. })
        ));
        assert!(matches!(
            inspect_firmware_path(&w("a.srom", b"")),
            Ok(LoadedArtifact::SampleRom { .. })
        ));
        assert!(matches!(
            inspect_firmware_path(&w("Kick.WAV", b"RIFF")),
            Ok(LoadedArtifact::WavSample { .. })
        ));
        for ext in ["dylib", "so", "dll"] {
            assert!(matches!(
                inspect_firmware_path(&w(&format!("dsp.{ext}"), b"x")),
                Ok(LoadedArtifact::DynamicDsp { .. })
            ));
        }

        // UF2: family, block count, payload and the plugin named inside
        let mut uf2 = uf2_block(0x2000, 0xE48B_FF59, 2, b"..GrooveBoxRack..");
        uf2.extend(uf2_block(0x2000, 0xE48B_FF59, 2, &[0u8; 476]));
        match inspect_firmware_path(&w("fw.uf2", &uf2)).unwrap() {
            LoadedArtifact::Uf2Firmware {
                family,
                blocks,
                payload_bytes,
                base_addr,
                detected_plugin,
                ..
            } => {
                assert_eq!(family, "RP2350-ARM-S");
                assert_eq!(blocks, 2);
                assert_eq!(payload_bytes, 17 + 476);
                assert_eq!(base_addr, 0x1000_0000);
                assert_eq!(detected_plugin.as_deref(), Some("GrooveBoxRack"));
            }
            other => panic!("{other:?}"),
        }
        for (flags, fam, want) in [
            (0x2000, 0xE48B_FF5A, "RP2350-RISCV"),
            (0x2000, 0xE48B_FF5B, "RP2350-ARM-NS"),
            (0x2000, 0xE48B_FF56, "RP2040"),
            (0x2000, 0xE48B_FF57, "RP2350-ABS"),
            (0x2000, 0x1234_5678, "0x12345678"),
            (0, 0xE48B_FF59, "Generic-UF2"),
        ] {
            match inspect_firmware_path(&w("f.uf2", &uf2_block(flags, fam, 1, b"MIPlaits"))) {
                Ok(LoadedArtifact::Uf2Firmware {
                    family,
                    detected_plugin,
                    ..
                }) => {
                    assert_eq!(family, want);
                    assert_eq!(detected_plugin.as_deref(), Some("MIPlaits"));
                }
                other => panic!("{other:?}"),
            }
        }
        assert!(inspect_firmware_path(&w("short.uf2", &[0u8; 100])).is_err());
        let mut bad = uf2_block(0, 0, 1, b"");
        bad[0] = 0;
        let err = inspect_firmware_path(&w("bad.uf2", &bad)).unwrap_err();
        assert!(err.contains("magic"), "{err}");

        // ESP32 image with an app descriptor
        match inspect_firmware_path(&w("app.bin", &esp32_image(b"TBD03"))).unwrap() {
            LoadedArtifact::Esp32Firmware {
                project_name,
                version,
                idf_version,
                detected_plugin,
                ..
            } => {
                assert_eq!(project_name, "tbd-p4");
                assert_eq!(version, "1.2.3");
                assert_eq!(idf_version, "v5.4.1");
                assert_eq!(detected_plugin.as_deref(), Some("TBD03"));
            }
            other => panic!("{other:?}"),
        }
        // Without one: the file name and placeholders
        match inspect_firmware_path(&w("plain.bin", &[0xE9; 64])).unwrap() {
            LoadedArtifact::Esp32Firmware {
                project_name,
                version,
                detected_plugin,
                ..
            } => {
                assert_eq!(project_name, "plain");
                assert_eq!(version, "unknown");
                assert_eq!(detected_plugin, None);
            }
            other => panic!("{other:?}"),
        }
        assert!(inspect_firmware_path(&w("tiny.bin", &[0xE9; 8])).is_err());

        // JSON: a manifest when it names firmware parts, otherwise a preset
        match inspect_firmware_path(&w(
            "m.json",
            br#"{"name":"N","plugin_id":"MIRings","track_machines":[[0,"db"]]}"#,
        ))
        .unwrap()
        {
            LoadedArtifact::JsonManifest { manifest, .. } => {
                assert_eq!(manifest.plugin_id.as_deref(), Some("MIRings"));
                assert_eq!(manifest.track_machines, Some(vec![(0, "db".to_string())]));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            inspect_firmware_path(&w("p.json", br#"{"tracks":[]}"#)),
            Ok(LoadedArtifact::JsonPreset { .. })
        ));
        assert!(inspect_firmware_path(&w("broken.json", b"{nope")).is_err());
        assert!(inspect_firmware_path(&w("latin1.json", &[b'{', 0xFF, b'}'])).is_err());
        assert!(inspect_firmware_path(&w("bad_manifest.json", br#"{"plugin_id":5}"#)).is_err());

        // No or unknown extension: sniffed from the first bytes
        assert!(matches!(
            inspect_firmware_path(&w("fw_noext", &uf2_block(0, 0, 1, b""))),
            Ok(LoadedArtifact::Uf2Firmware { .. })
        ));
        assert!(matches!(
            inspect_firmware_path(&w("app.img", &esp32_image(b""))),
            Ok(LoadedArtifact::Esp32Firmware { .. })
        ));
        assert!(matches!(
            inspect_firmware_path(&w("preset.txt", br#"{"a":1}"#)),
            Ok(LoadedArtifact::JsonPreset { .. })
        ));
        let err = inspect_firmware_path(&w("notes.txt", b"hello")).unwrap_err();
        assert!(err.contains("Unsupported"), "{err}");
        assert!(inspect_firmware_path(&w("empty.xyz", b"")).is_err());

        assert!(inspect_firmware_path(&root.join("missing.tbd")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn sd_card_folders_are_found_directly_or_one_level_down() {
        let root = unique_temp_dir("sdcard_dirs");
        let direct = root.join("direct");
        std::fs::create_dir_all(direct.join("factory")).unwrap();
        std::fs::write(direct.join("factory/synthdefinitions.json"), b"{}").unwrap();
        let outer = root.join("outer");
        std::fs::create_dir_all(outer.join("sdcard_image/factory")).unwrap();
        std::fs::write(
            outer.join("sdcard_image/factory/synthdefinitions.json"),
            b"{}",
        )
        .unwrap();
        let empty = root.join("empty");
        std::fs::create_dir_all(&empty).unwrap();

        match inspect_firmware_path(&direct).unwrap() {
            LoadedArtifact::SdCardDir { path } => assert_eq!(path, direct),
            other => panic!("{other:?}"),
        }
        match inspect_firmware_path(&outer).unwrap() {
            LoadedArtifact::SdCardDir { path } => assert_eq!(path, outer.join("sdcard_image")),
            other => panic!("{other:?}"),
        }
        assert!(inspect_firmware_path(&empty).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn capped_reads_refuse_files_over_the_limit() {
        let root = unique_temp_dir("capped");
        let p = root.join("f");
        std::fs::write(&p, [7u8; 100]).unwrap();
        assert_eq!(read_capped(&p, 100, "f").unwrap().len(), 100);
        assert!(read_capped(&p, 99, "f").unwrap_err().contains("too large"));
        assert!(read_capped(&root.join("none"), 10, "f").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
