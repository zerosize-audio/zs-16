//! Loading files through the project menu's file pickers: firmware images, manifests, projects,
//! presets and SD card folders, prepared off the runtime and then applied.

use super::test_rig::*;
use super::*;
use crate::io_jobs::{IoRequest, PreparedLoad};
use crate::test_util::unique_temp_dir;

fn load(rt: &mut Tbd16Runtime, path: &std::path::Path) -> Result<(), String> {
    PreparedLoad::prepare(path).and_then(|l| rt.apply_prepared_load(l))
}

fn uf2_with(payload: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; 512];
    b[0..4].copy_from_slice(&0x0A32_4655u32.to_le_bytes());
    b[4..8].copy_from_slice(&0x9E5D_5157u32.to_le_bytes());
    b[8..12].copy_from_slice(&0x2000u32.to_le_bytes());
    b[12..16].copy_from_slice(&0x1000_0000u32.to_le_bytes());
    b[16..20].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    b[24..28].copy_from_slice(&1u32.to_le_bytes());
    b[28..32].copy_from_slice(&0xE48B_FF59u32.to_le_bytes());
    b[32..32 + payload.len()].copy_from_slice(payload);
    b[508..512].copy_from_slice(&0x0AB1_6F30u32.to_le_bytes());
    b
}

fn other_plugin(rt: &Tbd16Runtime) -> String {
    rt.ctag_plugins
        .iter()
        .find(|p| *p != "GrooveBoxRack")
        .unwrap()
        .clone()
}

