//! Loader for the TBD-16 SD-card library layout.
//! Scans `sdcard_image/{factory,user}/{macros,presets,trackdefaults,plugins,samples}` from the
//! embedded plugin bundle (or any user-mounted SD card directory) and exposes:
//! - Sound Presets per track/machine (with live auditioning)
//! - Track-Setup Kits (Default Groovebox, 14-Track Sampler, Custom Groovebox, A4 Dub Techno)
//! - Standalone CTAG Plugin Patches (100+ factory patches from `mp-*.json`)
//! - All 158 playable factory `.WAV` samples + 269 wavetables

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::synthdefs::SynthDefinitions;

#[derive(Debug, Clone)]
pub struct SoundPresetEntry {
    pub id: String,
    pub name: String,
    pub machine_id: String,
    pub group: String,
    /// Official macro gain-staging multiplier passed to `GrooveBoxRack::setTrackMachine`
    pub volmult: f32,
    /// Parameter values already scaled into `synthdefinitions.json` range (`0..=pdef.max_value()`)
    pub param_values: Vec<i32>,
    /// Optional Rompler bank/slice override
    pub sample_bank: Option<u32>,
    pub sample_slice: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct TrackKitTrackSpec {
    pub index: usize,
    pub preset_id: String,
    pub machine_id: Option<String>,
    pub sample_bank: Option<u32>,
    pub sample_slice: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct TrackKitEntry {
    pub id: String,
    pub name: String,
    pub sample_kit_file: String,
    pub sample_kit_index: i32,
    pub tracks: Vec<TrackKitTrackSpec>,
}

#[derive(Debug, Clone)]
pub struct PluginPatchEntry {
    pub name: String,
    pub params: Vec<(String, i32)>,
}

#[derive(Debug, Clone)]
pub struct SdSampleEntry {
    pub category: String,
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Default, Clone)]
pub struct SdCardLibrary {
    pub sound_presets: Vec<SoundPresetEntry>,
    pub track_kits: Vec<TrackKitEntry>,
    pub plugin_patches: HashMap<String, Vec<PluginPatchEntry>>,
    pub samples: Vec<SdSampleEntry>,
    pub machine_volmults: HashMap<String, f32>,
}

fn default_one_f32() -> f32 {
    1.0
}

fn default_one_i32() -> i32 {
    1
}

#[derive(Deserialize)]
struct RawMacroFile {
    id: String,
    #[serde(default)]
    machine: String,
    #[serde(default = "default_one_f32")]
    volmult: f32,
    #[serde(default)]
    groups: Vec<RawMacroGroup>,
    #[serde(default)]
    mapping: Vec<RawMacroMapping>,
}

#[derive(Deserialize)]
struct RawMacroGroup {
    #[serde(default)]
    parameters: Vec<RawMacroParam>,
}

#[derive(Deserialize)]
struct RawMacroParam {
    idx: Option<usize>,
    #[serde(default)]
    max: i32,
}

#[derive(Deserialize, Clone)]
struct RawMacroMapping {
    ctrl: u8,
    #[serde(rename = "type", default)]
    mapping_type: String,
    #[serde(default)]
    start: i32,
    #[serde(default)]
    add: Vec<RawMacroAdd>,
}

#[derive(Deserialize, Clone)]
struct RawMacroAdd {
    src: usize,
    #[serde(default = "default_one_i32")]
    mul: i32,
    #[serde(default = "default_one_i32")]
    div: i32,
}

struct LoadedMacro {
    machine: String,
    volmult: f32,
    max_map: HashMap<usize, i32>,
    mapping: Vec<RawMacroMapping>,
}

#[derive(Deserialize)]
struct RawPresetFile {
    id: String,
    name: String,
    #[serde(default)]
    group: String,
    #[serde(default)]
    macro_id: String,
    #[serde(rename = "macro", default)]
    macro_field: String,
    #[serde(default)]
    values: Vec<i32>,
}

#[derive(Deserialize)]
struct RawTrackDefaultFile {
    #[serde(default)]
    kit: String,
    #[serde(default)]
    tracks: Vec<RawTrackDefaultEntry>,
}

#[derive(Deserialize)]
struct RawTrackDefaultEntry {
    index: usize,
    #[serde(default)]
    preset: String,
    #[serde(rename = "sampleBank")]
    sample_bank: Option<u32>,
    #[serde(rename = "sampleSlice")]
    sample_slice: Option<u32>,
}

#[derive(Deserialize)]
struct RawPluginPatchBank {
    #[serde(default)]
    patches: Vec<RawPluginPatch>,
}

#[derive(Deserialize)]
struct RawPluginPatch {
    #[serde(default)]
    name: String,
    #[serde(default)]
    params: Vec<RawPluginPatchParam>,
}

#[derive(Deserialize)]
struct RawPluginPatchParam {
    #[serde(default)]
    id: String,
    #[serde(default)]
    current: i32,
}

impl SdCardLibrary {
    /// Official factory per-machine `volmult` fallback table (matches `factory/macros/*.json`)
    pub fn default_volmult_for_machine(machine_id: &str) -> f32 {
        match machine_id {
            "tbd" => 0.15,
            "tbdait" => 0.18,
            "pp" | "rs" => 0.20,
            "fmb" => 0.28,
            "td3" | "cl" => 0.30,
            "as" | "ds" => 0.40,
            "wtosc" => 0.50,
            "ro" => 0.70,
            "mo" => 0.90,
            _ => 1.0,
        }
    }

    pub fn volmult_for_machine(&self, machine_id: &str) -> f32 {
        self.machine_volmults
            .get(machine_id)
            .copied()
            .unwrap_or_else(|| Self::default_volmult_for_machine(machine_id))
    }

    /// Persistent per-user storage root for saved presets, kits and recorded samples.
    ///
    /// Resolution order: `$TBD16_USER_ROOT` (override, used by tests), then the platform user
    /// directory (`~/Library/Application Support/...` on macOS, `%APPDATA%` / `%USERPROFILE%` on
    /// Windows, `~/.zs-16` elsewhere), finally a per-process directory under the temp dir.
    pub fn user_storage_root() -> PathBuf {
        if let Some(root) = std::env::var_os("TBD16_USER_ROOT").filter(|v| !v.is_empty()) {
            return PathBuf::from(root);
        }
        #[cfg(target_os = "windows")]
        {
            if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
                return PathBuf::from(appdata)
                    .join("zerosize-audio")
                    .join("ZS-16")
                    .join("user");
            }
            if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
                return PathBuf::from(profile).join(".zs-16").join("user");
            }
        }
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            let h = PathBuf::from(home);
            #[cfg(target_os = "macos")]
            return h.join("Library/Application Support/zerosize-audio/ZS-16/user");
            #[cfg(not(target_os = "macos"))]
            return h.join(".zs-16/user");
        }
        std::env::temp_dir().join(format!("tbd16_user_{}", std::process::id()))
    }

    /// Inserts (or replaces by id) the entries of a finished save into the in-memory library.
    pub fn insert_saved(&mut self, item: &SavedItem) {
        let mut upsert_preset = |entry: &SoundPresetEntry| {
            if let Some(existing) = self.sound_presets.iter_mut().find(|p| p.id == entry.id) {
                *existing = entry.clone();
            } else {
                self.sound_presets.push(entry.clone());
            }
        };
        match item {
            SavedItem::Preset(entry) => upsert_preset(entry),
            SavedItem::Kit { presets, kit } => {
                for p in presets {
                    upsert_preset(p);
                }
                if let Some(existing) = self.track_kits.iter_mut().find(|k| k.id == kit.id) {
                    *existing = kit.clone();
                } else {
                    self.track_kits.push(kit.clone());
                }
            }
        }
    }

    /// Builds the in-memory entry for a user Sound Preset (no disk I/O).
    pub fn make_user_preset_entry(
        &self,
        id: &str,
        name: &str,
        machine_id: &str,
        group: &str,
        param_values: &[i32],
    ) -> SoundPresetEntry {
        SoundPresetEntry {
            id: id.to_string(),
            name: name.to_string(),
            machine_id: machine_id.to_string(),
            group: group.to_string(),
            volmult: self.volmult_for_machine(machine_id),
            param_values: param_values.to_vec(),
            sample_bank: None,
            sample_slice: None,
        }
    }

    /// Saves a user Sound Preset JSON to persistent user storage and adds it live to `self`.
    pub fn save_user_sound_preset(
        &mut self,
        id: &str,
        name: &str,
        machine_id: &str,
        group: &str,
        param_values: &[i32],
    ) -> Result<PathBuf, String> {
        let entry = self.make_user_preset_entry(id, name, machine_id, group, param_values);
        let root = Self::user_storage_root();
        let path = write_user_preset_file(&root, &entry)?;
        self.insert_saved(&SavedItem::Preset(entry));
        Ok(path)
    }

    /// Saves a full 16-track user Kit JSON to persistent user storage and adds it live to `self`.
    pub fn save_user_track_kit(
        &mut self,
        id: &str,
        name: &str,
        sample_kit_index: i32,
        tracks: &[TrackKitTrackSpec],
    ) -> Result<PathBuf, String> {
        let kit = make_user_kit_entry(id, name, sample_kit_index, tracks);
        let root = Self::user_storage_root();
        let path = write_user_kit_file(&root, &kit)?;
        self.insert_saved(&SavedItem::Kit {
            presets: Vec::new(),
            kit,
        });
        Ok(path)
    }

    pub fn load(sdcard_root: Option<&Path>, defs: &SynthDefinitions) -> Self {
        let mut lib = Self::default();
        let mut macros_by_id: HashMap<String, LoadedMacro> = HashMap::new();

        if let Some(root) = sdcard_root {
            // 1. Load all macro definitions (factory first, user overrides)
            for sub in ["factory/macros", "user/macros"] {
                let dir = root.join(sub);
                {
                    for p in list_json_files(&dir) {
                        if let Some(txt) = read_json_text(&p) {
                            if let Ok(m) = serde_json::from_str::<RawMacroFile>(&txt) {
                                let mut max_map = HashMap::new();
                                for g in &m.groups {
                                    for prm in &g.parameters {
                                        if let Some(idx) = prm.idx {
                                            max_map.insert(idx, prm.max);
                                        }
                                    }
                                }
                                let vm = if m.volmult > 0.0 && m.volmult <= 2.0 {
                                    m.volmult
                                } else {
                                    Self::default_volmult_for_machine(&m.machine)
                                };
                                if !m.machine.is_empty() {
                                    lib.machine_volmults.insert(m.machine.clone(), vm);
                                }
                                macros_by_id.insert(
                                    m.id.clone(),
                                    LoadedMacro {
                                        machine: m.machine,
                                        volmult: vm,
                                        max_map,
                                        mapping: m.mapping,
                                    },
                                );
                            }
                        }
                    }
                }
            }

            // 2. Load all Sound Presets from factory/presets and user/presets using exact macro mapping
            for sub in ["factory/presets", "user/presets"] {
                let dir = root.join(sub);
                {
                    for p in list_json_files(&dir) {
                        if let Some(txt) = read_json_text(&p) {
                            if let Ok(raw) = serde_json::from_str::<RawPresetFile>(&txt) {
                                let macro_key = if !raw.macro_field.is_empty() {
                                    raw.macro_field.as_str()
                                } else {
                                    raw.macro_id.as_str()
                                };
                                let loaded_macro = match macros_by_id.get(macro_key) {
                                    Some(lm) if !lm.machine.is_empty() => lm,
                                    _ => continue,
                                };
                                let machine_id = loaded_macro.machine.clone();
                                if let Some(mdef) = defs.machine_by_id(&machine_id) {
                                    // Start from machine defaults
                                    let mut scaled: Vec<i32> = mdef
                                        .parameters
                                        .iter()
                                        .map(|p| p.def.clamp(0, p.max_value()))
                                        .collect();

                                    if !loaded_macro.mapping.is_empty() {
                                        // Apply official macro mapping: ctrl <- start + sum(values[src] * mul / div)
                                        for map_entry in &loaded_macro.mapping {
                                            let Some((pidx, pdef)) = mdef
                                                .parameters
                                                .iter()
                                                .enumerate()
                                                .find(|(_, pd)| pd.ctrl == map_entry.ctrl)
                                            else {
                                                continue;
                                            };
                                            let mut acc: i64 = map_entry.start as i64;
                                            let mut src_max: i64 = 0;
                                            for term in &map_entry.add {
                                                if let Some(&sv) = raw.values.get(term.src) {
                                                    let div = term.div.max(1) as i64;
                                                    acc = acc.saturating_add(
                                                        (sv as i64).saturating_mul(term.mul as i64)
                                                            / div,
                                                    );
                                                    let sm = loaded_macro
                                                        .max_map
                                                        .get(&term.src)
                                                        .copied()
                                                        .unwrap_or(127)
                                                        as i64;
                                                    src_max = src_max.max(
                                                        sm.saturating_mul(term.mul as i64) / div,
                                                    );
                                                }
                                            }
                                            let pmax = pdef.max_value() as i64;
                                            let mapped = if map_entry.mapping_type == "nrpm"
                                                || pdef.param_type == "nrpm"
                                            {
                                                let denom = if src_max >= 16383 {
                                                    16383
                                                } else if src_max >= 4095 {
                                                    4095
                                                } else if src_max > 0 {
                                                    src_max
                                                } else {
                                                    16383
                                                };
                                                acc.saturating_mul(pmax) / denom
                                            } else if src_max == 1 && pmax == 127 {
                                                // Boolean switch (0 or 1 -> 0 or 127)
                                                if acc > 0 {
                                                    127
                                                } else {
                                                    0
                                                }
                                            } else if src_max > 127 && pmax == 127 {
                                                acc.saturating_mul(pmax) / src_max
                                            } else {
                                                acc
                                            };
                                            scaled[pidx] =
                                                mapped.clamp(0, pdef.max_value() as i64) as i32;
                                        }
                                    } else {
                                        for (idx, pdef) in mdef.parameters.iter().enumerate() {
                                            let pmax = pdef.max_value();
                                            let v = if let Some(&raw_v) = raw.values.get(idx) {
                                                let mmax = loaded_macro
                                                    .max_map
                                                    .get(&idx)
                                                    .copied()
                                                    .unwrap_or(pmax);
                                                if mmax > 0 && mmax != pmax {
                                                    ((raw_v as i64 * pmax as i64) / mmax as i64)
                                                        .clamp(0, pmax as i64)
                                                        as i32
                                                } else {
                                                    raw_v
                                                }
                                            } else {
                                                pdef.def
                                            };
                                            scaled[idx] = v.clamp(0, pmax);
                                        }
                                    }

                                    if machine_id == "ro" && scaled.len() > 10 && scaled[10] == 64 {
                                        scaled[10] = 96; // +1.0x natural forward playback speed
                                    }
                                    let display =
                                        if raw.name == "Default" || raw.name == "F Default" {
                                            format!("{} Default", mdef.name)
                                        } else {
                                            format!("{} {}", mdef.name, raw.name)
                                        };
                                    lib.sound_presets.push(SoundPresetEntry {
                                        id: raw.id,
                                        name: display,
                                        machine_id,
                                        group: raw.group,
                                        volmult: loaded_macro.volmult,
                                        param_values: scaled,
                                        sample_bank: None,
                                        sample_slice: None,
                                    });
                                }
                            }
                        }
                    }
                }
            }

            // 3. Load official Track-Setup Kits from factory/trackdefaults & user/trackdefaults
            for (sub, label_prefix) in [
                ("factory/trackdefaults", ""),
                ("user/trackdefaults", "User: "),
            ] {
                let dir = root.join(sub);
                {
                    for p in list_json_files(&dir) {
                        if let Some(txt) = read_json_text(&p) {
                            if let Ok(raw) = serde_json::from_str::<RawTrackDefaultFile>(&txt) {
                                let stem = p
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("kit")
                                    .to_string();
                                let pretty = match stem.as_str() {
                                    "default" => "Factory Default".to_string(),
                                    "sampler" => "14-Track Sampler".to_string(),
                                    "default-custom" => "Acid & Techno Kit".to_string(),
                                    other => format!("{label_prefix}{other}"),
                                };
                                let kit_idx = if raw.kit.contains("a4_dub") { 1 } else { 0 };
                                let tracks = raw
                                    .tracks
                                    .into_iter()
                                    .filter(|t| t.index < 16)
                                    .map(|t| TrackKitTrackSpec {
                                        index: t.index,
                                        preset_id: t.preset,
                                        machine_id: None,
                                        sample_bank: t
                                            .sample_bank
                                            .map(|b| (b as u64).min(MAX_BANK_OR_SLICE) as u32),
                                        sample_slice: t
                                            .sample_slice
                                            .map(|v| (v as u64).min(MAX_BANK_OR_SLICE) as u32),
                                    })
                                    .collect();
                                lib.track_kits.push(TrackKitEntry {
                                    id: stem,
                                    name: pretty,
                                    sample_kit_file: if raw.kit.is_empty() {
                                        "def_smp.json".to_string()
                                    } else {
                                        raw.kit
                                    },
                                    sample_kit_index: kit_idx,
                                    tracks,
                                });
                            }
                        }
                    }
                }
            }

            // 4. Load all 100+ standalone CTAG plugin factory patches from factory/plugins/mp-*.json
            for sub in ["factory/plugins", "user/plugins"] {
                let dir = root.join(sub);
                {
                    let paths = list_json_files(&dir).into_iter().filter(|p| {
                        p.file_name()
                            .and_then(|s| s.to_str())
                            .is_some_and(|s| s.starts_with("mp-"))
                    });
                    for p in paths {
                        let plugin_id = p
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or("")
                            .trim_start_matches("mp-")
                            .to_string();
                        if plugin_id.is_empty() {
                            continue;
                        }
                        if let Some(txt) = read_json_text(&p) {
                            if let Ok(bank) = serde_json::from_str::<RawPluginPatchBank>(&txt) {
                                let patches: Vec<PluginPatchEntry> = bank
                                    .patches
                                    .into_iter()
                                    .filter(|pt| !pt.name.is_empty() && pt.name != "Empty")
                                    .map(|pt| PluginPatchEntry {
                                        name: pt.name,
                                        params: pt
                                            .params
                                            .into_iter()
                                            .map(|pp| (pp.id, pp.current))
                                            .collect(),
                                    })
                                    .collect();
                                if !patches.is_empty() {
                                    lib.plugin_patches.insert(plugin_id, patches);
                                }
                            }
                        }
                    }
                }
            }

            // 5. Index all bundled factory & user WAV samples
            for (rel, cat) in [
                ("samples/factory/drums", "DRUMS"),
                ("samples/factory/a4_dub", "A4DUB"),
                ("samples/factory/other", "OTHER"),
                ("samples/factory/loops", "LOOPS"),
                ("samples/user", "USER"),
            ] {
                let dir = root.join(rel);
                collect_wavs_recursive(&dir, cat, &mut lib.samples);
            }
        }

        // 6. Also load any persistent user-saved presets, kits, and recorded samples from user_storage_root()
        let user_root = Self::user_storage_root();
        let user_presets_dir = user_root.join("presets");
        {
            for p in list_json_files(&user_presets_dir) {
                if let Some(txt) = read_json_text(&p) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
                        if let (Some(id), Some(name), Some(mid), Some(arr)) = (
                            val.get("id").and_then(|v| v.as_str()),
                            val.get("name").and_then(|v| v.as_str()),
                            val.get("machine_id").and_then(|v| v.as_str()),
                            val.get("param_values").and_then(|v| v.as_array()),
                        ) {
                            // Untrusted file: the machine must exist and every value is clamped
                            // to its parameter's range (missing values take the default).
                            let Some(mdef) = defs.machine_by_id(mid) else {
                                continue;
                            };
                            let vals: Vec<i32> = mdef
                                .parameters
                                .iter()
                                .enumerate()
                                .map(|(i, pdef)| {
                                    arr.get(i)
                                        .and_then(|v| v.as_i64())
                                        .unwrap_or(pdef.def as i64)
                                        .clamp(0, pdef.max_value() as i64)
                                        as i32
                                })
                                .collect();
                            let vm = lib.volmult_for_machine(mid);
                            let entry = SoundPresetEntry {
                                id: id.to_string(),
                                name: name.to_string(),
                                machine_id: mid.to_string(),
                                group: val
                                    .get("group")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("User")
                                    .to_string(),
                                volmult: vm,
                                param_values: vals,
                                sample_bank: None,
                                sample_slice: None,
                            };
                            if let Some(ex) = lib.sound_presets.iter_mut().find(|x| x.id == id) {
                                *ex = entry;
                            } else {
                                lib.sound_presets.push(entry);
                            }
                        }
                    }
                }
            }
        }
        let user_kits_dir = user_root.join("trackdefaults");
        {
            for p in list_json_files(&user_kits_dir) {
                if let Some(txt) = read_json_text(&p) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
                        if let (Some(id), Some(name), Some(arr)) = (
                            val.get("id").and_then(|v| v.as_str()),
                            val.get("name").and_then(|v| v.as_str()),
                            val.get("tracks").and_then(|v| v.as_array()),
                        ) {
                            let kit_file = val
                                .get("kit")
                                .and_then(|v| v.as_str())
                                .unwrap_or("def_smp.json")
                                .to_string();
                            let kit_idx = if kit_file.contains("a4_dub") { 1 } else { 0 };
                            let tracks: Vec<TrackKitTrackSpec> = arr
                                .iter()
                                .filter_map(|t| {
                                    let index = t.get("index")?.as_u64()?;
                                    if index >= 16 {
                                        return None;
                                    }
                                    Some(TrackKitTrackSpec {
                                        index: index as usize,
                                        preset_id: t
                                            .get("preset")
                                            .and_then(|v| v.as_str())
                                            .unwrap_or("")
                                            .to_string(),
                                        machine_id: t
                                            .get("machine_id")
                                            .and_then(|v| v.as_str())
                                            .map(|s| s.to_string()),
                                        sample_bank: t
                                            .get("sampleBank")
                                            .and_then(|v| v.as_u64())
                                            .map(|n| n.min(MAX_BANK_OR_SLICE) as u32),
                                        sample_slice: t
                                            .get("sampleSlice")
                                            .and_then(|v| v.as_u64())
                                            .map(|n| n.min(MAX_BANK_OR_SLICE) as u32),
                                    })
                                })
                                .collect();
                            let entry = TrackKitEntry {
                                id: id.to_string(),
                                name: name.to_string(),
                                sample_kit_file: kit_file,
                                sample_kit_index: kit_idx,
                                tracks,
                            };
                            if let Some(ex) = lib.track_kits.iter_mut().find(|x| x.id == id) {
                                *ex = entry;
                            } else {
                                lib.track_kits.push(entry);
                            }
                        }
                    }
                }
            }
        }
        collect_wavs_recursive(&user_root.join("samples"), "USER", &mut lib.samples);

        // 7. Add curated musical sound presets (including td3-p-classic & td3-p-dirty referenced by
        //    user/trackdefaults/default-custom.json!) + A4 Dub Techno & 808 Analog Kits
        lib.append_curated_presets_and_kits(defs);
        lib
    }

    fn append_curated_presets_and_kits(&mut self, defs: &SynthDefinitions) {
        let volmults = self.machine_volmults.clone();
        let mut add_preset = |id: &str,
                              name: &str,
                              machine: &str,
                              overrides_cc7: &[(usize, i32)],
                              bank: Option<u32>,
                              slice: Option<u32>| {
            if self.sound_presets.iter().any(|p| p.id == id) {
                return;
            }
            if let Some(mdef) = defs.machine_by_id(machine) {
                let mut vals: Vec<i32> = mdef
                    .parameters
                    .iter()
                    .map(|p| p.def.clamp(0, p.max_value()))
                    .collect();
                if machine == "ro" && vals.len() > 10 && vals[10] == 64 {
                    vals[10] = 96;
                }
                for &(idx, v7) in overrides_cc7 {
                    if idx < vals.len() {
                        let pdef = &mdef.parameters[idx];
                        let pmax = pdef.max_value();
                        // Scale 0..=127 musical preset value cleanly to 0..=4095 for nrpm params
                        let scaled = if pdef.param_type == "nrpm" {
                            ((v7.clamp(0, 127) as i64 * pmax as i64) / 127) as i32
                        } else {
                            v7.clamp(0, pmax)
                        };
                        vals[idx] = scaled;
                    }
                }
                if let (Some(b), Some(s)) = (bank, slice) {
                    if vals.len() >= 2 {
                        vals[0] = b as i32;
                        vals[1] = s as i32;
                    }
                }
                let vm = volmults
                    .get(machine)
                    .copied()
                    .unwrap_or_else(|| Self::default_volmult_for_machine(machine));
                self.sound_presets.push(SoundPresetEntry {
                    id: id.to_string(),
                    name: name.to_string(),
                    machine_id: machine.to_string(),
                    group: mdef.name.clone(),
                    volmult: vm,
                    param_values: vals,
                    sample_bank: bank,
                    sample_slice: slice,
                });
            }
        };

        // Kick / Drum presets (0..127 musical values, auto-scaled to 0..4095 for nrpm params)
        add_preset(
            "db-808-sub",
            "Kick 808 Sub",
            "db",
            &[(0, 26), (1, 32), (2, 86), (3, 8)],
            None,
            None,
        );
        add_preset(
            "db-techno-punch",
            "Kick Techno",
            "db",
            &[(0, 38), (1, 68), (2, 54), (3, 48)],
            None,
            None,
        );
        add_preset(
            "ab-909-drive",
            "Analog 909",
            "ab",
            &[(0, 34), (1, 62), (2, 58), (3, 24), (4, 30)],
            None,
            None,
        );
        add_preset(
            "fmb-industrial",
            "FM Industrial",
            "fmb",
            &[(0, 42), (1, 64), (2, 56), (3, 60)],
            None,
            None,
        );
        add_preset(
            "ds-crisp-trap",
            "Snare Crisp",
            "ds",
            &[(0, 64), (1, 78), (2, 34), (3, 72)],
            None,
            None,
        );
        add_preset(
            "as-808-snap",
            "Analog Snare",
            "as",
            &[(0, 44), (1, 64), (2, 46), (3, 78)],
            None,
            None,
        );
        add_preset(
            "hh1-tight",
            "Hat Tight Cls",
            "hh1",
            &[(0, 76), (1, 68), (2, 24)],
            None,
            None,
        );
        add_preset(
            "hh2-open-shimmer",
            "Hat Open Shim",
            "hh2",
            &[(0, 68), (1, 74), (2, 48)],
            None,
            None,
        );
        add_preset(
            "cl-vintage-909",
            "Clap Vintage",
            "cl",
            &[(0, 48), (1, 56), (2, 68)],
            None,
            None,
        );
        add_preset(
            "rs-wood-rim",
            "Rim Woodblock",
            "rs",
            &[(0, 52), (1, 58), (2, 44)],
            None,
            None,
        );

        // Bass / Acid / Lead / Chord presets (matches default-custom.json references!)
        add_preset(
            "td3-p-classic",
            "TBD03 Classic",
            "td3",
            &[(0, 2), (1, 24), (2, 56), (3, 38), (4, 52), (5, 44)],
            None,
            None,
        );
        add_preset(
            "td3-p-dirty",
            "TBD03 Dirty",
            "td3",
            &[
                (0, 1),
                (1, 32),
                (2, 62),
                (3, 48),
                (4, 60),
                (5, 72),
                (8, 36),
                (9, 44),
            ],
            None,
            None,
        );
        add_preset(
            "td3-sub-roller",
            "TBD03 Sub",
            "td3",
            &[(0, 0), (1, 18), (2, 58), (3, 32), (4, 38), (5, 22)],
            None,
            None,
        );
        add_preset(
            "wtosc-metal-lead",
            "WT Metal Lead",
            "wtosc",
            &[(0, 6), (1, 64), (2, 64), (3, 44)],
            None,
            None,
        );
        add_preset(
            "wtosc-glass-keys",
            "WT Glass Keys",
            "wtosc",
            &[(0, 4), (1, 48), (2, 64), (3, 68)],
            None,
            None,
        );
        add_preset(
            "tbd-pluck-bell",
            "TBDings Bell",
            "tbd",
            &[(0, 0), (1, 64), (2, 58), (3, 44), (4, 72), (5, 58)],
            None,
            None,
        );
        add_preset(
            "tbdait-fm-organ",
            "TBDaits Organ",
            "tbdait",
            &[(0, 2), (1, 64), (2, 54), (3, 60)],
            None,
            None,
        );
        add_preset(
            "pp-lush-strings",
            "PolyPad Lush",
            "pp",
            &[
                (0, 39),
                (1, 64),
                (2, 24),
                (3, 72),
                (4, 18),
                (7, 28),
                (10, 42),
            ],
            None,
            None,
        );
        add_preset(
            "pp-dub-stab",
            "PolyPad Stab",
            "pp",
            &[
                (0, 39),
                (1, 64),
                (2, 18),
                (3, 56),
                (4, 24),
                (7, 0),
                (8, 22),
                (9, 8),
                (10, 24),
            ],
            None,
            None,
        );

        // Rompler quick-bank presets
        add_preset(
            "ro-bank0-drum",
            "Romp Drum 01",
            "ro",
            &[
                (3, 127),
                (4, 127),
                (5, 0),
                (6, 32),
                (9, 64),
                (10, 96),
                (11, 64),
            ],
            Some(0),
            Some(0),
        );
        add_preset(
            "ro-bank1-perc",
            "Romp Other 01",
            "ro",
            &[
                (3, 127),
                (4, 127),
                (5, 0),
                (6, 32),
                (9, 64),
                (10, 96),
                (11, 64),
            ],
            Some(1),
            Some(0),
        );
        add_preset(
            "ro-bank2-dub",
            "Romp A4Dub 01",
            "ro",
            &[
                (3, 127),
                (4, 127),
                (5, 0),
                (6, 32),
                (9, 64),
                (10, 96),
                (11, 64),
            ],
            Some(2),
            Some(0),
        );
        add_preset(
            "ro-bank3-loop",
            "Romp Loop 01",
            "ro",
            &[
                (3, 127),
                (4, 127),
                (5, 0),
                (6, 32),
                (9, 84),
                (10, 96),
                (11, 64),
            ],
            Some(3),
            Some(0),
        );

        // Additional Full Track Kits using the factory A4 Dub kit & Analog 909/Acid setup!
        if !self.track_kits.iter().any(|k| k.id == "a4-dub-techno") {
            self.track_kits.push(TrackKitEntry {
                id: "a4-dub-techno".to_string(),
                name: "A4 Dub Techno".to_string(),
                sample_kit_file: "a4_dub.json".to_string(),
                sample_kit_index: 1,
                tracks: vec![
                    TrackKitTrackSpec {
                        index: 0,
                        preset_id: "ab-909-drive".into(),
                        machine_id: Some("ab".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 1,
                        preset_id: "ro-bank0-drum".into(),
                        machine_id: Some("ro".into()),
                        sample_bank: Some(0),
                        sample_slice: Some(1),
                    },
                    TrackKitTrackSpec {
                        index: 2,
                        preset_id: "as-808-snap".into(),
                        machine_id: Some("as".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 3,
                        preset_id: "hh2-open-shimmer".into(),
                        machine_id: Some("hh2".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 4,
                        preset_id: "rs-wood-rim".into(),
                        machine_id: Some("rs".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 5,
                        preset_id: "cl-vintage-909".into(),
                        machine_id: Some("cl".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 6,
                        preset_id: "ro-full-def".into(),
                        machine_id: Some("ro".into()),
                        sample_bank: Some(0),
                        sample_slice: Some(4),
                    },
                    TrackKitTrackSpec {
                        index: 7,
                        preset_id: "ro-full-def".into(),
                        machine_id: Some("ro".into()),
                        sample_bank: Some(1),
                        sample_slice: Some(2),
                    },
                    TrackKitTrackSpec {
                        index: 8,
                        preset_id: "td3-sub-roller".into(),
                        machine_id: Some("td3".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 9,
                        preset_id: "td3-p-dirty".into(),
                        machine_id: Some("td3".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 10,
                        preset_id: "mo-acid".into(),
                        machine_id: Some("mo".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 11,
                        preset_id: "tbd-pluck-bell".into(),
                        machine_id: Some("tbd".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 12,
                        preset_id: "ro-full-def".into(),
                        machine_id: Some("ro".into()),
                        sample_bank: Some(2),
                        sample_slice: Some(0),
                    },
                    TrackKitTrackSpec {
                        index: 13,
                        preset_id: "ro-full-def".into(),
                        machine_id: Some("ro".into()),
                        sample_bank: Some(2),
                        sample_slice: Some(5),
                    },
                    TrackKitTrackSpec {
                        index: 14,
                        preset_id: "pp-dub-stab".into(),
                        machine_id: Some("pp".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                ],
            });
        }

        if !self.track_kits.iter().any(|k| k.id == "acid-warehouse") {
            self.track_kits.push(TrackKitEntry {
                id: "acid-warehouse".to_string(),
                name: "Acid & Pluck Kit".to_string(),
                sample_kit_file: "def_smp.json".to_string(),
                sample_kit_index: 0,
                tracks: vec![
                    TrackKitTrackSpec {
                        index: 0,
                        preset_id: "db-techno-punch".into(),
                        machine_id: Some("db".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 1,
                        preset_id: "fmb-industrial".into(),
                        machine_id: Some("fmb".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 2,
                        preset_id: "ds-crisp-trap".into(),
                        machine_id: Some("ds".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 3,
                        preset_id: "hh1-tight".into(),
                        machine_id: Some("hh1".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 8,
                        preset_id: "td3-p-classic".into(),
                        machine_id: Some("td3".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 9,
                        preset_id: "td3-p-dirty".into(),
                        machine_id: Some("td3".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 10,
                        preset_id: "mo-pluck".into(),
                        machine_id: Some("mo".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 11,
                        preset_id: "tbdait-fm-organ".into(),
                        machine_id: Some("tbdait".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                    TrackKitTrackSpec {
                        index: 14,
                        preset_id: "pp-lush-strings".into(),
                        machine_id: Some("pp".into()),
                        sample_bank: None,
                        sample_slice: None,
                    },
                ],
            });
        }
    }

    /// Returns all Sound Presets compatible with the given track's available machines
    pub fn presets_for_machines<'a>(&'a self, machines: &[String]) -> Vec<&'a SoundPresetEntry> {
        self.sound_presets
            .iter()
            .filter(|p| machines.iter().any(|m| m == &p.machine_id))
            .collect()
    }

    pub fn preset_by_id(&self, id: &str) -> Option<&SoundPresetEntry> {
        // Handle slight naming alias in upstream default-custom.json ("ro-all-def" -> "ro-full-def")
        let key = if id == "ro-all-def" {
            "ro-full-def"
        } else {
            id
        };
        self.sound_presets.iter().find(|p| p.id == key)
    }
}

/// Builds the in-memory entry for a user kit (no disk I/O).
pub fn make_user_kit_entry(
    id: &str,
    name: &str,
    sample_kit_index: i32,
    tracks: &[TrackKitTrackSpec],
) -> TrackKitEntry {
    let kit_file = if sample_kit_index == 1 {
        "a4_dub.json"
    } else {
        "def_smp.json"
    };
    TrackKitEntry {
        id: id.to_string(),
        name: name.to_string(),
        sample_kit_file: kit_file.to_string(),
        sample_kit_index,
        tracks: tracks.to_vec(),
    }
}

/// Only plain file-name-safe ids are written to disk.
fn safe_file_id(id: &str) -> Result<&str, String> {
    if id.is_empty()
        || id.len() > 96
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!("Invalid user item id '{id}'"));
    }
    Ok(id)
}

/// Writes `text` to `path` via a temporary file + rename so readers never see partial files.
fn write_atomically(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("Failed to write {}: {e}", path.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Failed to write {}: {e}", path.display())
    })
}

fn write_user_preset_file(root: &Path, entry: &SoundPresetEntry) -> Result<PathBuf, String> {
    let dir = root.join("presets");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed to create user presets dir: {e}"))?;
    let path = dir.join(format!("{}.json", safe_file_id(&entry.id)?));
    let doc = serde_json::json!({
        "id": entry.id,
        "name": entry.name,
        "machine_id": entry.machine_id,
        "group": entry.group,
        "param_values": entry.param_values,
    });
    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    write_atomically(&path, &text)?;
    Ok(path)
}

fn write_user_kit_file(root: &Path, kit: &TrackKitEntry) -> Result<PathBuf, String> {
    let dir = root.join("trackdefaults");
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed to create user kits dir: {e}"))?;
    let path = dir.join(format!("{}.json", safe_file_id(&kit.id)?));
    let track_json: Vec<serde_json::Value> = kit
        .tracks
        .iter()
        .map(|t| {
            serde_json::json!({
                "index": t.index,
                "preset": t.preset_id,
                "machine_id": t.machine_id,
                "sampleBank": t.sample_bank,
                "sampleSlice": t.sample_slice,
            })
        })
        .collect();
    let doc = serde_json::json!({
        "id": kit.id,
        "name": kit.name,
        "kit": kit.sample_kit_file,
        "tracks": track_json,
    });
    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    write_atomically(&path, &text)?;
    Ok(path)
}

/// Result of a successful [`SaveJob::write`]: the entries to insert into the in-memory library.
#[derive(Debug, Clone)]
pub enum SavedItem {
    Preset(SoundPresetEntry),
    Kit {
        presets: Vec<SoundPresetEntry>,
        kit: TrackKitEntry,
    },
}

impl SavedItem {
    /// Short OLED/toast message describing the saved item.
    pub fn message(&self) -> String {
        match self {
            SavedItem::Preset(p) => format!("SAVED: {}", p.name.to_uppercase()),
            SavedItem::Kit { kit, .. } => format!("SAVED KIT: {}", kit.name.to_uppercase()),
        }
    }
}

#[derive(Debug, Clone)]
enum SaveJobKind {
    Preset(SoundPresetEntry),
    Kit {
        presets: Vec<SoundPresetEntry>,
        kit: TrackKitEntry,
    },
}

/// A user preset/kit save captured from in-memory state. [`SaveJob::write`] does all disk I/O and
/// needs no runtime reference, so it can run outside the runtime lock.
#[derive(Debug, Clone)]
pub struct SaveJob {
    root: PathBuf,
    kind: SaveJobKind,
}

impl SaveJob {
    /// A job that writes one Sound Preset into `user_storage_root()/presets`.
    pub fn preset(entry: SoundPresetEntry) -> Self {
        Self {
            root: SdCardLibrary::user_storage_root(),
            kind: SaveJobKind::Preset(entry),
        }
    }

    /// A job that writes a kit's per-track presets and the kit file into `user_storage_root()`.
    pub fn kit(presets: Vec<SoundPresetEntry>, kit: TrackKitEntry) -> Self {
        Self {
            root: SdCardLibrary::user_storage_root(),
            kind: SaveJobKind::Kit { presets, kit },
        }
    }

    /// Performs the file writes (create dirs, write JSON atomically).
    pub fn write(self) -> Result<SavedItem, String> {
        match self.kind {
            SaveJobKind::Preset(entry) => {
                write_user_preset_file(&self.root, &entry)?;
                Ok(SavedItem::Preset(entry))
            }
            SaveJobKind::Kit { presets, kit } => {
                for p in &presets {
                    write_user_preset_file(&self.root, p)?;
                }
                write_user_kit_file(&self.root, &kit)?;
                Ok(SavedItem::Kit { presets, kit })
            }
        }
    }
}

/// Largest JSON file read while scanning a library.
const MAX_LIBRARY_JSON_BYTES: u64 = 8 * 1024 * 1024;
/// Maximum folder depth followed below each sample root.
const MAX_SAMPLE_DIR_DEPTH: usize = 8;
/// Maximum number of WAV files indexed per library.
const MAX_INDEXED_SAMPLES: usize = 20_000;
/// Largest accepted Rompler bank/slice index from kit/preset files.
const MAX_BANK_OR_SLICE: u64 = 127;

/// Reads a UTF-8 text file of at most `MAX_LIBRARY_JSON_BYTES`.
fn read_json_text(path: &Path) -> Option<String> {
    crate::firmware::read_capped(path, MAX_LIBRARY_JSON_BYTES, "JSON")
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
}

/// Lists `*.json` files in `dir` (sorted, regular files only).
fn list_json_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    paths.sort();
    paths
}

fn collect_wavs_recursive(dir: &Path, cat: &str, out: &mut Vec<SdSampleEntry>) {
    collect_wavs_bounded(dir, cat, out, 0);
}

/// Indexes WAVs below `dir`, never following symlinks and stopping at `MAX_SAMPLE_DIR_DEPTH`.
fn collect_wavs_bounded(dir: &Path, cat: &str, out: &mut Vec<SdSampleEntry>, depth: usize) {
    if depth > MAX_SAMPLE_DIR_DEPTH || out.len() >= MAX_INDEXED_SAMPLES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<(PathBuf, bool)> = entries
        .flatten()
        .filter_map(|e| {
            // DirEntry::file_type does not follow symlinks
            let ft = e.file_type().ok()?;
            if ft.is_symlink() {
                None
            } else {
                Some((e.path(), ft.is_dir()))
            }
        })
        .collect();
    items.sort();
    for (p, is_dir) in items {
        if out.len() >= MAX_INDEXED_SAMPLES {
            return;
        }
        if is_dir {
            let sub_cat = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(cat)
                .to_ascii_uppercase();
            collect_wavs_bounded(&p, &sub_cat, out, depth + 1);
        } else if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
            if ext.eq_ignore_ascii_case("wav") {
                let stem = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("sample")
                    .to_string();
                out.push(SdSampleEntry {
                    category: cat.to_string(),
                    name: stem,
                    path: p,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::unique_temp_dir;

    #[test]
    fn sample_scan_skips_symlink_loops_and_is_depth_bounded() {
        let root = unique_temp_dir("symlink_loop");
        std::fs::create_dir_all(root.join("kicks")).unwrap();
        std::fs::write(root.join("a.wav"), b"x").unwrap();
        std::fs::write(root.join("kicks/b.WAV"), b"x").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&root, root.join("kicks/loop")).unwrap();
            std::os::unix::fs::symlink(root.join("a.wav"), root.join("alias.wav")).unwrap();
        }
        // A chain deeper than the scan limit
        let mut deep = root.join("deep");
        for _ in 0..(MAX_SAMPLE_DIR_DEPTH + 4) {
            deep = deep.join("d");
        }
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("too_deep.wav"), b"x").unwrap();

        let mut out = Vec::new();
        collect_wavs_bounded(&root, "ROOT", &mut out, 0);
        let mut names: Vec<_> = out
            .iter()
            .map(|e| (e.category.as_str(), e.name.as_str()))
            .collect();
        names.sort();
        assert_eq!(names, vec![("KICKS", "b"), ("ROOT", "a")]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