#[test]
fn firmware_images_show_their_details_and_adopt_the_plugin_inside() {
    let root = unique_temp_dir("load_fw");
    let mut rt = rt();
    let other = other_plugin(&rt);

    let p = root.join("pico.uf2");
    std::fs::write(&p, uf2_with(other.as_bytes())).unwrap();
    load(&mut rt, &p).unwrap();
    assert_eq!(rt.screen, Screen::FirmwareInfo);
    assert_eq!(rt.firmware.name, "pico.uf2");
    assert_eq!(rt.firmware.version, "RP2350-ARM-S");
    assert!(
        rt.firmware.notes.contains("@0x10000000"),
        "{}",
        rt.firmware.notes
    );
    assert!(toast(&rt).contains("UF2 LOADED"));
    // The plugin named in the image is loaded when it is a known one
    if [
        "DrumRack", "MIPlaits", "MIBraids", "MIRings", "MIClouds", "TBD03",
    ]
    .contains(&other.as_str())
    {
        assert_eq!(rt.firmware.active_plugin_id, other);
    }

    // An image naming the groovebox brings it back, with the tracks synced
    std::fs::write(&p, uf2_with(b"GrooveBoxRack")).unwrap();
    rt.switch_ctag_plugin(&other).unwrap();
    load(&mut rt, &p).unwrap();
    assert!(rt.engine.is_groovebox());
    assert_eq!(rt.firmware.active_plugin_id, "GrooveBoxRack");

    // ESP32 image
    let mut img = vec![0xE9u8; 64];
    let pos = img.len();
    img.resize(pos + 144, 0);
    img[pos..pos + 4].copy_from_slice(&[0x32, 0x54, 0xCD, 0xAB]);
    img[pos + 16..pos + 19].copy_from_slice(b"2.0");
    img[pos + 48..pos + 51].copy_from_slice(b"tbd");
    img[pos + 112..pos + 116].copy_from_slice(b"v5.4");
    let p = root.join("p4.bin");
    std::fs::write(&p, &img).unwrap();
    load(&mut rt, &p).unwrap();
    assert_eq!(rt.firmware.name, "tbd");
    assert_eq!(rt.firmware.version, "2.0");
    assert!(rt.firmware.notes.starts_with("P4 v5.4"));
    assert!(toast(&rt).contains("P4 BIN: tbd"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_manifest_sets_plugin_machines_version_and_parameters() {
    let root = unique_temp_dir("load_manifest");
    let mut rt = rt();

    // Groovebox manifest: track machines start from the new machine's defaults
    let ti = 0;
    let tr = &rt.sequencer.tracks[ti];
    let new_idx = (tr.machine_idx + 1) % tr.available_machines.len();
    let new_mid = tr.available_machines[new_idx].clone();
    rt.sequencer.tracks[ti].param_values.fill(0);
    let p = root.join("kit.json");
    std::fs::write(
        &p,
        format!(
            r#"{{"name":"My FW","version":"3.1","plugin_id":"GrooveBoxRack",
                "track_machines":[[0,"{new_mid}"],[1,"no-such-machine"],[99,"db"]]}}"#
        ),
    )
    .unwrap();
    load(&mut rt, &p).unwrap();
    assert_eq!(rt.firmware.name, "My FW");
    assert_eq!(rt.firmware.version, "3.1");
    assert_eq!(toast(&rt), "FW: My FW");
    assert_eq!(rt.sequencer.tracks[ti].active_machine_id(), new_mid);
    assert_eq!(
        rt.sequencer.tracks[ti].param_values,
        crate::sequencer::machine_default_params(&rt.defs, &new_mid)
    );

    // Plugin manifest with a preset and parameters; unnamed, so it is named after the file
    let other = other_plugin(&rt);
    let spec = {
        rt.switch_ctag_plugin(&other).unwrap();
        rt.ctag_active_params
            .iter()
            .find(|s| s.max > s.min + 1)
            .unwrap()
            .clone()
    };
    let p = root.join("plugin-fw.json");
    std::fs::write(
        &p,
        format!(
            r#"{{"plugin_id":"{other}","preset_index":0,
                "params":{{"params":[{{"id":"{}","current":{}}}]}}}}"#,
            spec.id, spec.max
        ),
    )
    .unwrap();
    load(&mut rt, &p).unwrap();
    assert_eq!(rt.firmware.name, "plugin-fw");
    assert_eq!(rt.firmware.active_plugin_id, other);
    let current = rt
        .engine
        .get_param_specs()
        .into_iter()
        .find(|s| s.id == spec.id)
        .unwrap()
        .current;
    assert_eq!(current, spec.max);

    // An unknown plugin fails and says so
    std::fs::write(&p, r#"{"plugin_id":"NoSuchPlugin"}"#).unwrap();
    assert!(load(&mut rt, &p).is_err());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn project_and_preset_files_load_from_disk() {
    let root = unique_temp_dir("load_project");
    let mut saved = rt();
    saved.sequencer.bpm = 133.0;
    saved.sequencer.tracks[2].level = 1234;
    let p = root.join("song.json");
    std::fs::write(&p, saved.snapshot_json()).unwrap();

    let mut rt = rt();
    load(&mut rt, &p).unwrap();
    assert_eq!(rt.sequencer.bpm, 133.0);
    assert_eq!(rt.sequencer.tracks[2].level, 1234);
    assert_eq!(engine_param(&rt, "ch3_lev"), Some(1234));
    assert_eq!(toast(&rt), "PROJECT LOADED");

    // Any other JSON is applied to the engine as plugin parameters
    let p = root.join("lead.json");
    std::fs::write(&p, r#"{"params":[{"id":"ch3_lev","current":2000}]}"#).unwrap();
    load(&mut rt, &p).unwrap();
    assert_eq!(toast(&rt), "PRESET: lead");
    assert_eq!(engine_param(&rt, "ch3_lev"), Some(2000));

    // A project that does not parse is refused
    std::fs::write(&p, r#"{"sequencer":{"tracks":"nope"}}"#).unwrap();
    assert!(PreparedLoad::prepare(&p).is_err());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn failed_loads_show_an_error_and_change_nothing() {
    let root = unique_temp_dir("load_err");
    let mut rt = rt();
    let before = rt.snapshot_json();
    let p = root.join("notes.txt");
    std::fs::write(&p, b"hello").unwrap();
    for path in [p, root.join("missing.uf2")] {
        rt.request_io(IoRequest::Load(path));
        rt.run_io_requests_blocking();
        assert!(toast(&rt).starts_with("ERR: "), "{}", toast(&rt));
        assert_eq!(rt.snapshot_json(), before);
    }
    let _ = std::fs::remove_dir_all(&root);
}
