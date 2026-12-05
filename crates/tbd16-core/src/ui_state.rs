use serde::{Deserialize, Serialize};
use std::path::Path;
use tbd16_dsp::{available_plugin_ids, CtagEngine, CtagParamSpec};

use crate::firmware::{inspect_firmware_path, FirmwareInfo, FirmwareKind, LoadedArtifact};
use crate::oled::{OledFramebuffer, OledParamColumn};
use crate::sdcard_library::{SdCardLibrary, SoundPresetEntry};
use crate::sequencer::{
    ParamAutoMode, ParamAutomation, Sequencer, NUM_PATTERNS, NUM_TRACKS,
};
use crate::spi_api::{execute_spi_command, SpiRequest, SpiResponse};
use crate::synthdefs::{ParamGraphic, SynthDefinitions};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ButtonId {
    Func1,
    Func2,
    Func3,
    Func4,
    Func5,
    Func6,
    Up,
    Down,
    Left,
    Right,
    Rec,
    Play,
    Shift,
    Hyper,
    Step(u8), // 0..15
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EncoderId {
    Knob1,
    Knob2,
    Knob3,
    Knob4,
}

impl EncoderId {
    pub fn index(self) -> usize {
        match self {
            Self::Knob1 => 0,
            Self::Knob2 => 1,
            Self::Knob3 => 2,
            Self::Knob4 => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordMode {
    Off,
    Live,
    Step,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Screen {
    BootSplash,
    Sound,
    TrackMixer,
    TrackParams,
    GlobalSound,
    Mixer,
    Tempo,
    Fx1,
    Fx2,
    Master,
    PatternSelect,
    ProjectMenu,
    SoundPresetBrowser,
    TrackKitBrowser,
    SdSampleBrowser,
    CtagPluginBrowser,
    CtagPluginControl,
    FirmwareInfo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    None,
    TrackSelect,
    MixerSelect,
    StepEditor(usize),
    ParamEditor { param_idx: usize, col: usize },
    MidiCcMap { param_idx: usize, col: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiAction {
    None,
    OpenFirmwareFilePicker,
    OpenSampleRomFilePicker,
    OpenWavSampleFilePicker,
    OpenPresetFilePicker,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlobalFxState {
    pub input_level: i32,
    pub delay_level: i32,
    pub reverb_level: i32,
    pub master_level: i32,
    pub master_drive: i32,
    pub master_muted: bool,
    pub comp_mix: i32,
    pub comp_thresh: i32,
    #[serde(default = "def_comp_ratio")]
    pub comp_ratio: i32,
    #[serde(default = "def_comp_atk")]
    pub comp_atk: i32,
    #[serde(default = "def_comp_rel")]
    pub comp_rel: i32,
    #[serde(default)]
    pub comp_gain: i32,
    #[serde(default)]
    pub comp_lpf: bool,
    // FX1 Delay
    pub fx1_time: i32,
    pub fx1_feedback: i32,
    pub fx1_width: i32,
    pub fx1_base: i32,
    #[serde(default)]
    pub fx1_sync: bool,
    #[serde(default)]
    pub fx1_freeze: bool,
    #[serde(default)]
    pub fx1_tape_digital: bool,
    #[serde(default)]
    pub fx1_fx_send: i32,
    #[serde(default = "def_2048")]
    pub fx1_filter_width: i32,
    #[serde(default)]
    pub fx1_input_hp: i32,
    // FX2 Reverb
    pub fx2_time: i32,
    pub fx2_lp: i32,
    pub fx2_diffuse: i32,
    pub fx2_input_gain: i32,
    #[serde(default)]
    pub fx2_predelay: i32,
    #[serde(default)]
    pub fx2_hp: i32,
}

fn def_2048() -> i32 {
    2048
}
fn def_comp_ratio() -> i32 {
    1200
}
fn def_comp_atk() -> i32 {
    800
}
fn def_comp_rel() -> i32 {
    1600
}

impl Default for GlobalFxState {
    fn default() -> Self {
        Self {
            input_level: 0,
            delay_level: 1500,
            reverb_level: 2000,
            master_level: 2048,
            master_drive: 0,
            master_muted: false,
            comp_mix: 0,
            comp_thresh: 3200,
            comp_ratio: 1200,
            comp_atk: 800,
            comp_rel: 1600,
            comp_gain: 0,
            comp_lpf: false,
            fx1_time: 1024,
            fx1_feedback: 1200,
            fx1_width: 2048,
            fx1_base: 1024,
            fx1_sync: false,
            fx1_freeze: false,
            fx1_tape_digital: false,
            fx1_fx_send: 0,
            fx1_filter_width: 2048,
            fx1_input_hp: 0,
            fx2_time: 2048,
            fx2_lp: 2048,
            fx2_diffuse: 3017,
            fx2_input_gain: 2048,
            fx2_predelay: 0,
            fx2_hp: 0,
        }
    }
}

/// LED state exported every UI frame so the skeuomorphic hardware panel renders exact LED colors/bloom.
#[derive(Debug, Clone)]
pub struct HardwareLeds {
    pub func1_rgb: [u8; 3],
    pub func2_rgb: [u8; 3],
    pub rec_led_rgb: [u8; 3],
    pub step_rgb: [[u8; 3]; 16],
}

impl Default for HardwareLeds {
    fn default() -> Self {
        Self {
            func1_rgb: [0, 0, 0],
            func2_rgb: [0, 0, 0],
            rec_led_rgb: [0, 0, 0],
            step_rgb: [[0, 0, 0]; 16],
        }
    }
}

pub const PROJECT_MENU_ITEMS: &[&str] = &[
    "SOUND PRESETS (SHF+X)",
    "SD CARD KITS (SHF+Y)",
    "BROWSE SD SAMPLES",
    "CTAG PLUGINS (57)",
    "SAMPLE INPUT -> TRK",
    "SAVE TRACK PRESET",
    "SAVE USER KIT",
    "TOGGLE MIDI OUT ALL",
    "LOAD WAV SAMPLE...",
    "LOAD FIRMWARE FILE...",
    "LOAD SAMPLE ROM...",
    "SWITCH SAMPLE KIT",
    "LOAD KIT / PRESET...",
    "FIRMWARE INFO",
    "LOAD 6 DEMO GROOVES",
    "CLEAR ALL PATTERNS",
    "RESET GROOVEBOX FW",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tbd16Snapshot {
    pub sequencer: Sequencer,
    pub global_fx: GlobalFxState,
    pub active_track: usize,
    pub active_plugin_id: String,
    pub record_mode: RecordMode,
    pub screen: Screen,
}

/// Lightweight GUI-only render snapshot copied out under a <15us lock
/// so the GPU frontend NEVER blocks or contends with the real-time audio thread.
#[derive(Clone)]
pub struct UiRenderSnapshot {
    pub oled: OledFramebuffer,
    pub leds: HardwareLeds,
    pub encoder_angles: [f32; 4],
    pub last_touched_knob: Option<usize>,
    pub state_rev: u64,
}

impl Default for UiRenderSnapshot {
    fn default() -> Self {
        Self {
            oled: OledFramebuffer::default(),
            leds: HardwareLeds::default(),
            encoder_angles: [0.0; 4],
            last_touched_knob: Some(0),
            state_rev: 0,
        }
    }
}

pub struct Tbd16Runtime {
    pub defs: SynthDefinitions,
    pub engine: CtagEngine,
    pub sequencer: Sequencer,
    pub global_fx: GlobalFxState,
    pub firmware: FirmwareInfo,
    pub ctag_plugins: Vec<String>,
    pub ctag_plugin_cursor: usize,
    pub ctag_active_params: Vec<CtagParamSpec>,
    pub ctag_param_page: usize,
    pub ctag_patch_idx: usize,
    pub sd_library: SdCardLibrary,
    pub sound_preset_cursor: usize,
    pub track_kit_cursor: usize,
    pub active_kit_name: String,
    pub sd_sample_cursor: usize,

    pub screen: Screen,
    pub overlay: Overlay,
    pub active_track: usize,
    pub param_page: usize,
    pub step_page: usize,
    pub mixer_group_page: usize,
    pub mixer_param_row: usize, // 0=Level, 1=Pan, 2=FX1, 3=FX2, 4=Filt
    pub track_params_page: usize,
    pub step_editor_page: usize,
    pub fx1_page: usize,
    pub fx2_page: usize,
    pub master_page: usize,
    pub pattern_cursor: usize,
    pub project_cursor: usize,
    pub record_mode: RecordMode,
    pub synth_octave: i8,

    // Live audio input sampler (records Track 16 / host audio input directly into a Rompler WAV slot!)
    pub input_recording: bool,
    pub input_record_buf: Vec<f32>,
    pub input_record_sr: f32,
    pub user_rec_counter: u32,

    // Held modifier / tactile button states
    pub shift_held: bool,
    pub hyper_held: bool,
    pub func3_held: bool,
    pub func4_held: bool,
    pub func5_held: bool,
    pub held_step: Option<usize>,
    pub last_touched_knob: Option<usize>,

    // Visual encoder rotation angles (radians) for subtle tactile cap rotation feedback
    pub encoder_angles: [f32; 4],

    // Short OLED toast notification (text, remaining seconds)
    pub toast: Option<(String, f32)>,
    pub oled: OledFramebuffer,
    pub leds: HardwareLeds,

    // Audio meters (0..1)
    pub peak_l: f32,
    pub peak_r: f32,

    // Monotonic revision bumped only on user edits (avoids 60Hz JSON serialization!)
    pub state_rev: u64,

    // Reusable audio-thread MIDI buffers (avoids allocations in audio callback)
    midi_scratch: Vec<u8>,
    pub daw_midi_out: Vec<u8>,
}

impl Tbd16Runtime {
    pub fn new() -> Result<Self, String> {
        let defs = SynthDefinitions::load_embedded();
        let mut engine = CtagEngine::new(None, None)?;
        let sequencer = Sequencer::new(&defs);
        let global_fx = GlobalFxState::default();
        let ctag_plugins = available_plugin_ids();

        let mut fw = FirmwareInfo::default();
        if let Some(rom) = engine.sample_rom_path() {
            fw.sample_rom_name = rom
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("sample-rom.tbd")
                .to_string();
            fw.sample_rom_bytes = std::fs::metadata(rom).map(|m| m.len() as usize).unwrap_or(0);
        }

        let sd_library = SdCardLibrary::load(engine.sdcard_root(), &defs);

        // Sync default machines & mixer settings into GrooveBoxRack
        sync_all_tracks_to_engine(&mut engine, &sequencer, &defs, &global_fx);

        let mut rt = Self {
            defs,
            engine,
            sequencer,
            global_fx,
            firmware: fw,
            ctag_plugins,
            ctag_plugin_cursor: 0,
            ctag_active_params: Vec::new(),
            ctag_param_page: 0,
            ctag_patch_idx: 0,
            sd_library,
            sound_preset_cursor: 0,
            track_kit_cursor: 0,
            active_kit_name: "Factory Default".to_string(),
            sd_sample_cursor: 0,
            screen: Screen::Sound,
            overlay: Overlay::None,
            active_track: 0,
            param_page: 0,
            step_page: 0,
            mixer_group_page: 0,
            mixer_param_row: 0,
            track_params_page: 0,
            step_editor_page: 0,
            fx1_page: 0,
            fx2_page: 0,
            master_page: 0,
            pattern_cursor: 0,
            project_cursor: 0,
            record_mode: RecordMode::Step, // Step mode on by default so clicking steps works right away!
            synth_octave: 0,
            input_recording: false,
            input_record_buf: Vec::new(),
            input_record_sr: 44_100.0,
            user_rec_counter: 0,
            shift_held: false,
            hyper_held: false,
            func3_held: false,
            func4_held: false,
            func5_held: false,
            held_step: None,
            last_touched_knob: Some(0),
            encoder_angles: [0.0; 4],
            toast: None,
            oled: OledFramebuffer::default(),
            leds: HardwareLeds::default(),
            peak_l: 0.0,
            peak_r: 0.0,
            state_rev: 1,
            midi_scratch: Vec::with_capacity(512),
            daw_midi_out: Vec::with_capacity(256),
        };
        rt.refresh_oled_and_leds();
        Ok(rt)
    }

    /// Fast (<20us) visual state copy for lock-free GPU rendering
    pub fn ui_snapshot(&mut self) -> UiRenderSnapshot {
        self.refresh_oled_and_leds();
        UiRenderSnapshot {
            oled: self.oled.clone(),
            leds: self.leds.clone(),
            encoder_angles: self.encoder_angles,
            last_touched_knob: self.last_touched_knob,
            state_rev: self.state_rev,
        }
    }

    pub fn snapshot(&self) -> Tbd16Snapshot {
        Tbd16Snapshot {
            sequencer: self.sequencer.clone(),
            global_fx: self.global_fx.clone(),
            active_track: self.active_track,
            active_plugin_id: self.engine.active_plugin_id(),
            record_mode: self.record_mode,
            screen: self.screen,
        }
    }

    pub fn restore_snapshot(&mut self, snap: Tbd16Snapshot) {
        self.sequencer = snap.sequencer;
        self.global_fx = snap.global_fx;
        self.active_track = snap.active_track.min(NUM_TRACKS - 1);
        self.record_mode = snap.record_mode;
        self.screen = snap.screen;

        if !snap.active_plugin_id.is_empty() && !snap.active_plugin_id.starts_with("EXT:") {
            let _ = self.engine.load_plugin(&snap.active_plugin_id);
            self.firmware.active_plugin_id = snap.active_plugin_id;
        }
        if self.engine.is_groovebox() {
            sync_all_tracks_to_engine(&mut self.engine, &self.sequencer, &self.defs, &self.global_fx);
        } else {
            self.ctag_active_params = self.engine.get_param_specs();
        }
        self.refresh_oled_and_leds();
    }

    pub fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), 2.4));
    }

    pub fn spi_command(&mut self, req: SpiRequest) -> SpiResponse {
        let resp = execute_spi_command(&mut self.engine, &self.firmware, req);
        self.ctag_active_params = self.engine.get_param_specs();
        resp
    }

    /// Loads ANY supported TBD-16 firmware, sample ROM, kit/preset JSON, .uf2, .bin, .dylib, or SD card folder.
    pub fn load_firmware_file(&mut self, path: &Path) -> Result<String, String> {
        let artifact = inspect_firmware_path(path)?;
        match artifact {
            LoadedArtifact::SampleRom { path, size_bytes } => {
                self.engine.load_sample_rom(&path)?;
                if self.engine.is_groovebox() {
                    sync_all_tracks_to_engine(&mut self.engine, &self.sequencer, &self.defs, &self.global_fx);
                }
                let fname = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("sample-rom.tbd")
                    .to_string();
                self.firmware.sample_rom_name = fname.clone();
                self.firmware.sample_rom_bytes = size_bytes;
                let msg = format!("ROM: {} ({}KB)", fname, size_bytes / 1024);
                self.show_toast(msg.clone());
                self.refresh_oled_and_leds();
                Ok(msg)
            }
            LoadedArtifact::WavSample { path } => {
                // Dedicated user WAV slot in Bank 1 (slots 16..31 => absolute sample slot 48..63)
                let track = self.active_track.min(14); // Tracks 0..14 support Rompler
                let bank = 1u32;
                let slice_in_bank = 16u32 + (track as u32);
                let sample_slot = bank * 32 + slice_in_bank;
                let prepared = crate::wav_loader::prepare_wav_for_rompler(&path, sample_slot)?;
                self.engine.register_user_wav(
                    sample_slot,
                    &prepared.normalized_path,
                    prepared.nsamples,
                    prepared.data_offset,
                    &prepared.display_name,
                )?;

                // Switch active track to Rompler ("ro") and point it to the newly loaded WAV slice
                let tr = &mut self.sequencer.tracks[track];
                if let Some(ro_idx) = tr.available_machines.iter().position(|m| m == "ro") {
                    tr.machine_idx = ro_idx;
                    if let Some(mdef) = self.defs.machine_by_id("ro") {
                        tr.param_values = mdef.parameters.iter().map(|p| p.def).collect();
                        if tr.param_values.len() >= 12 {
                            tr.param_values[0] = bank as i32; // Bank
                            tr.param_values[1] = slice_in_bank as i32; // Slice
                            tr.param_values[2] = 0; // Start
                            tr.param_values[3] = 127; // End
                            tr.param_values[4] = 127; // Cutoff wide open
                            tr.param_values[8] = 0; // Attack 0
                            tr.param_values[9] = 127; // Decay full
                            tr.param_values[10] = 96; // Speed +1.0x (cv 3072)
                            tr.param_values[11] = 64; // Pitch 0 ST (cv 2048)
                        }
                    }
                    let ro_vm = self.sd_library.volmult_for_machine("ro");
                    let _ = self.engine.set_track_machine(track as u8, "ro", ro_vm);
                    let ch_prefix = format!("ch{}_smp", track + 1);
                    let _ = self.engine.set_param(&format!("{ch_prefix}_bank"), (bank * 32) as i32);
                    let _ = self.engine.set_param(&format!("{ch_prefix}_slice"), (slice_in_bank * 32) as i32);
                    let _ = self.engine.set_param(&format!("{ch_prefix}_start"), 0);
                    let _ = self.engine.set_param(&format!("{ch_prefix}_end"), 4095);
                    let _ = self.engine.set_param(&format!("{ch_prefix}_fc"), 4095);
                    let _ = self.engine.set_param(&format!("{ch_prefix}_fq"), 0);
                    let _ = self.engine.set_param(&format!("{ch_prefix}_ft"), 0);
                    let _ = self.engine.set_param(&format!("{ch_prefix}_atk"), 0);
                    let _ = self.engine.set_param(&format!("{ch_prefix}_dcy"), 4095);
                    let _ = self.engine.set_param(&format!("{ch_prefix}_speed"), 3072); // +1.0x natural forward speed
                    let _ = self.engine.set_param(&format!("{ch_prefix}_pitch"), 2048); // 0 semitones (center)

                    // Audition immediately
                    let note = if tr.is_drum { tr.drum_note } else { 60 };
                    self.engine.queue_midi(&[0x90 | (tr.midi_channel & 0x0F), note, 118]);
                    tr.trigger_flash = 1.0;
                }

                let msg = format!("WAV T{}: {}", track + 1, prepared.display_name);
                self.show_toast(msg.clone());
                self.refresh_oled_and_leds();
                Ok(msg)
            }
            LoadedArtifact::DynamicDsp { path } => {
                let name = self.engine.load_external_module(&path)?;
                self.firmware.name = name.clone();
                self.firmware.version = "dylib-fw".to_string();
                self.firmware.active_plugin_id = format!("EXT:{name}");
                self.firmware.kind = FirmwareKind::ExternalDylib(path);
                self.firmware.notes = "Loaded external native DSP module".to_string();
                self.screen = Screen::FirmwareInfo;
                let msg = format!("DYLIB FW: {name}");
                self.show_toast(msg.clone());
                self.refresh_oled_and_leds();
                Ok(msg)
            }
            LoadedArtifact::Uf2Firmware {
                path,
                family,
                blocks,
                payload_bytes,
                base_addr,
                detected_plugin,
            } => {
                let fname = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("firmware.uf2")
                    .to_string();
                if let Some(ref pid) = detected_plugin {
                    if self.ctag_plugins.iter().any(|p| p == pid) {
                        let _ = self.engine.load_plugin(pid);
                        self.firmware.active_plugin_id = pid.clone();
                        if pid == "GrooveBoxRack" {
                            sync_all_tracks_to_engine(
                                &mut self.engine,
                                &self.sequencer,
                                &self.defs,
                                &self.global_fx,
                            );
                        } else {
                            self.ctag_active_params = self.engine.get_param_specs();
                        }
                    }
                }
                self.firmware.name = fname.clone();
                self.firmware.version = family.clone();
                self.firmware.notes = format!("{} blk, {}KB @0x{:X}", blocks, payload_bytes / 1024, base_addr);
                self.firmware.kind = FirmwareKind::Uf2Binary {
                    path,
                    family,
                    blocks,
                    payload_bytes,
                    base_addr,
                };
                self.screen = Screen::FirmwareInfo;
                let msg = format!("UF2 LOADED: {fname}");
                self.show_toast(msg.clone());
                self.refresh_oled_and_leds();
                Ok(msg)
            }
            LoadedArtifact::Esp32Firmware {
                path,
                project_name,
                version,
                idf_version,
                size_bytes,
                detected_plugin,
            } => {
                if let Some(ref pid) = detected_plugin {
                    if self.ctag_plugins.iter().any(|p| p == pid) {
                        let _ = self.engine.load_plugin(pid);
                        self.firmware.active_plugin_id = pid.clone();
                        if pid == "GrooveBoxRack" {
                            sync_all_tracks_to_engine(
                                &mut self.engine,
                                &self.sequencer,
                                &self.defs,
                                &self.global_fx,
                            );
                        } else {
                            self.ctag_active_params = self.engine.get_param_specs();
                        }
                    }
                }
                self.firmware.name = project_name.clone();
                self.firmware.version = version.clone();
                self.firmware.notes = format!("P4 {} ({}KB)", idf_version, size_bytes / 1024);
                self.firmware.kind = FirmwareKind::Esp32Bin {
                    path,
                    project_name: project_name.clone(),
                    version,
                    idf_version,
                    size_bytes,
                };
                self.screen = Screen::FirmwareInfo;
                let msg = format!("P4 BIN: {project_name}");
                self.show_toast(msg.clone());
                self.refresh_oled_and_leds();
                Ok(msg)
            }
            LoadedArtifact::JsonManifest { path, manifest } => {
                let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
                if let Some(rom_rel) = &manifest.sample_rom {
                    let rom_p = base_dir.join(rom_rel);
                    if rom_p.exists() {
                        let _ = self.engine.load_sample_rom(&rom_p);
                        self.firmware.sample_rom_name = rom_rel.clone();
                    }
                }
                if let Some(dylib_rel) = &manifest.dylib {
                    let dp = base_dir.join(dylib_rel);
                    let _ = self.engine.load_external_module(&dp)?;
                } else if let Some(pid) = &manifest.plugin_id {
                    self.switch_ctag_plugin(pid)?;
                }
                if let Some(idx) = manifest.preset_index {
                    let _ = self.engine.load_preset(idx);
                }
                if let Some(machines) = &manifest.track_machines {
                    for (tr, mid) in machines {
                        let vm = self.sd_library.volmult_for_machine(mid);
                        let _ = self.engine.set_track_machine(*tr, mid, vm);
                        if let Some(t) = self.sequencer.tracks.get_mut(*tr as usize) {
                            if let Some(pos) = t.available_machines.iter().position(|m| m == mid) {
                                t.machine_idx = pos;
                            }
                        }
                    }
                }
                if let Some(params) = &manifest.params {
                    let _ = self.engine.apply_params_json(&params.to_string());
                }
                let fw_name = manifest.name.unwrap_or_else(|| {
                    path.file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("TBD-FW")
                        .to_string()
                });
                self.firmware.name = fw_name.clone();
                if let Some(v) = manifest.version {
                    self.firmware.version = v;
                }
                self.firmware.kind = FirmwareKind::JsonBundle {
                    path,
                    bundle_type: "Manifest".to_string(),
                };
                let msg = format!("FW: {fw_name}");
                self.show_toast(msg.clone());
                self.refresh_oled_and_leds();
                Ok(msg)
            }
            LoadedArtifact::JsonPreset { path, raw_json } => {
                // Check if it's a saved Tbd16Snapshot first
                if let Ok(snap) = serde_json::from_str::<Tbd16Snapshot>(&raw_json) {
                    self.restore_snapshot(snap);
                    let msg = "PROJECT LOADED".to_string();
                    self.show_toast(msg.clone());
                    return Ok(msg);
                }
                let _ = self.engine.apply_params_json(&raw_json);
                let fname = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("preset")
                    .to_string();
                let msg = format!("PRESET: {fname}");
                self.show_toast(msg.clone());
                self.refresh_oled_and_leds();
                Ok(msg)
            }
            LoadedArtifact::SdCardDir { path } => {
                self.engine.set_sdcard_root(&path)?;
                let synth_path = path.join("factory/synthdefinitions.json");
                if synth_path.exists() {
                    if let Ok(new_defs) = SynthDefinitions::load_from_file(&synth_path) {
                        self.defs = new_defs;
                    }
                }
                self.engine.refresh_sample_rom();
                self.sd_library = SdCardLibrary::load(Some(&path), &self.defs);
                let msg = format!("SD: {}P {}K", self.sd_library.sound_presets.len(), self.sd_library.track_kits.len());
                self.show_toast(msg.clone());
                self.refresh_oled_and_leds();
                Ok(msg)
            }
        }
    }

    pub fn switch_ctag_plugin(&mut self, plugin_id: &str) -> Result<(), String> {
        self.engine.load_plugin(plugin_id)?;
        self.firmware.active_plugin_id = plugin_id.to_string();
        if plugin_id == "GrooveBoxRack" {
            self.firmware.name = "GrooveBoxRack".to_string();
            self.firmware.kind = FirmwareKind::BuiltInGrooveBox;
            self.ctag_patch_idx = 0;
            sync_all_tracks_to_engine(&mut self.engine, &self.sequencer, &self.defs, &self.global_fx);
            self.screen = Screen::Sound;
        } else {
            self.firmware.name = plugin_id.to_string();
            self.firmware.kind = FirmwareKind::BuiltInCtagPlugin(plugin_id.to_string());
            self.ctag_active_params = self.engine.get_param_specs();
            self.ctag_param_page = 0;
            self.ctag_patch_idx = 0;
            self.screen = Screen::CtagPluginControl;
        }
        self.show_toast(format!("LOADED {plugin_id}"));
        self.refresh_oled_and_leds();
        Ok(())
    }

    /// Trigger audio DSP + sequencer for one DAW buffer.
    /// Releases all active sustaining synth notes cleanly (e.g. on DAW transport Stop).
    pub fn stop_all_notes(&mut self) {
        self.midi_scratch.clear();
        self.sequencer
            .stop_active_notes_split(&mut self.midi_scratch, &mut self.daw_midi_out);
        if !self.midi_scratch.is_empty() {
            self.engine.queue_midi(&self.midi_scratch);
        }
    }

    /// Synchronizes all 16 tracks' effective mute state (combining Mute + Solo) into GrooveBoxRack.
    pub fn sync_track_mutes_to_engine(&mut self) {
        for i in 0..NUM_TRACKS {
            let eff_muted = !self.sequencer.is_track_audible(i);
            let _ = self.engine.set_track_mute(i as u8, eff_muted);
        }
    }

    pub fn toggle_track_solo(&mut self, track_idx: usize) {
        if track_idx >= NUM_TRACKS {
            return;
        }
        self.sequencer.tracks[track_idx].soloed = !self.sequencer.tracks[track_idx].soloed;
        let solo = self.sequencer.tracks[track_idx].soloed;
        self.sync_track_mutes_to_engine();
        self.show_toast(format!(
            "T{} {}",
            track_idx + 1,
            if solo { "SOLO ON" } else { "SOLO OFF" }
        ));
    }

    pub fn start_input_sampling(&mut self) {
        self.input_record_buf.clear();
        self.input_record_buf.reserve(48_000 * 4);
        self.input_recording = true;
        self.show_toast("REC INPUT (4S MAX)");
    }

    pub fn finish_input_sampling(&mut self) -> Result<String, String> {
        self.input_recording = false;
        let samples = std::mem::take(&mut self.input_record_buf);
        if samples.len() < 256 {
            self.show_toast("REC TOO SHORT");
            return Err("Recorded sample too short".to_string());
        }
        self.user_rec_counter = self.user_rec_counter.wrapping_add(1);
        let track = self.active_track.min(14);
        let slot = (112u32 + (track as u32 % 16)).min(127);
        let name = format!("REC_T{:02}_{:02}", track + 1, self.user_rec_counter);
        let out_dir = SdCardLibrary::user_storage_root().join("samples");
        let prepared = crate::wav_loader::prepare_recorded_audio_for_rompler(
            &samples,
            self.input_record_sr.round().max(8000.0) as u32,
            slot,
            &name,
            Some(&out_dir),
        )?;
        self.engine.register_user_wav(
            slot,
            &prepared.normalized_path,
            prepared.nsamples,
            prepared.data_offset,
            &prepared.display_name,
        )?;
        let bank = slot / 32;
        let slice_in_bank = slot % 32;
        if let Some(tr) = self.sequencer.tracks.get_mut(track) {
            if let Some(pos) = tr.available_machines.iter().position(|m| m == "ro") {
                tr.machine_idx = pos;
            }
            if let Some(mdef) = self.defs.machine_by_id("ro") {
                tr.param_values = mdef.parameters.iter().map(|p| p.def).collect();
                if tr.param_values.len() >= 12 {
                    tr.param_values[0] = bank as i32;
                    tr.param_values[1] = slice_in_bank as i32;
                    tr.param_values[2] = 0;
                    tr.param_values[3] = 127;
                    tr.param_values[4] = 127;
                    tr.param_values[8] = 0;
                    tr.param_values[9] = 127;
                    tr.param_values[10] = 96;
                    tr.param_values[11] = 64;
                }
            }
            let ro_vm = self.sd_library.volmult_for_machine("ro");
            let _ = self.engine.set_track_machine(track as u8, "ro", ro_vm);
            let ch_prefix = format!("ch{}_smp", track + 1);
            let _ = self.engine.set_param(&format!("{ch_prefix}_bank"), (bank * 32) as i32);
            let _ = self.engine.set_param(&format!("{ch_prefix}_slice"), (slice_in_bank * 32) as i32);
            let _ = self.engine.set_param(&format!("{ch_prefix}_start"), 0);
            let _ = self.engine.set_param(&format!("{ch_prefix}_end"), 4095);
            let _ = self.engine.set_param(&format!("{ch_prefix}_fc"), 4095);
            let _ = self.engine.set_param(&format!("{ch_prefix}_fq"), 0);
            let _ = self.engine.set_param(&format!("{ch_prefix}_atk"), 0);
            let _ = self.engine.set_param(&format!("{ch_prefix}_dcy"), 4095);
            let _ = self.engine.set_param(&format!("{ch_prefix}_speed"), 3072);
            let _ = self.engine.set_param(&format!("{ch_prefix}_pitch"), 2048);
            let note = if tr.is_drum { tr.drum_note } else { 60 };
            self.engine.queue_midi(&[0x90 | (tr.midi_channel & 0x0F), note, 118]);
            tr.trigger_flash = 1.0;
        }
        // Add to live sample browser list too
        self.sd_library.samples.push(crate::sdcard_library::SdSampleEntry {
            category: "USER".to_string(),
            name: prepared.display_name.clone(),
            path: prepared.normalized_path.clone(),
        });
        let msg = format!("SAMPLED T{}: {}", track + 1, prepared.display_name);
        self.show_toast(msg.clone());
        Ok(msg)
    }

    pub fn save_active_track_preset(&mut self) -> Result<String, String> {
        let tr = &self.sequencer.tracks[self.active_track];
        let mid = tr.active_machine_id().to_string();
        let mname = self
            .defs
            .machine_by_id(&mid)
            .map(|m| m.name.clone())
            .unwrap_or_else(|| mid.clone());
        let count = self
            .sd_library
            .sound_presets
            .iter()
            .filter(|p| p.id.starts_with(&format!("usr-{mid}-")))
            .count()
            + 1;
        let id = format!("usr-{mid}-{count:02}");
        let name = format!("User {mname} {count:02}");
        let vals = tr.param_values.clone();
        self.sd_library
            .save_user_sound_preset(&id, &name, &mid, &mname, &vals)?;
        let msg = format!("SAVED: {}", name.to_uppercase());
        self.show_toast(msg.clone());
        Ok(msg)
    }

    pub fn save_current_track_kit(&mut self) -> Result<String, String> {
        let count = self
            .sd_library
            .track_kits
            .iter()
            .filter(|k| k.id.starts_with("usr-kit-"))
            .count()
            + 1;
        let kit_id = format!("usr-kit-{count:02}");
        let kit_name = format!("User Kit {count:02}");
        let mut specs = Vec::new();
        for ti in 0..15 {
            let tr = &self.sequencer.tracks[ti];
            let mid = tr.active_machine_id().to_string();
            let pid = format!("{kit_id}-t{:02}", ti + 1);
            let pname = format!("K{count:02} T{:02} {}", ti + 1, mid.to_uppercase());
            let _ = self.sd_library.save_user_sound_preset(
                &pid,
                &pname,
                &mid,
                "UserKit",
                &tr.param_values,
            );
            let (sb, ss) = if mid == "ro" && tr.param_values.len() >= 2 {
                (Some(tr.param_values[0].max(0) as u32), Some(tr.param_values[1].max(0) as u32))
            } else {
                (None, None)
            };
            specs.push(crate::sdcard_library::TrackKitTrackSpec {
                index: ti,
                preset_id: pid,
                machine_id: Some(mid),
                sample_bank: sb,
                sample_slice: ss,
            });
        }
        let sample_kit_idx = if self.firmware.sample_rom_name.contains("A4 Dub") { 1 } else { 0 };
        self.sd_library
            .save_user_track_kit(&kit_id, &kit_name, sample_kit_idx, &specs)?;
        self.active_kit_name = kit_name.clone();
        let msg = format!("SAVED KIT: {}", kit_name.to_uppercase());
        self.show_toast(msg.clone());
        Ok(msg)
    }

    /// Processes a stereo audio buffer at `sample_rate` with incoming MIDI bytes.
    /// When `accept_audio_input` is false (instrument mode), incoming buffer contents are ignored
    /// and zeroed before feeding the DSP so host buffer garbage or CV/clock buses never leak in.
    pub fn process_audio(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        sample_rate: f32,
        incoming_midi: &[u8],
        host_bpm: Option<f32>,
        accept_audio_input: bool,
    ) {
        self.process_audio_synced(
            left,
            right,
            sample_rate,
            incoming_midi,
            host_bpm,
            None,
            accept_audio_input,
        );
    }

    /// Processes a stereo audio buffer with optional DAW transport quarter-note beat phase-lock.
    pub fn process_audio_synced(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        sample_rate: f32,
        incoming_midi: &[u8],
        host_bpm: Option<f32>,
        host_pos_beats: Option<f64>,
        accept_audio_input: bool,
    ) {
        // Capture live Track 16 / host audio input when input sampling is armed (even if Track 16 is muted!)
        if self.input_recording {
            self.input_record_sr = sample_rate;
            let max_frames = (sample_rate.max(8000.0) * 4.0) as usize;
            for (&l, &r) in left.iter().zip(right.iter()) {
                if self.input_record_buf.len() < max_frames {
                    self.input_record_buf.push(0.5 * (l + r));
                }
            }
            if self.input_record_buf.len() >= max_frames {
                let _ = self.finish_input_sampling();
            }
        }
        if !accept_audio_input {
            left.fill(0.0);
            right.fill(0.0);
        }
        self.engine.set_sample_rate(sample_rate);
        if let Some(bpm) = host_bpm {
            if bpm >= 30.0 && bpm <= 300.0 && (bpm - self.sequencer.bpm).abs() > 0.01 {
                self.sequencer.bpm = bpm;
                self.state_rev = self.state_rev.wrapping_add(1);
            }
        }

        // Tick toast timer
        let dt = left.len() as f32 / sample_rate.max(1.0);
        if let Some((_, rem)) = &mut self.toast {
            *rem -= dt;
            if *rem <= 0.0 {
                self.toast = None;
            }
        }

        self.midi_scratch.clear();
        self.daw_midi_out.clear();
        if !incoming_midi.is_empty() {
            self.midi_scratch.extend_from_slice(incoming_midi);
            // Process incoming DAW MIDI NoteOn/NoteOff (for Live Recording & Live Arp chords)
            // and incoming MIDI CCs (for SHIFT + Knob Click MIDI CC Map routing).
            let mut i = 0;
            while i + 2 < incoming_midi.len() {
                let status = incoming_midi[i];
                let kind = status & 0xF0;
                if kind == 0x90 || kind == 0x80 {
                    let note = incoming_midi[i + 1] & 0x7F;
                    let vel = incoming_midi[i + 2] & 0x7F;
                    let is_on = kind == 0x90 && vel > 0;
                    let tr = &mut self.sequencer.tracks[self.active_track];
                    if tr.mode == crate::sequencer::TrackPlayMode::Arp && !tr.is_drum {
                        if is_on {
                            if !tr.held_arp_notes.contains(&note) {
                                tr.held_arp_notes.push(note);
                            }
                        } else {
                            tr.held_arp_notes.retain(|&n| n != note);
                        }
                    }
                    if is_on {
                        tr.trigger_flash = 1.0;
                        if self.record_mode == RecordMode::Live && self.sequencer.playing {
                            let cur = tr.current_step;
                            let is_drum = tr.is_drum;
                            let pat = tr.active_pattern_data_mut();
                            if cur < pat.steps.len() {
                                pat.steps[cur].active = true;
                                if !is_drum {
                                    pat.steps[cur].note = note;
                                }
                                pat.steps[cur].velocity = vel.max(1);
                                self.state_rev = self.state_rev.wrapping_add(1);
                            }
                        }
                    }
                    i += 3;
                } else if kind == 0xB0 {
                    let cc_in = incoming_midi[i + 1];
                    let val7 = incoming_midi[i + 2].min(127);
                    for tr in &mut self.sequencer.tracks {
                        if tr.midi_cc_map.is_empty() {
                            continue;
                        }
                        let mid = tr.active_machine_id().to_string();
                        if let Some(mdef) = self.defs.machine_by_id(&mid) {
                            let ch = tr.midi_channel & 0x0F;
                            let base_cc = tr.base_cc;
                            for (&pidx, &mapped_cc) in &tr.midi_cc_map {
                                if mapped_cc == cc_in {
                                    if let Some(pdef) = mdef.parameters.get(pidx) {
                                        let max_v = pdef.max_value();
                                        let scaled = ((val7 as i32) * max_v) / 127;
                                        if tr.param_values.len() <= pidx {
                                            tr.param_values.resize(pidx + 1, pdef.def);
                                        }
                                        tr.param_values[pidx] = scaled;
                                        let dst_cc = base_cc.saturating_add(pdef.ctrl);
                                        self.midi_scratch.extend_from_slice(&[0xB0 | ch, dst_cc, val7]);
                                    }
                                }
                            }
                        }
                    }
                    i += 3;
                } else {
                    i += 1;
                }
            }
        }

        let erase_track = if self.func5_held && self.screen == Screen::Sound && !self.shift_held && !self.hyper_held {
            Some(self.active_track)
        } else {
            None
        };
        let erase_all = self.func5_held && self.screen == Screen::Sound && (self.shift_held || self.hyper_held);

        self.sequencer.advance_with_host_and_daw_out(
            left.len(),
            sample_rate,
            &self.defs,
            erase_track,
            erase_all,
            host_pos_beats,
            &mut self.midi_scratch,
            &mut self.daw_midi_out,
        );

        if !self.midi_scratch.is_empty() {
            self.engine.queue_midi(&self.midi_scratch);
        }

        self.engine.process_stereo(
            left,
            right,
            &[0.0; 4],
            &[0; 2],
            self.sequencer.bpm,
            self.sequencer.time_sig_top,
        );

        if self.global_fx.master_muted {
            left.fill(0.0);
            right.fill(0.0);
        } else {
            // Transparent analog-style safety ceiling above 0.88 (-1.1 dBFS):
            // bit-identical below 0.88, smoothly saturates peaks toward ±0.98 so dense
            // multi-track kits (e.g. A4 Dub / 14-Track Sampler) never digitally clip host buses.
            const KNEE: f32 = 0.88;
            const HEADROOM: f32 = 0.10;
            for s in left.iter_mut().chain(right.iter_mut()) {
                let x = *s;
                if !x.is_finite() {
                    *s = 0.0;
                } else if x > KNEE {
                    *s = KNEE + HEADROOM * ((x - KNEE) / HEADROOM).tanh();
                } else if x < -KNEE {
                    *s = -KNEE - HEADROOM * ((-x - KNEE) / HEADROOM).tanh();
                }
            }
        }

        // Track output meters with smooth decay
        let mut pl = 0.0f32;
        let mut pr = 0.0f32;
        for (&l, &r) in left.iter().zip(right.iter()) {
            pl = pl.max(l.abs());
            pr = pr.max(r.abs());
        }
        self.peak_l = pl.max(self.peak_l * 0.92);
        self.peak_r = pr.max(self.peak_r * 0.92);
    }

    pub fn press_button(&mut self, btn: ButtonId) -> UiAction {
        self.state_rev = self.state_rev.wrapping_add(1);
        if self.screen == Screen::BootSplash {
            self.screen = Screen::Sound;
        }
        let mut action = UiAction::None;

        match btn {
            ButtonId::Shift => self.shift_held = true,
            ButtonId::Hyper => self.hyper_held = true,
            ButtonId::Func3 => {
                self.func3_held = true;
                if self.shift_held {
                    if !self.engine.is_groovebox() {
                        // In standalone CTAG plugin mode, SHIFT+X cycles factory SD patches!
                        self.cycle_ctag_plugin_patch(1);
                    } else if self.screen == Screen::SoundPresetBrowser {
                        self.screen = Screen::Sound;
                    } else {
                        // Official TBD-16: SHIFT + FUNC3 opens Sound Preset browser!
                        self.open_sound_preset_browser();
                    }
                } else if !self.engine.is_groovebox() {
                    self.screen = Screen::CtagPluginControl;
                } else {
                    self.screen = match self.screen {
                        Screen::Sound => Screen::TrackMixer,
                        Screen::TrackMixer => Screen::TrackParams,
                        _ => Screen::Sound,
                    };
                }
            }
            ButtonId::Func4 => {
                self.func4_held = true;
                if self.shift_held {
                    // Official TBD-16: SHIFT + FUNC4 opens Track Kit / Track Preset browser!
                    self.overlay = Overlay::None;
                    if self.screen == Screen::TrackKitBrowser {
                        self.screen = Screen::Sound;
                    } else {
                        self.screen = Screen::TrackKitBrowser;
                    }
                } else {
                    self.screen = Screen::PatternSelect;
                }
            }
            ButtonId::Func5 => {
                self.func5_held = true;
                if self.screen == Screen::PatternSelect {
                    let pat = self.pattern_cursor.min(NUM_PATTERNS - 1);
                    if self.shift_held {
                        for t in &mut self.sequencer.tracks {
                            t.active_pattern = pat;
                        }
                        self.show_toast(format!("ALL -> P{}", pat + 1));
                    } else {
                        self.sequencer.tracks[self.active_track].active_pattern = pat;
                        self.show_toast(format!("T{} -> P{}", self.active_track + 1, pat + 1));
                    }
                } else if self.screen == Screen::ProjectMenu {
                    action = self.activate_project_menu_item();
                } else if self.screen == Screen::SoundPresetBrowser {
                    self.apply_selected_sound_preset(true);
                    self.screen = Screen::Sound;
                } else if self.screen == Screen::TrackKitBrowser {
                    self.apply_selected_track_kit();
                    self.screen = Screen::Sound;
                } else if self.screen == Screen::SdSampleBrowser {
                    self.apply_selected_sd_sample();
                    self.screen = Screen::Sound;
                } else if self.screen == Screen::CtagPluginBrowser {
                    if let Some(pid) = self.ctag_plugins.get(self.ctag_plugin_cursor).cloned() {
                        let _ = self.switch_ctag_plugin(&pid);
                    }
                }
            }
            ButtonId::Func6 => {
                // Quick Track Select toggle / Confirm action (SHIFT+b opens Quick Jump overlay)
                if self.shift_held {
                    self.overlay = if self.overlay == Overlay::MixerSelect {
                        Overlay::None
                    } else {
                        Overlay::MixerSelect
                    };
                } else if self.screen == Screen::ProjectMenu {
                    action = self.activate_project_menu_item();
                } else if self.screen == Screen::SoundPresetBrowser {
                    self.apply_selected_sound_preset(true);
                    self.screen = Screen::Sound;
                } else if self.screen == Screen::TrackKitBrowser {
                    self.apply_selected_track_kit();
                    self.screen = Screen::Sound;
                } else if self.screen == Screen::SdSampleBrowser {
                    self.apply_selected_sd_sample();
                    self.screen = Screen::Sound;
                } else if self.screen == Screen::CtagPluginBrowser {
                    if let Some(pid) = self.ctag_plugins.get(self.ctag_plugin_cursor).cloned() {
                        let _ = self.switch_ctag_plugin(&pid);
                    }
                } else {
                    self.overlay = if self.overlay == Overlay::TrackSelect {
                        Overlay::None
                    } else {
                        Overlay::TrackSelect
                    };
                }
            }
            ButtonId::Func1 => {
                self.overlay = Overlay::None;
                if self.shift_held {
                    self.screen = Screen::CtagPluginBrowser;
                } else {
                    self.screen = if self.screen == Screen::ProjectMenu {
                        if self.engine.is_groovebox() {
                            Screen::Sound
                        } else {
                            Screen::CtagPluginControl
                        }
                    } else {
                        Screen::ProjectMenu
                    };
                }
            }
            ButtonId::Func2 => {
                self.overlay = Overlay::None;
                if self.shift_held {
                    self.screen = Screen::Fx1;
                } else {
                    self.screen = match self.screen {
                        Screen::GlobalSound | Screen::Mixer | Screen::Tempo | Screen::Fx1 | Screen::Fx2 | Screen::Master => {
                            if self.engine.is_groovebox() {
                                Screen::Sound
                            } else {
                                Screen::CtagPluginControl
                            }
                        }
                        _ => Screen::GlobalSound,
                    };
                }
            }
            ButtonId::Play => {
                self.sequencer.playing = !self.sequencer.playing;
                if self.sequencer.playing {
                    self.sequencer.reset_playhead();
                } else {
                    self.stop_all_notes();
                }
            }
            ButtonId::Rec => {
                if self.hyper_held {
                    if self.input_recording {
                        let _ = self.finish_input_sampling();
                    } else {
                        self.start_input_sampling();
                    }
                } else {
                    self.record_mode = match self.record_mode {
                        RecordMode::Off => RecordMode::Live,
                        RecordMode::Live => RecordMode::Step,
                        RecordMode::Step => RecordMode::Off,
                    };
                }
            }
            ButtonId::Left => self.handle_arrow(-1, 0),
            ButtonId::Right => self.handle_arrow(1, 0),
            ButtonId::Up => self.handle_arrow(0, -1),
            ButtonId::Down => self.handle_arrow(0, 1),
            ButtonId::Step(idx) => {
                let s = (idx as usize).min(15);
                self.held_step = Some(s);
                self.handle_step_press(s);
            }
        }

        self.refresh_oled_and_leds();
        action
    }

    pub fn release_button(&mut self, btn: ButtonId) {
        match btn {
            ButtonId::Shift => self.shift_held = false,
            ButtonId::Hyper => self.hyper_held = false,
            ButtonId::Func3 => self.func3_held = false,
            ButtonId::Func4 => {
                self.func4_held = false;
                if self.overlay == Overlay::MixerSelect {
                    self.overlay = Overlay::None;
                }
            }
            ButtonId::Func5 => self.func5_held = false,
            ButtonId::Step(idx) => {
                let s = idx as usize;
                if self.held_step == Some(s) {
                    self.held_step = None;
                }
                if let Overlay::StepEditor(es) = self.overlay {
                    if es == s {
                        self.overlay = Overlay::None;
                    }
                }
                // Note-off for chromatic synth keyboard playback
                if self.record_mode != RecordMode::Step && self.overlay == Overlay::None {
                    let tr = &mut self.sequencer.tracks[self.active_track];
                    if !tr.is_drum {
                        if let Some(note) = step_to_chromatic_note(s, self.synth_octave) {
                            tr.held_arp_notes.retain(|&n| n != note);
                            self.engine
                                .queue_midi(&[0x80 | (tr.midi_channel & 0x0F), note, 0]);
                        }
                    }
                }
            }
            _ => {}
        }
        self.refresh_oled_and_leds();
    }

    fn activate_project_menu_item(&mut self) -> UiAction {
        match self.project_cursor {
            0 => {
                self.open_sound_preset_browser();
                UiAction::None
            }
            1 => {
                self.screen = Screen::TrackKitBrowser;
                UiAction::None
            }
            2 => {
                self.screen = Screen::SdSampleBrowser;
                UiAction::None
            }
            3 => {
                self.screen = Screen::CtagPluginBrowser;
                UiAction::None
            }
            4 => {
                if self.input_recording {
                    let _ = self.finish_input_sampling();
                } else {
                    self.start_input_sampling();
                }
                self.screen = Screen::Sound;
                UiAction::None
            }
            5 => {
                let _ = self.save_active_track_preset();
                self.screen = Screen::Sound;
                UiAction::None
            }
            6 => {
                let _ = self.save_current_track_kit();
                self.screen = Screen::Sound;
                UiAction::None
            }
            7 => {
                self.sequencer.midi_out_all_tracks = !self.sequencer.midi_out_all_tracks;
                self.show_toast(if self.sequencer.midi_out_all_tracks {
                    "MIDI OUT: ALL TRKS"
                } else {
                    "MIDI OUT: EXT ONLY"
                });
                UiAction::None
            }
            8 => UiAction::OpenWavSampleFilePicker,
            9 => UiAction::OpenFirmwareFilePicker,
            10 => UiAction::OpenSampleRomFilePicker,
            11 => {
                // Toggle between factory sample kits (0: Default, 1: A4 Dub)
                let next_kit = if self.firmware.sample_rom_name.contains("A4 Dub") { 0 } else { 1 };
                if self.engine.set_active_sample_kit(next_kit).is_ok() {
                    let label = if next_kit == 0 { "Kit: Default" } else { "Kit: A4 Dub" };
                    self.firmware.sample_rom_name = label.to_string();
                    self.show_toast(label.to_uppercase());
                }
                UiAction::None
            }
            12 => UiAction::OpenPresetFilePicker,
            13 => {
                self.screen = Screen::FirmwareInfo;
                UiAction::None
            }
            14 => {
                self.sequencer.load_demo_pattern();
                self.show_toast("6 GROOVES IN P1-P6");
                self.screen = Screen::Sound;
                UiAction::None
            }
            15 => {
                self.sequencer.clear_all_patterns();
                self.show_toast("PATTERNS CLEARED");
                self.screen = Screen::Sound;
                UiAction::None
            }
            16 => {
                let _ = self.switch_ctag_plugin("GrooveBoxRack");
                UiAction::None
            }
            _ => UiAction::None,
        }
    }

    pub fn open_sound_preset_browser(&mut self) {
        self.overlay = Overlay::None;
        let machines = &self.sequencer.tracks[self.active_track].available_machines;
        let count = self.sd_library.presets_for_machines(machines).len();
        if count == 0 {
            self.cycle_active_track_machine(1);
            return;
        }
        if self.sound_preset_cursor >= count {
            self.sound_preset_cursor = 0;
        }
        self.screen = Screen::SoundPresetBrowser;
    }

    pub fn audition_active_track(&mut self) {
        let tr = &mut self.sequencer.tracks[self.active_track];
        let note = if tr.is_drum { tr.drum_note } else { 48 };
        self.engine
            .queue_midi(&[0x90 | (tr.midi_channel & 0x0F), note, 118]);
        tr.trigger_flash = 1.0;
    }

    fn apply_preset_to_track(&mut self, track_idx: usize, preset: &SoundPresetEntry) {
        if track_idx >= 15 {
            return;
        }
        let tr = &mut self.sequencer.tracks[track_idx];
        if let Some(pos) = tr.available_machines.iter().position(|m| m == &preset.machine_id) {
            tr.machine_idx = pos;
        }
        tr.param_values = preset.param_values.clone();
        let ch = tr.midi_channel & 0x0F;
        let base_cc = tr.base_cc;
        let vm = if preset.volmult > 0.0 {
            preset.volmult
        } else {
            self.sd_library.volmult_for_machine(&preset.machine_id)
        };
        let _ = self
            .engine
            .set_track_machine(track_idx as u8, &preset.machine_id, vm);
        if preset.machine_id == "ro" {
            if let Some(bank) = preset.sample_bank {
                if !tr.param_values.is_empty() {
                    tr.param_values[0] = bank as i32;
                }
            }
            if let Some(slice) = preset.sample_slice {
                if tr.param_values.len() >= 2 {
                    tr.param_values[1] = slice as i32;
                }
            }
            if tr.param_values.len() > 10 && tr.param_values[10] == 64 {
                tr.param_values[10] = 96;
            }
            if tr.param_values.len() > 11 && tr.param_values[11] == 0 {
                tr.param_values[11] = 64;
            }
        }
        if let Some(mdef) = self.defs.machine_by_id(&preset.machine_id) {
            for (pidx, pdef) in mdef.parameters.iter().enumerate() {
                if let Some(&val) = tr.param_values.get(pidx) {
                    let cc = base_cc.saturating_add(pdef.ctrl);
                    let cc_val = pdef.to_midi_cc7(val);
                    self.engine.queue_midi(&[0xB0 | ch, cc, cc_val]);
                }
            }
        }
        if preset.machine_id == "ro" {
            let ch_prefix = format!("ch{}_smp", track_idx + 1);
            if let Some(bank) = preset.sample_bank {
                let _ = self.engine.set_param(&format!("{ch_prefix}_bank"), (bank * 32) as i32);
            }
            if let Some(slice) = preset.sample_slice {
                let _ = self.engine.set_param(&format!("{ch_prefix}_slice"), (slice * 32) as i32);
            }
            let _ = self.engine.set_param(&format!("{ch_prefix}_speed"), 3072);
            let _ = self.engine.set_param(&format!("{ch_prefix}_pitch"), 2048);
        }
    }

    pub fn apply_selected_sound_preset(&mut self, audition: bool) {
        let machines = self.sequencer.tracks[self.active_track].available_machines.clone();
        let presets: Vec<SoundPresetEntry> = self
            .sd_library
            .presets_for_machines(&machines)
            .into_iter()
            .cloned()
            .collect();
        if let Some(preset) = presets.get(self.sound_preset_cursor) {
            let name = preset.name.clone();
            self.apply_preset_to_track(self.active_track, preset);
            self.param_page = 0;
            self.show_toast(name.to_uppercase());
            if audition {
                self.audition_active_track();
            }
        }
    }

    pub fn apply_selected_track_kit(&mut self) {
        let Some(kit) = self.sd_library.track_kits.get(self.track_kit_cursor).cloned() else {
            return;
        };
        if self.engine.set_active_sample_kit(kit.sample_kit_index).is_ok() {
            self.firmware.sample_rom_name = if kit.sample_kit_index == 1 {
                "Kit: A4 Dub".to_string()
            } else {
                "Kit: Default".to_string()
            };
        }
        if !self.engine.is_groovebox() {
            let _ = self.switch_ctag_plugin("GrooveBoxRack");
        }
        for spec in &kit.tracks {
            if spec.index >= 15 {
                continue;
            }
            if let Some(mut preset) = self.sd_library.preset_by_id(&spec.preset_id).cloned() {
                if let Some(b) = spec.sample_bank {
                    preset.sample_bank = Some(b);
                    if preset.machine_id == "ro" && !preset.param_values.is_empty() {
                        preset.param_values[0] = b as i32;
                    }
                }
                if let Some(s) = spec.sample_slice {
                    preset.sample_slice = Some(s);
                    if preset.machine_id == "ro" && preset.param_values.len() >= 2 {
                        preset.param_values[1] = s as i32;
                    }
                }
                self.apply_preset_to_track(spec.index, &preset);
            } else if let Some(ref mid) = spec.machine_id {
                let vm = self.sd_library.volmult_for_machine(mid);
                let _ = self.engine.set_track_machine(spec.index as u8, mid, vm);
                if let Some(pos) = self.sequencer.tracks[spec.index]
                    .available_machines
                    .iter()
                    .position(|m| m == mid)
                {
                    self.sequencer.tracks[spec.index].machine_idx = pos;
                }
            }
        }
        self.active_kit_name = kit.name.clone();
        self.show_toast(format!("KIT: {}", kit.name.to_uppercase()));
        self.audition_active_track();
    }

    pub fn apply_selected_sd_sample(&mut self) {
        let Some(sample) = self.sd_library.samples.get(self.sd_sample_cursor).cloned() else {
            return;
        };
        if let Err(err) = self.load_firmware_file(&sample.path) {
            let short: String = err.chars().take(15).collect();
            self.show_toast(format!("ERR: {short}"));
        }
    }

    pub fn cycle_ctag_plugin_patch(&mut self, dir: i32) {
        let pid = self.firmware.active_plugin_id.clone();
        let Some(patches) = self.sd_library.plugin_patches.get(&pid).cloned() else {
            self.show_toast("NO SD PATCHES");
            return;
        };
        if patches.is_empty() {
            return;
        }
        self.ctag_patch_idx =
            (self.ctag_patch_idx as i32 + dir).rem_euclid(patches.len() as i32) as usize;
        let patch = &patches[self.ctag_patch_idx];
        for (param_id, val) in &patch.params {
            let _ = self.engine.set_param(param_id, *val);
        }
        self.ctag_active_params = self.engine.get_param_specs();
        self.show_toast(format!(
            "P{}/{}: {}",
            self.ctag_patch_idx + 1,
            patches.len(),
            patch.name.to_uppercase()
        ));
    }

    fn handle_arrow(&mut self, dx: i32, dy: i32) {
        if matches!(self.overlay, Overlay::StepEditor(_)) {
            if dx != 0 || dy != 0 {
                self.step_editor_page = 1 - (self.step_editor_page & 1);
            }
            return;
        }
        if matches!(self.overlay, Overlay::ParamEditor { .. } | Overlay::MidiCcMap { .. }) {
            self.overlay = Overlay::None;
            return;
        }
        if self.hyper_held && dy < 0 {
            // HYPER + Up toggles Solo on active track!
            self.toggle_track_solo(self.active_track);
            return;
        }
        if self.shift_held && dy > 0 {
            // SHIFT + Down toggles track mute
            let t = &mut self.sequencer.tracks[self.active_track];
            t.muted = !t.muted;
            let muted = t.muted;
            self.sync_track_mutes_to_engine();
            self.show_toast(format!(
                "T{} {}",
                self.active_track + 1,
                if muted { "MUTED" } else { "ACTIVE" }
            ));
            return;
        }
        if self.shift_held && dy < 0 {
            // SHIFT + Up opens quick Track Select overlay
            self.overlay = if self.overlay == Overlay::TrackSelect {
                Overlay::None
            } else {
                Overlay::TrackSelect
            };
            return;
        }
        if self.shift_held && dx != 0 {
            self.step_page = (self.step_page as i32 + dx).rem_euclid(4) as usize;
            self.show_toast(format!("STEPS {}-{}", self.step_page * 16 + 1, self.step_page * 16 + 16));
            return;
        }

        match self.screen {
            Screen::ProjectMenu => {
                if dy != 0 {
                    let n = PROJECT_MENU_ITEMS.len() as i32;
                    self.project_cursor = (self.project_cursor as i32 + dy).rem_euclid(n) as usize;
                }
            }
            Screen::SoundPresetBrowser => {
                let n = self
                    .sd_library
                    .presets_for_machines(&self.sequencer.tracks[self.active_track].available_machines)
                    .len();
                if dy != 0 && n > 0 {
                    self.sound_preset_cursor =
                        (self.sound_preset_cursor as i32 + dy).rem_euclid(n as i32) as usize;
                    self.apply_selected_sound_preset(true);
                } else if dx != 0 {
                    // Left/Right switches active track while staying in Sound Preset browser!
                    self.active_track = (self.active_track as i32 + dx).rem_euclid(15) as usize;
                    self.sound_preset_cursor = 0;
                }
            }
            Screen::TrackKitBrowser => {
                let n = self.sd_library.track_kits.len();
                if dy != 0 && n > 0 {
                    self.track_kit_cursor =
                        (self.track_kit_cursor as i32 + dy).rem_euclid(n as i32) as usize;
                }
            }
            Screen::SdSampleBrowser => {
                let n = self.sd_library.samples.len();
                if n > 0 {
                    let delta = if dy != 0 { dy } else if dx != 0 { dx * 12 } else { 0 };
                    if delta != 0 {
                        self.sd_sample_cursor =
                            (self.sd_sample_cursor as i32 + delta).rem_euclid(n as i32) as usize;
                    }
                }
            }
            Screen::CtagPluginBrowser => {
                if dy != 0 && !self.ctag_plugins.is_empty() {
                    let n = self.ctag_plugins.len() as i32;
                    self.ctag_plugin_cursor = (self.ctag_plugin_cursor as i32 + dy).rem_euclid(n) as usize;
                }
            }
            Screen::CtagPluginControl => {
                if dy != 0 {
                    let pages = (self.ctag_active_params.len().max(1) + 3) / 4;
                    self.ctag_param_page = (self.ctag_param_page as i32 + dy).rem_euclid(pages as i32) as usize;
                } else if dx != 0 {
                    // Left/Right cycles factory SD card patches for the active CTAG plugin!
                    self.cycle_ctag_plugin_patch(dx);
                }
            }
            Screen::GlobalSound => {
                if dx > 0 {
                    self.screen = Screen::Mixer;
                } else if dx < 0 {
                    self.screen = Screen::Tempo;
                }
            }
            Screen::Mixer => {
                if dy != 0 {
                    self.mixer_param_row = (self.mixer_param_row as i32 + dy).rem_euclid(5) as usize;
                }
                if dx > 0 {
                    if self.mixer_group_page < 3 {
                        self.mixer_group_page += 1;
                    } else {
                        self.mixer_group_page = 0;
                        self.screen = Screen::Tempo;
                    }
                } else if dx < 0 {
                    if self.mixer_group_page > 0 {
                        self.mixer_group_page -= 1;
                    } else {
                        self.screen = Screen::GlobalSound;
                    }
                }
            }
            Screen::Tempo => {
                if dx > 0 {
                    self.screen = Screen::GlobalSound;
                } else if dx < 0 {
                    self.screen = Screen::Mixer;
                }
            }
            Screen::Fx1 => {
                if dy != 0 {
                    self.fx1_page = (self.fx1_page as i32 + dy).rem_euclid(3) as usize;
                } else if dx > 0 {
                    self.screen = Screen::Fx2;
                } else if dx < 0 {
                    self.active_track = 15;
                    self.screen = Screen::Sound;
                }
            }
            Screen::Fx2 => {
                if dy != 0 {
                    self.fx2_page = (self.fx2_page as i32 + dy).rem_euclid(2) as usize;
                } else if dx > 0 {
                    self.screen = Screen::Master;
                } else if dx < 0 {
                    self.screen = Screen::Fx1;
                }
            }
            Screen::Master => {
                if dy != 0 {
                    self.master_page = (self.master_page as i32 + dy).rem_euclid(2) as usize;
                } else if dx > 0 {
                    self.active_track = 0;
                    self.screen = Screen::Sound;
                } else if dx < 0 {
                    self.screen = Screen::Fx2;
                }
            }
            Screen::PatternSelect => {
                if dy != 0 {
                    self.pattern_cursor =
                        (self.pattern_cursor as i32 + dy).rem_euclid(NUM_PATTERNS as i32) as usize;
                }
                if dx != 0 {
                    self.active_track =
                        (self.active_track as i32 + dx).rem_euclid(NUM_TRACKS as i32) as usize;
                }
            }
            Screen::Sound | Screen::TrackMixer | Screen::TrackParams => {
                if dx != 0 {
                    if self.active_track == 0 && dx < 0 {
                        self.screen = Screen::Master;
                    } else if self.active_track == 15 && dx > 0 {
                        self.screen = Screen::Fx1;
                    } else {
                        self.active_track = (self.active_track as i32 + dx).clamp(0, 15) as usize;
                        self.param_page = 0;
                    }
                }
                if dy != 0 && self.screen == Screen::Sound {
                    let count = self.active_track_param_count();
                    let pages = ((count.max(1) + 3) / 4).max(1);
                    self.param_page = (self.param_page as i32 + dy).rem_euclid(pages as i32) as usize;
                } else if dy != 0 && self.screen == Screen::TrackParams {
                    self.track_params_page = (self.track_params_page as i32 + dy).rem_euclid(2) as usize;
                }
            }
            Screen::BootSplash => {
                self.screen = Screen::Sound;
            }
            Screen::FirmwareInfo => {
                if dx != 0 || dy != 0 {
                    self.screen = Screen::ProjectMenu;
                }
            }
        }
    }

    fn handle_step_press(&mut self, s: usize) {
        if matches!(self.overlay, Overlay::StepEditor(_)) {
            let step_idx = self.step_page * 16 + s;
            if self.overlay == Overlay::StepEditor(step_idx) {
                self.overlay = Overlay::None;
            } else {
                self.overlay = Overlay::StepEditor(step_idx);
            }
            return;
        }

        if self.overlay == Overlay::TrackSelect {
            if self.hyper_held {
                self.toggle_track_solo(s);
            } else if self.shift_held {
                let t = &mut self.sequencer.tracks[s];
                t.muted = !t.muted;
                self.sync_track_mutes_to_engine();
            } else {
                self.active_track = s;
                self.param_page = 0;
                self.overlay = Overlay::None;
                if self.engine.is_groovebox() {
                    self.screen = Screen::Sound;
                }
            }
            return;
        }

        if self.overlay == Overlay::MixerSelect {
            match s {
                0 => self.overlay = Overlay::TrackSelect,
                1 => {
                    self.overlay = Overlay::None;
                    self.screen = Screen::PatternSelect;
                }
                2 => {
                    self.overlay = Overlay::None;
                    self.screen = Screen::Mixer;
                }
                3 => {
                    self.overlay = Overlay::None;
                    self.screen = Screen::Tempo;
                }
                4 => {
                    self.overlay = Overlay::None;
                    self.screen = Screen::Master;
                }
                5 => {
                    self.overlay = Overlay::None;
                    self.screen = Screen::Fx1;
                }
                _ => {}
            }
            return;
        }

        if self.screen == Screen::PatternSelect {
            if self.shift_held && s < NUM_PATTERNS {
                // SHIFT + Step 1..6 on PatternSelect: Quantized Global Pattern Launch across all 16 tracks!
                let queued = self.sequencer.queue_global_pattern(s);
                self.pattern_cursor = s;
                self.show_toast(if queued {
                    format!("QUEUED ALL -> P{}", s + 1)
                } else {
                    format!("ALL TRKS -> P{}", s + 1)
                });
                return;
            } else if self.hyper_held && s < NUM_PATTERNS {
                // HYPER + Step 1..6 on PatternSelect: Immediate Global Pattern Launch!
                self.sequencer.launch_global_pattern_now(s);
                self.pattern_cursor = s;
                self.show_toast(format!("LAUNCH ALL -> P{}", s + 1));
                return;
            }
            let t = &mut self.sequencer.tracks[s];
            t.muted = !t.muted;
            self.sync_track_mutes_to_engine();
            return;
        }

        if self.screen == Screen::Mixer {
            if self.hyper_held {
                self.toggle_track_solo(s);
            } else {
                let t = &mut self.sequencer.tracks[s];
                t.muted = !t.muted;
                self.sync_track_mutes_to_engine();
            }
            return;
        }

        if self.record_mode == RecordMode::Step {
            let step_idx = self.step_page * 16 + s;
            if self.shift_held {
                // SHIFT + Step opens Step Editor overlay (Note/Vel/Gate/Prob + Ratchets/Microtiming)!
                self.step_editor_page = 0;
                self.overlay = Overlay::StepEditor(step_idx);
                return;
            }
            let tr = &mut self.sequencer.tracks[self.active_track];
            let is_drum = tr.is_drum;
            let drum_note = tr.drum_note;
            let ch = tr.midi_channel & 0x0F;
            let pat = tr.active_pattern_data_mut();
            if step_idx < pat.steps.len() {
                pat.steps[step_idx].active = !pat.steps[step_idx].active;
                let now_active = pat.steps[step_idx].active;
                let step_note = pat.steps[step_idx].note;
                if now_active {
                    let note = if is_drum { drum_note } else { step_note };
                    self.engine.queue_midi(&[0x90 | ch, note, 110]);
                    tr.trigger_flash = 1.0;
                }
            }
        } else {
            // Live performance / audition mode
            let tr = &mut self.sequencer.tracks[self.active_track];
            if tr.is_drum {
                if s >= 8 {
                    let drum_track = s - 8;
                    self.active_track = drum_track;
                    self.param_page = 0;
                    let dt = &mut self.sequencer.tracks[drum_track];
                    self.engine.queue_midi(&[0x90 | (dt.midi_channel & 0x0F), dt.drum_note, 118]);
                    dt.trigger_flash = 1.0;
                    if self.record_mode == RecordMode::Live && self.sequencer.playing {
                        let cur = dt.current_step;
                        dt.active_pattern_data_mut().steps[cur].active = true;
                    }
                } else {
                    self.active_track = s;
                    self.param_page = 0;
                    let dt = &mut self.sequencer.tracks[s];
                    self.engine.queue_midi(&[0x90 | (dt.midi_channel & 0x0F), dt.drum_note, 110]);
                    dt.trigger_flash = 1.0;
                }
            } else if s == 0 {
                self.synth_octave = (self.synth_octave - 1).clamp(-2, 2);
                self.show_toast(format!("OCTAVE {}", self.synth_octave));
            } else if s == 7 {
                self.synth_octave = (self.synth_octave + 1).clamp(-2, 2);
                self.show_toast(format!("OCTAVE {}", self.synth_octave));
            } else if let Some(note) = step_to_chromatic_note(s, self.synth_octave) {
                if tr.mode == crate::sequencer::TrackPlayMode::Arp
                    && !tr.held_arp_notes.contains(&note)
                {
                    tr.held_arp_notes.push(note);
                }
                self.engine.queue_midi(&[0x90 | (tr.midi_channel & 0x0F), note, 112]);
                tr.trigger_flash = 1.0;
                if self.record_mode == RecordMode::Live && self.sequencer.playing {
                    let cur = tr.current_step;
                    let st = &mut tr.active_pattern_data_mut().steps[cur];
                    st.active = true;
                    st.note = note;
                    st.velocity = 112;
                }
            }
        }
    }

    pub fn turn_encoder(&mut self, enc: EncoderId, raw_delta: i32) {
        if raw_delta == 0 {
            return;
        }
        self.state_rev = self.state_rev.wrapping_add(1);
        if self.screen == Screen::BootSplash {
            self.screen = Screen::Sound;
        }
        let col = enc.index();
        self.last_touched_knob = Some(col);
        self.encoder_angles[col] += raw_delta as f32 * 0.14;

        let step = if self.hyper_held {
            raw_delta.signum()
        } else {
            raw_delta + (raw_delta * raw_delta.abs()) / 6
        };

        if self.global_fx.master_muted && col != 3 {
            return;
        }

        // Handle knob overlays first (Step Editor, Parameter Editor & MIDI CC Map overlays)
        match self.overlay {
            Overlay::StepEditor(step_idx) => {
                let tr = &mut self.sequencer.tracks[self.active_track];
                let pat = tr.active_pattern_data_mut();
                if let Some(st) = pat.steps.get_mut(step_idx) {
                    if self.step_editor_page == 0 {
                        match col {
                            0 => {
                                st.note = (st.note as i32 + raw_delta.signum()).clamp(0, 127) as u8;
                            }
                            1 => {
                                let d = if self.hyper_held { raw_delta.signum() } else { step * 2 };
                                st.velocity = (st.velocity as i32 + d).clamp(1, 127) as u8;
                            }
                            2 => {
                                st.gate_steps = (st.gate_steps as i32 + raw_delta.signum()).clamp(1, 16) as u8;
                            }
                            3 => {
                                let d = if self.hyper_held { raw_delta.signum() } else { raw_delta.signum() * 5 };
                                st.probability = (st.probability as i32 + d).clamp(0, 100) as u8;
                            }
                            _ => {}
                        }
                    } else {
                        match col {
                            0 => {
                                st.ratchets = (st.ratchets as i32 + raw_delta.signum()).clamp(1, 8) as u8;
                            }
                            1 => {
                                let d = if self.hyper_held { raw_delta.signum() } else { raw_delta.signum() * 5 };
                                st.micro_timing = (st.micro_timing as i32 + d).clamp(-50, 50) as i8;
                            }
                            3 => {
                                st.active = raw_delta > 0;
                            }
                            _ => {}
                        }
                    }
                }
                self.refresh_oled_and_leds();
                return;
            }
            Overlay::ParamEditor { param_idx, .. } => {
                let tr = &mut self.sequencer.tracks[self.active_track];
                let entry = tr.param_auto.entry(param_idx).or_insert_with(ParamAutomation::default);
                match col {
                    0 => {
                        entry.mode = if raw_delta > 0 { entry.mode.next() } else { entry.mode.prev() };
                    }
                    1 => {
                        let d = if self.hyper_held { raw_delta.signum() } else { step * 2 };
                        entry.amount = (entry.amount + d).clamp(-127, 127);
                    }
                    2 => {
                        entry.speed = (entry.speed as i32 + raw_delta.signum()).clamp(1, 64) as u8;
                    }
                    3 => {
                        entry.period_steps =
                            (entry.period_steps as i32 + raw_delta.signum()).clamp(1, 64) as u8;
                    }
                    _ => {}
                }
                self.refresh_oled_and_leds();
                return;
            }
            Overlay::MidiCcMap { param_idx, .. } => {
                let tr = &mut self.sequencer.tracks[self.active_track];
                let cur: i32 = tr.midi_cc_map.get(&param_idx).map(|&c| c as i32).unwrap_or(-1);
                let next = (cur + raw_delta.signum()).clamp(-1, 127);
                if next < 0 {
                    tr.midi_cc_map.remove(&param_idx);
                } else {
                    tr.midi_cc_map.insert(param_idx, next as u8);
                }
                self.refresh_oled_and_leds();
                return;
            }
            _ => {}
        }

        match self.screen {
            Screen::ProjectMenu => {
                let n = PROJECT_MENU_ITEMS.len() as i32;
                self.project_cursor =
                    (self.project_cursor as i32 + raw_delta.signum()).rem_euclid(n) as usize;
            }
            Screen::SoundPresetBrowser => {
                let n = self
                    .sd_library
                    .presets_for_machines(&self.sequencer.tracks[self.active_track].available_machines)
                    .len();
                if n > 0 {
                    self.sound_preset_cursor =
                        (self.sound_preset_cursor as i32 + raw_delta.signum()).rem_euclid(n as i32)
                            as usize;
                    self.apply_selected_sound_preset(true);
                }
            }
            Screen::TrackKitBrowser => {
                let n = self.sd_library.track_kits.len();
                if n > 0 {
                    self.track_kit_cursor =
                        (self.track_kit_cursor as i32 + raw_delta.signum()).rem_euclid(n as i32)
                            as usize;
                }
            }
            Screen::SdSampleBrowser => {
                let n = self.sd_library.samples.len();
                if n > 0 {
                    let jump = if col >= 2 { raw_delta.signum() * 8 } else { raw_delta.signum() };
                    self.sd_sample_cursor =
                        (self.sd_sample_cursor as i32 + jump).rem_euclid(n as i32) as usize;
                }
            }
            Screen::CtagPluginBrowser => {
                if !self.ctag_plugins.is_empty() {
                    let n = self.ctag_plugins.len() as i32;
                    self.ctag_plugin_cursor = (self.ctag_plugin_cursor as i32 + raw_delta.signum())
                        .rem_euclid(n) as usize;
                }
            }
            Screen::CtagPluginControl => {
                let idx = self.ctag_param_page * 4 + col;
                if let Some(spec) = self.ctag_active_params.get_mut(idx) {
                    let span = (spec.max - spec.min).max(1);
                    let scaled = if self.hyper_held {
                        raw_delta.signum()
                    } else {
                        step * (span / 64).max(1)
                    };
                    spec.current = (spec.current + scaled).clamp(spec.min, spec.max);
                    let id = spec.id.clone();
                    let val = spec.current;
                    let _ = self.engine.set_param(&id, val);
                }
            }
            Screen::Sound => {
                let pidx = self.param_page * 4 + col;
                let machine_id = self.sequencer.tracks[self.active_track]
                    .active_machine_id()
                    .to_string();
                if let Some(mdef) = self.defs.machine_by_id(&machine_id).cloned() {
                    if let Some(pdef) = mdef.parameters.get(pidx) {
                        let max_v = pdef.max_value();
                        // Official TBD-16 knob acceleration:
                        // - HYPER held: ±1 fine-tune
                        // - P-Lock (step held): acceleration disabled for precise step edits
                        // - Normal: quadratic acceleration on wide-range params
                        let scaled = if self.hyper_held {
                            raw_delta.signum()
                        } else if self.held_step.is_some() {
                            if max_v > 127 { raw_delta * 32 } else { raw_delta }
                        } else if max_v > 127 {
                            step * 48
                        } else if max_v <= 16 {
                            raw_delta.signum()
                        } else {
                            step * 2
                        };

                        if let Some(hs) = self.held_step {
                            // Parameter Lock!
                            let step_idx = self.step_page * 16 + hs;
                            let tr = &mut self.sequencer.tracks[self.active_track];
                            let base_val = tr.param_values.get(pidx).copied().unwrap_or(pdef.def);
                            let pat = tr.active_pattern_data_mut();
                            if step_idx < pat.steps.len() {
                                let cur = *pat.steps[step_idx].plocks.get(&pidx).unwrap_or(&base_val);
                                let next = (cur + scaled).clamp(0, max_v);
                                pat.steps[step_idx].plocks.insert(pidx, next);
                            }
                        } else {
                            let tr = &mut self.sequencer.tracks[self.active_track];
                            if tr.param_values.len() <= pidx {
                                tr.param_values.resize(pidx + 1, pdef.def);
                            }
                            let next = (tr.param_values[pidx] + scaled).clamp(0, max_v);
                            tr.param_values[pidx] = next;
                            // Live Motion Recording: when RecordMode::Live & playing, write knob motion as P-Lock!
                            if self.record_mode == RecordMode::Live && self.sequencer.playing {
                                let cur = tr.current_step;
                                let pat = tr.active_pattern_data_mut();
                                if cur < pat.steps.len() {
                                    pat.steps[cur].plocks.insert(pidx, next);
                                }
                            }
                            let cc = tr.base_cc.saturating_add(pdef.ctrl);
                            let cc_val = pdef.to_midi_cc7(next);
                            let ch = tr.midi_channel & 0x0F;
                            self.engine.queue_midi(&[0xB0 | ch, cc, cc_val]);
                        }
                    }
                }
            }
            Screen::TrackMixer => {
                let tr = &mut self.sequencer.tracks[self.active_track];
                let delta = if self.hyper_held { raw_delta.signum() * 32 } else { step * 64 };
                let ch_prefix = format!("ch{}", self.active_track + 1);
                match col {
                    0 => {
                        tr.level = (tr.level + delta).clamp(0, 4095);
                        let _ = self.engine.set_param(&format!("{ch_prefix}_lev"), tr.level);
                    }
                    1 => {
                        tr.pan = (tr.pan + delta * 2).clamp(-4095, 4095);
                        let _ = self.engine.set_param(&format!("{ch_prefix}_pan"), tr.pan);
                    }
                    2 => {
                        tr.send_fx1 = (tr.send_fx1 + delta).clamp(0, 4095);
                        let _ = self.engine.set_param(&format!("{ch_prefix}_fx1"), tr.send_fx1);
                    }
                    3 => {
                        tr.send_fx2 = (tr.send_fx2 + delta).clamp(0, 4095);
                        let _ = self.engine.set_param(&format!("{ch_prefix}_fx2"), tr.send_fx2);
                    }
                    _ => {}
                }
            }
            Screen::TrackParams => {
                let tr = &mut self.sequencer.tracks[self.active_track];
                if self.track_params_page == 0 {
                    match col {
                        0 => {
                            tr.mode = if raw_delta > 0 { tr.mode.next() } else { tr.mode.prev() };
                            if tr.mode == crate::sequencer::TrackPlayMode::Eucl {
                                tr.apply_euclidean();
                            }
                        }
                        1 => {
                            let pat = tr.active_pattern_data_mut();
                            pat.length = (pat.length as i32 + raw_delta.signum()).clamp(1, 64) as usize;
                        }
                        2 => {
                            tr.speed = if raw_delta > 0 { tr.speed.next() } else { tr.speed.prev() };
                        }
                        3 => {
                            tr.active_pattern = (tr.active_pattern as i32 + raw_delta.signum())
                                .rem_euclid(NUM_PATTERNS as i32) as usize;
                        }
                        _ => {}
                    }
                } else {
                    match tr.mode {
                        crate::sequencer::TrackPlayMode::Arp => match col {
                            0 => {
                                tr.arp.direction = if raw_delta > 0 {
                                    tr.arp.direction.next()
                                } else {
                                    tr.arp.direction.prev()
                                };
                            }
                            1 => {
                                tr.arp.steps = (tr.arp.steps as i32 + raw_delta.signum()).clamp(1, 8) as u8;
                            }
                            2 => {
                                tr.arp.interval = (tr.arp.interval as i32 + raw_delta.signum()).clamp(-12, 12) as i8;
                            }
                            3 => {
                                tr.arp.octaves = (tr.arp.octaves as i32 + raw_delta.signum()).clamp(1, 4) as u8;
                            }
                            _ => {}
                        },
                        crate::sequencer::TrackPlayMode::Eucl => match col {
                            0 => {
                                tr.eucl_k = (tr.eucl_k as i32 + raw_delta.signum()).clamp(0, tr.eucl_n as i32) as usize;
                                tr.apply_euclidean();
                            }
                            1 => {
                                tr.eucl_n = (tr.eucl_n as i32 + raw_delta.signum()).clamp(1, 64) as usize;
                                tr.eucl_k = tr.eucl_k.min(tr.eucl_n);
                                tr.apply_euclidean();
                            }
                            2 => {
                                let n = tr.eucl_n.max(1) as i32;
                                tr.eucl_rot = (tr.eucl_rot as i32 + raw_delta.signum()).rem_euclid(n) as usize;
                                tr.apply_euclidean();
                            }
                            3 => {
                                tr.speed = if raw_delta > 0 { tr.speed.next() } else { tr.speed.prev() };
                            }
                            _ => {}
                        },
                        crate::sequencer::TrackPlayMode::Normal => {}
                    }
                }
            }
            Screen::GlobalSound => {
                let d = if self.hyper_held { raw_delta.signum() * 32 } else { step * 64 };
                match col {
                    0 => {
                        self.global_fx.input_level = (self.global_fx.input_level + d).clamp(0, 4095);
                        let _ = self.engine.set_param("ch16_lev", self.global_fx.input_level);
                    }
                    1 => {
                        self.global_fx.delay_level = (self.global_fx.delay_level + d).clamp(0, 4095);
                        let _ = self.engine.set_param("fx1_amount", self.global_fx.delay_level);
                    }
                    2 => {
                        self.global_fx.reverb_level = (self.global_fx.reverb_level + d).clamp(0, 4095);
                        let _ = self.engine.set_param("fx2_amount", self.global_fx.reverb_level);
                    }
                    3 => {
                        self.global_fx.master_level = (self.global_fx.master_level + d).clamp(0, 4095);
                        let _ = self.engine.set_param("sum_lev", self.global_fx.master_level);
                    }
                    _ => {}
                }
            }
            Screen::Mixer => {
                let track_idx = self.mixer_group_page * 4 + col;
                if track_idx < NUM_TRACKS {
                    let d = if self.hyper_held { raw_delta.signum() * 32 } else { step * 64 };
                    let ch_prefix = format!("ch{}", track_idx + 1);
                    let tr = &mut self.sequencer.tracks[track_idx];
                    match self.mixer_param_row {
                        0 => {
                            tr.level = (tr.level + d).clamp(0, 4095);
                            let _ = self.engine.set_param(&format!("{ch_prefix}_lev"), tr.level);
                        }
                        1 => {
                            tr.pan = (tr.pan + d * 2).clamp(-4095, 4095);
                            let _ = self.engine.set_param(&format!("{ch_prefix}_pan"), tr.pan);
                        }
                        2 => {
                            tr.send_fx1 = (tr.send_fx1 + d).clamp(0, 4095);
                            let _ = self.engine.set_param(&format!("{ch_prefix}_fx1"), tr.send_fx1);
                        }
                        3 => {
                            tr.send_fx2 = (tr.send_fx2 + d).clamp(0, 4095);
                            let _ = self.engine.set_param(&format!("{ch_prefix}_fx2"), tr.send_fx2);
                        }
                        4 => {
                            // Filter cutoff row: modulate track's cutoff/tone parameter if present
                            let mid = tr.active_machine_id().to_string();
                            if let Some(mdef) = self.defs.machine_by_id(&mid) {
                                let pidx = mdef
                                    .parameters
                                    .iter()
                                    .position(|p| {
                                        let n = p.name.to_ascii_lowercase();
                                        n.contains("cut") || n.contains("flt") || n.contains("tone")
                                    })
                                    .unwrap_or(0);
                                if let Some(pdef) = mdef.parameters.get(pidx) {
                                    let max_v = pdef.max_value();
                                    let fd = if self.hyper_held {
                                        raw_delta.signum()
                                    } else if max_v > 127 {
                                        step * 48
                                    } else {
                                        step * 2
                                    };
                                    if tr.param_values.len() <= pidx {
                                        tr.param_values.resize(pidx + 1, pdef.def);
                                    }
                                    let next = (tr.param_values[pidx] + fd).clamp(0, max_v);
                                    tr.param_values[pidx] = next;
                                    let cc = tr.base_cc.saturating_add(pdef.ctrl);
                                    let cc_val = pdef.to_midi_cc7(next);
                                    let ch = tr.midi_channel & 0x0F;
                                    self.engine.queue_midi(&[0xB0 | ch, cc, cc_val]);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Screen::Tempo => match col {
                0 => {
                    let delta_bpm = if self.hyper_held { raw_delta as f32 * 0.1 } else { raw_delta as f32 };
                    self.sequencer.bpm = (self.sequencer.bpm + delta_bpm).clamp(30.0, 300.0);
                }
                1 => {
                    self.sequencer.shuffle = (self.sequencer.shuffle + raw_delta as f32).clamp(0.0, 100.0);
                }
                2 => {
                    self.sequencer.time_sig_top =
                        (self.sequencer.time_sig_top as i32 + raw_delta.signum()).clamp(1, 16) as u8;
                }
                3 => {
                    self.sequencer.time_sig_bottom =
                        (self.sequencer.time_sig_bottom as i32 + raw_delta.signum()).clamp(1, 16) as u8;
                }
                _ => {}
            },
            Screen::Fx1 => {
                let d = if self.hyper_held { raw_delta.signum() * 32 } else { step * 64 };
                match self.fx1_page {
                    0 => match col {
                        0 => {
                            self.global_fx.fx1_time = (self.global_fx.fx1_time + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx1_time_ms", self.global_fx.fx1_time);
                        }
                        1 => {
                            self.global_fx.fx1_feedback = (self.global_fx.fx1_feedback + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx1_feedback", self.global_fx.fx1_feedback);
                        }
                        2 => {
                            self.global_fx.fx1_width = (self.global_fx.fx1_width + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx1_st_width", self.global_fx.fx1_width);
                        }
                        3 => {
                            self.global_fx.delay_level = (self.global_fx.delay_level + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx1_amount", self.global_fx.delay_level);
                        }
                        _ => {}
                    },
                    1 => match col {
                        0 => {
                            self.global_fx.fx1_sync = raw_delta > 0;
                            let _ = self.engine.set_param("fx1_sync", i32::from(self.global_fx.fx1_sync));
                        }
                        1 => {
                            self.global_fx.fx1_freeze = raw_delta > 0;
                            let _ = self.engine.set_param("fx1_freeze", i32::from(self.global_fx.fx1_freeze));
                        }
                        2 => {
                            self.global_fx.fx1_tape_digital = raw_delta > 0;
                            let _ = self.engine.set_param("fx1_tape_digital", i32::from(self.global_fx.fx1_tape_digital));
                        }
                        3 => {
                            self.global_fx.fx1_fx_send = (self.global_fx.fx1_fx_send + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx1_fx_send", self.global_fx.fx1_fx_send);
                        }
                        _ => {}
                    },
                    _ => match col {
                        0 => {
                            self.global_fx.fx1_base = (self.global_fx.fx1_base + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx1_base", self.global_fx.fx1_base);
                        }
                        1 => {
                            self.global_fx.fx1_filter_width = (self.global_fx.fx1_filter_width + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx1_width", self.global_fx.fx1_filter_width);
                        }
                        2 => {
                            self.global_fx.fx1_input_hp = (self.global_fx.fx1_input_hp + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx1_input_hp", self.global_fx.fx1_input_hp);
                        }
                        3 => {
                            self.global_fx.delay_level = (self.global_fx.delay_level + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx1_amount", self.global_fx.delay_level);
                        }
                        _ => {}
                    },
                }
            }
            Screen::Fx2 => {
                let d = if self.hyper_held { raw_delta.signum() * 32 } else { step * 64 };
                match self.fx2_page {
                    0 => match col {
                        0 => {
                            self.global_fx.fx2_time = (self.global_fx.fx2_time + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx2_time", self.global_fx.fx2_time);
                        }
                        1 => {
                            self.global_fx.fx2_lp = (self.global_fx.fx2_lp + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx2_lp", self.global_fx.fx2_lp);
                        }
                        2 => {
                            self.global_fx.fx2_diffuse = (self.global_fx.fx2_diffuse + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx2_diffuse", self.global_fx.fx2_diffuse);
                        }
                        3 => {
                            self.global_fx.reverb_level = (self.global_fx.reverb_level + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx2_amount", self.global_fx.reverb_level);
                        }
                        _ => {}
                    },
                    _ => match col {
                        0 => {
                            self.global_fx.fx2_input_gain = (self.global_fx.fx2_input_gain + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx2_input_gain", self.global_fx.fx2_input_gain);
                        }
                        1 => {
                            self.global_fx.fx2_predelay = (self.global_fx.fx2_predelay + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx2_predelay", self.global_fx.fx2_predelay);
                        }
                        2 => {
                            self.global_fx.fx2_hp = (self.global_fx.fx2_hp + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx2_hp", self.global_fx.fx2_hp);
                        }
                        3 => {
                            self.global_fx.reverb_level = (self.global_fx.reverb_level + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx2_amount", self.global_fx.reverb_level);
                        }
                        _ => {}
                    },
                }
            }
            Screen::Master => {
                let d = if self.hyper_held { raw_delta.signum() * 32 } else { step * 64 };
                match self.master_page {
                    0 => match col {
                        0 => {
                            self.global_fx.master_level = (self.global_fx.master_level + d).clamp(0, 4095);
                            let _ = self.engine.set_param("sum_lev", self.global_fx.master_level);
                        }
                        1 => {
                            self.global_fx.master_drive = (self.global_fx.master_drive + d).clamp(0, 4095);
                            let _ = self.engine.set_param("sum_drive", self.global_fx.master_drive);
                        }
                        2 => {
                            self.global_fx.comp_mix = (self.global_fx.comp_mix + d).clamp(0, 4095);
                            let _ = self.engine.set_param("c_mix", self.global_fx.comp_mix);
                        }
                        3 => {
                            self.global_fx.comp_thresh = (self.global_fx.comp_thresh + d).clamp(0, 4095);
                            let _ = self.engine.set_param("c_thres", self.global_fx.comp_thresh);
                        }
                        _ => {}
                    },
                    _ => match col {
                        0 => {
                            self.global_fx.comp_ratio = (self.global_fx.comp_ratio + d).clamp(0, 4095);
                            let _ = self.engine.set_param("c_ratio", self.global_fx.comp_ratio);
                        }
                        1 => {
                            self.global_fx.comp_atk = (self.global_fx.comp_atk + d).clamp(0, 4095);
                            let _ = self.engine.set_param("c_atk", self.global_fx.comp_atk);
                        }
                        2 => {
                            self.global_fx.comp_rel = (self.global_fx.comp_rel + d).clamp(0, 4095);
                            let _ = self.engine.set_param("c_rel", self.global_fx.comp_rel);
                        }
                        3 => {
                            self.global_fx.comp_gain = (self.global_fx.comp_gain + d).clamp(0, 4095);
                            let _ = self.engine.set_param("c_gain", self.global_fx.comp_gain);
                        }
                        _ => {}
                    },
                }
            }
            Screen::PatternSelect => {
                self.pattern_cursor = (self.pattern_cursor as i32 + raw_delta.signum())
                    .rem_euclid(NUM_PATTERNS as i32) as usize;
            }
            Screen::BootSplash => {
                self.screen = Screen::Sound;
            }
            Screen::FirmwareInfo => {}
        }

        self.refresh_oled_and_leds();
    }

    pub fn escape_back(&mut self) {
        self.state_rev = self.state_rev.wrapping_add(1);
        if self.overlay != Overlay::None {
            self.overlay = Overlay::None;
        } else if self.engine.is_groovebox() {
            self.screen = Screen::Sound;
        } else {
            self.screen = Screen::CtagPluginControl;
        }
        self.refresh_oled_and_leds();
    }

    /// Long-press on a rotary push-encoder (≥500 ms without dragging):
    /// - Sound screen: clears all automation & P-locks for that parameter across the active pattern
    /// - Mixer screen: resets all 4 visible tracks on the active parameter row
    pub fn long_press_encoder(&mut self, enc: EncoderId) {
        self.state_rev = self.state_rev.wrapping_add(1);
        let col = enc.index();
        self.last_touched_knob = Some(col);
        match self.screen {
            Screen::Sound => {
                let pidx = self.param_page * 4 + col;
                let tr = &mut self.sequencer.tracks[self.active_track];
                tr.param_auto.remove(&pidx);
                let pat = tr.active_pattern_data_mut();
                for st in &mut pat.steps {
                    st.plocks.remove(&pidx);
                }
                if matches!(self.overlay, Overlay::ParamEditor { .. }) {
                    self.overlay = Overlay::None;
                }
                self.show_toast("AUTO+LOCK CLEARED");
            }
            Screen::Mixer => {
                let start = self.mixer_group_page * 4;
                for c in 0..4 {
                    let ti = start + c;
                    if ti < NUM_TRACKS {
                        self.reset_mixer_row_for_track(ti);
                    }
                }
                self.show_toast("ROW RESET");
            }
            _ => {
                let _ = self.click_encoder(enc);
                return;
            }
        }
        self.refresh_oled_and_leds();
    }

    fn reset_mixer_row_for_track(&mut self, track_idx: usize) {
        let ch_prefix = format!("ch{}", track_idx + 1);
        let tr = &mut self.sequencer.tracks[track_idx];
        match self.mixer_param_row {
            0 => {
                tr.level = if track_idx == 15 { 0 } else { 2400 };
                let _ = self.engine.set_param(&format!("{ch_prefix}_lev"), tr.level);
            }
            1 => {
                tr.pan = 0;
                let _ = self.engine.set_param(&format!("{ch_prefix}_pan"), 0);
            }
            2 => {
                tr.send_fx1 = 0;
                let _ = self.engine.set_param(&format!("{ch_prefix}_fx1"), 0);
            }
            3 => {
                tr.send_fx2 = 0;
                let _ = self.engine.set_param(&format!("{ch_prefix}_fx2"), 0);
            }
            4 => {
                let mid = tr.active_machine_id().to_string();
                if let Some(mdef) = self.defs.machine_by_id(&mid) {
                    let pidx = mdef
                        .parameters
                        .iter()
                        .position(|p| {
                            let n = p.name.to_ascii_lowercase();
                            n.contains("cut") || n.contains("flt") || n.contains("tone")
                        })
                        .unwrap_or(0);
                    if let Some(pdef) = mdef.parameters.get(pidx) {
                        if tr.param_values.len() <= pidx {
                            tr.param_values.resize(pidx + 1, pdef.def);
                        }
                        tr.param_values[pidx] = pdef.def;
                        let cc = tr.base_cc.saturating_add(pdef.ctrl);
                        let cc_val = pdef.to_midi_cc7(pdef.def);
                        let ch = tr.midi_channel & 0x0F;
                        self.engine.queue_midi(&[0xB0 | ch, cc, cc_val]);
                    }
                }
            }
            _ => {}
        }
    }

    pub fn click_encoder(&mut self, enc: EncoderId) -> UiAction {
        self.state_rev = self.state_rev.wrapping_add(1);
        let col = enc.index();
        self.last_touched_knob = Some(col);

        // If master is muted, clicking K4 unmutes from any screen
        if self.global_fx.master_muted && col == 3 {
            self.global_fx.master_muted = false;
            let _ = self.engine.set_param("sum_mute", 0);
            self.show_toast("MASTER ACTIVE");
            self.refresh_oled_and_leds();
            return UiAction::None;
        }

        // Handle StepEditor overlay clicks from any screen
        if let Overlay::StepEditor(step_idx) = self.overlay {
            if self.step_editor_page == 1 && col == 2 {
                let pat = self.sequencer.tracks[self.active_track].active_pattern_data_mut();
                if let Some(st) = pat.steps.get_mut(step_idx) {
                    st.plocks.clear();
                }
                self.show_toast("STEP PLKS CLEARED");
            } else if self.step_editor_page == 1 && col == 3 {
                let pat = self.sequencer.tracks[self.active_track].active_pattern_data_mut();
                if let Some(st) = pat.steps.get_mut(step_idx) {
                    st.active = !st.active;
                }
            } else {
                self.overlay = Overlay::None;
            }
            self.refresh_oled_and_leds();
            return UiAction::None;
        }

        let action = match self.screen {
            Screen::BootSplash => {
                self.screen = Screen::Sound;
                UiAction::None
            }
            Screen::FirmwareInfo => {
                self.screen = Screen::ProjectMenu;
                UiAction::None
            }
            Screen::ProjectMenu => self.activate_project_menu_item(),
            Screen::SoundPresetBrowser => {
                self.apply_selected_sound_preset(true);
                self.screen = Screen::Sound;
                UiAction::None
            }
            Screen::TrackKitBrowser => {
                self.apply_selected_track_kit();
                self.screen = Screen::Sound;
                UiAction::None
            }
            Screen::SdSampleBrowser => {
                self.apply_selected_sd_sample();
                UiAction::None
            }
            Screen::CtagPluginBrowser => {
                if let Some(pid) = self.ctag_plugins.get(self.ctag_plugin_cursor).cloned() {
                    let _ = self.switch_ctag_plugin(&pid);
                }
                UiAction::None
            }
            Screen::CtagPluginControl => {
                let idx = self.ctag_param_page * 4 + col;
                if let Some(spec) = self.ctag_active_params.get_mut(idx) {
                    let next = if spec.max - spec.min == 1 {
                        if spec.current == spec.min { spec.max } else { spec.min }
                    } else {
                        (spec.min + spec.max) / 2
                    };
                    spec.current = next;
                    let id = spec.id.clone();
                    let name = spec.name.clone();
                    let _ = self.engine.set_param(&id, next);
                    self.show_toast(format!("{}: {}", name.to_uppercase(), next));
                }
                UiAction::None
            }
            Screen::PatternSelect => {
                let pat = self.pattern_cursor.min(NUM_PATTERNS - 1);
                if self.shift_held {
                    let queued = self.sequencer.queue_global_pattern(pat);
                    self.show_toast(if queued {
                        format!("QUEUED ALL -> P{}", pat + 1)
                    } else {
                        format!("ALL -> P{}", pat + 1)
                    });
                } else if self.hyper_held {
                    self.sequencer.launch_global_pattern_now(pat);
                    self.show_toast(format!("LAUNCH ALL -> P{}", pat + 1));
                } else {
                    self.sequencer.tracks[self.active_track].active_pattern = pat;
                    self.show_toast(format!("T{} -> P{}", self.active_track + 1, pat + 1));
                }
                UiAction::None
            }
            Screen::Sound => {
                // Close or interact with Parameter Editor / MIDI CC Map overlay
                match self.overlay {
                    Overlay::ParamEditor { param_idx, col: open_col } => {
                        if col == open_col {
                            self.overlay = Overlay::None;
                        } else if col == 0 {
                            let entry = self.sequencer.tracks[self.active_track]
                                .param_auto
                                .entry(param_idx)
                                .or_insert_with(ParamAutomation::default);
                            entry.mode = entry.mode.next();
                        } else {
                            self.overlay = Overlay::None;
                        }
                        self.refresh_oled_and_leds();
                        return UiAction::None;
                    }
                    Overlay::MidiCcMap { .. } => {
                        self.overlay = Overlay::None;
                        self.refresh_oled_and_leds();
                        return UiAction::None;
                    }
                    _ => {}
                }

                let pidx = self.param_page * 4 + col;
                if let Some(hs) = self.held_step {
                    // Hold Step + Click Knob -> clear parameter lock for that step (official TBD-16)
                    let step_idx = self.step_page * 16 + hs;
                    let pat = self.sequencer.tracks[self.active_track].active_pattern_data_mut();
                    if step_idx < pat.steps.len() {
                        pat.steps[step_idx].plocks.remove(&pidx);
                    }
                    self.show_toast("P-LOCK CLEARED");
                } else if self.shift_held {
                    // SHIFT + Click Knob -> open MIDI CC Map editor overlay (official TBD-16)
                    self.overlay = Overlay::MidiCcMap { param_idx: pidx, col };
                } else {
                    // Official TBD-16: Click Knob on Sound screen opens Parameter Editor overlay (LFO / Rand / Fixed)
                    // (Binary on/off parameters still toggle immediately if max==1!)
                    let mid = self.sequencer.tracks[self.active_track]
                        .active_machine_id()
                        .to_string();
                    let pdef_opt = self
                        .defs
                        .machine_by_id(&mid)
                        .and_then(|m| m.parameters.get(pidx))
                        .cloned();
                    if let Some(pdef) = pdef_opt {
                        if pdef.max_value() == 1 {
                            let tr = &mut self.sequencer.tracks[self.active_track];
                            if tr.param_values.len() <= pidx {
                                tr.param_values.resize(pidx + 1, pdef.def);
                            }
                            let next = if tr.param_values[pidx] == 0 { 1 } else { 0 };
                            tr.param_values[pidx] = next;
                            let cc = tr.base_cc.saturating_add(pdef.ctrl);
                            let cc_val = pdef.to_midi_cc7(next);
                            let ch = tr.midi_channel & 0x0F;
                            self.engine.queue_midi(&[0xB0 | ch, cc, cc_val]);
                            self.show_toast(format!(
                                "{}: {}",
                                pdef.name.to_uppercase(),
                                if next != 0 { "ON" } else { "OFF" }
                            ));
                        } else {
                            self.overlay = Overlay::ParamEditor { param_idx: pidx, col };
                        }
                    }
                }
                UiAction::None
            }
            Screen::TrackMixer => {
                let tr = &mut self.sequencer.tracks[self.active_track];
                let ch_prefix = format!("ch{}", self.active_track + 1);
                match col {
                    0 => {
                        tr.muted = !tr.muted;
                        let muted = tr.muted;
                        let _ = self.engine.set_track_mute(self.active_track as u8, muted);
                        self.show_toast(format!(
                            "T{} {}",
                            self.active_track + 1,
                            if muted { "MUTED" } else { "ACTIVE" }
                        ));
                    }
                    1 => {
                        tr.pan = 0;
                        let _ = self.engine.set_param(&format!("{ch_prefix}_pan"), 0);
                        self.show_toast("PAN CENTER");
                    }
                    2 => {
                        tr.send_fx1 = 0;
                        let _ = self.engine.set_param(&format!("{ch_prefix}_fx1"), 0);
                        self.show_toast("FX1 SEND 0%");
                    }
                    3 => {
                        tr.send_fx2 = 0;
                        let _ = self.engine.set_param(&format!("{ch_prefix}_fx2"), 0);
                        self.show_toast("FX2 SEND 0%");
                    }
                    _ => {}
                }
                UiAction::None
            }
            Screen::TrackParams => {
                if self.track_params_page == 0 {
                    let tr = &mut self.sequencer.tracks[self.active_track];
                    match col {
                        0 => {
                            tr.mode = tr.mode.next();
                            if tr.mode == crate::sequencer::TrackPlayMode::Eucl {
                                tr.apply_euclidean();
                            }
                            let lbl = tr.mode.label().to_string();
                            self.show_toast(format!("MODE: {lbl}"));
                        }
                        1 => {
                            tr.active_pattern_data_mut().length = 16;
                            self.show_toast("LENGTH: 16");
                        }
                        2 => {
                            tr.speed = crate::sequencer::TrackSpeed::Normal;
                            self.show_toast("SPEED: 1x");
                        }
                        3 => {
                            self.track_params_page = 1;
                        }
                        _ => {}
                    }
                } else {
                    let mode = self.sequencer.tracks[self.active_track].mode;
                    match mode {
                        crate::sequencer::TrackPlayMode::Normal => match col {
                            0 => {
                                self.sequencer.copy_active_pattern(self.active_track);
                                self.show_toast("PATTERN COPIED");
                            }
                            1 => {
                                if self.sequencer.paste_active_pattern(self.active_track) {
                                    self.show_toast("PATTERN PASTED");
                                } else {
                                    self.show_toast("CLIPBOARD EMPTY");
                                }
                            }
                            2 => {
                                self.sequencer.clear_track_active_pattern(self.active_track);
                                self.show_toast("PATTERN CLEARED");
                            }
                            3 => {
                                self.toggle_track_solo(self.active_track);
                            }
                            _ => {}
                        },
                        crate::sequencer::TrackPlayMode::Arp => {
                            let tr = &mut self.sequencer.tracks[self.active_track];
                            match col {
                                0 => {
                                    tr.arp.direction = tr.arp.direction.next();
                                    let lbl = tr.arp.direction.label();
                                    self.show_toast(format!("ARP: {lbl}"));
                                }
                                1 => {
                                    tr.arp.steps = 3;
                                    self.show_toast("ARP STEPS: 3");
                                }
                                2 => {
                                    tr.arp.interval = 3;
                                    self.show_toast("ARP INTVL: +3");
                                }
                                3 => {
                                    tr.arp.gate_pct = match tr.arp.gate_pct {
                                        0..=40 => 70,
                                        41..=80 => 95,
                                        _ => 35,
                                    };
                                    let g = tr.arp.gate_pct;
                                    self.show_toast(format!("ARP GATE: {g}%"));
                                }
                                _ => {}
                            }
                        }
                        crate::sequencer::TrackPlayMode::Eucl => {
                            let tr = &mut self.sequencer.tracks[self.active_track];
                            match col {
                                0 => {
                                    tr.eucl_k = 4;
                                    tr.apply_euclidean();
                                    self.show_toast("EUCL HITS: 4");
                                }
                                1 => {
                                    tr.eucl_n = 16;
                                    tr.apply_euclidean();
                                    self.show_toast("EUCL STEPS: 16");
                                }
                                2 => {
                                    tr.eucl_rot = 0;
                                    tr.apply_euclidean();
                                    self.show_toast("EUCL ROT: 0");
                                }
                                3 => {
                                    tr.speed = crate::sequencer::TrackSpeed::Normal;
                                    self.show_toast("SPEED: 1x");
                                }
                                _ => {}
                            }
                        }
                    }
                }
                UiAction::None
            }
            Screen::GlobalSound => {
                let def = GlobalFxState::default();
                match col {
                    0 => {
                        self.global_fx.input_level = def.input_level;
                        let _ = self.engine.set_param("ch16_lev", def.input_level);
                        self.show_toast("INPUT 0%");
                    }
                    1 => {
                        self.global_fx.delay_level = def.delay_level;
                        let _ = self.engine.set_param("fx1_amount", def.delay_level);
                        self.show_toast("DELAY RESET");
                    }
                    2 => {
                        self.global_fx.reverb_level = def.reverb_level;
                        let _ = self.engine.set_param("fx2_amount", def.reverb_level);
                        self.show_toast("REVERB RESET");
                    }
                    3 => {
                        self.global_fx.master_muted = !self.global_fx.master_muted;
                        let _ = self
                            .engine
                            .set_param("sum_mute", i32::from(self.global_fx.master_muted));
                        self.show_toast(if self.global_fx.master_muted {
                            "MASTER MUTED"
                        } else {
                            "MASTER ACTIVE"
                        });
                    }
                    _ => {}
                }
                UiAction::None
            }
            Screen::Mixer => {
                // Official TBD-16 Mixer knob click: reset that track's parameter on the active row
                let track_idx = (self.mixer_group_page * 4 + col).min(15);
                self.reset_mixer_row_for_track(track_idx);
                let row_lbl = ["LVL", "PAN", "FX1", "FX2", "FLT"][self.mixer_param_row.min(4)];
                self.show_toast(format!("T{} {} RESET", track_idx + 1, row_lbl));
                UiAction::None
            }
            Screen::Tempo => {
                match col {
                    0 => {
                        self.sequencer.bpm = 120.0;
                        self.show_toast("BPM: 120.0");
                    }
                    1 => {
                        self.sequencer.shuffle = 0.0;
                        self.show_toast("SHUFFLE: 0%");
                    }
                    2 => {
                        self.sequencer.time_sig_top = 4;
                        self.show_toast("SIG: 4/4");
                    }
                    3 => {
                        self.sequencer.playing = !self.sequencer.playing;
                        if self.sequencer.playing {
                            self.sequencer.reset_playhead();
                        }
                        self.show_toast(if self.sequencer.playing { "PLAY" } else { "STOP" });
                    }
                    _ => {}
                }
                UiAction::None
            }
            Screen::Fx1 => {
                let def = GlobalFxState::default();
                match self.fx1_page {
                    0 => match col {
                        0 => {
                            self.global_fx.fx1_time = def.fx1_time;
                            let _ = self.engine.set_param("fx1_time_ms", def.fx1_time);
                            self.show_toast("DLY TIME DEF");
                        }
                        1 => {
                            self.global_fx.fx1_feedback = def.fx1_feedback;
                            let _ = self.engine.set_param("fx1_feedback", def.fx1_feedback);
                            self.show_toast("DLY FB DEF");
                        }
                        2 => {
                            self.global_fx.fx1_width = def.fx1_width;
                            let _ = self.engine.set_param("fx1_st_width", def.fx1_width);
                            self.show_toast("DLY WIDTH DEF");
                        }
                        3 => {
                            self.global_fx.delay_level = def.delay_level;
                            let _ = self.engine.set_param("fx1_amount", def.delay_level);
                            self.show_toast("DLY WET DEF");
                        }
                        _ => {}
                    },
                    1 => match col {
                        0 => {
                            self.global_fx.fx1_sync = !self.global_fx.fx1_sync;
                            let _ = self.engine.set_param("fx1_sync", i32::from(self.global_fx.fx1_sync));
                            self.show_toast(if self.global_fx.fx1_sync { "DLY SYNC ON" } else { "DLY SYNC OFF" });
                        }
                        1 => {
                            self.global_fx.fx1_freeze = !self.global_fx.fx1_freeze;
                            let _ = self.engine.set_param("fx1_freeze", i32::from(self.global_fx.fx1_freeze));
                            self.show_toast(if self.global_fx.fx1_freeze { "DLY FREEZE ON" } else { "DLY FREEZE OFF" });
                        }
                        2 => {
                            self.global_fx.fx1_tape_digital = !self.global_fx.fx1_tape_digital;
                            let _ = self.engine.set_param("fx1_tape_digital", i32::from(self.global_fx.fx1_tape_digital));
                            self.show_toast(if self.global_fx.fx1_tape_digital { "DLY: DIGITAL" } else { "DLY: TAPE" });
                        }
                        3 => {
                            self.global_fx.fx1_fx_send = 0;
                            let _ = self.engine.set_param("fx1_fx_send", 0);
                            self.show_toast("DLY->REV 0%");
                        }
                        _ => {}
                    },
                    _ => match col {
                        0 => {
                            self.global_fx.fx1_base = def.fx1_base;
                            let _ = self.engine.set_param("fx1_base", def.fx1_base);
                            self.show_toast("DLY BASE DEF");
                        }
                        1 => {
                            self.global_fx.fx1_filter_width = def.fx1_filter_width;
                            let _ = self.engine.set_param("fx1_width", def.fx1_filter_width);
                            self.show_toast("DLY FLT W DEF");
                        }
                        2 => {
                            self.global_fx.fx1_input_hp = 0;
                            let _ = self.engine.set_param("fx1_input_hp", 0);
                            self.show_toast("DLY HP OFF");
                        }
                        3 => {
                            self.fx1_page = 0;
                        }
                        _ => {}
                    },
                }
                UiAction::None
            }
            Screen::Fx2 => {
                let def = GlobalFxState::default();
                match self.fx2_page {
                    0 => match col {
                        0 => {
                            self.global_fx.fx2_time = def.fx2_time;
                            let _ = self.engine.set_param("fx2_time", def.fx2_time);
                            self.show_toast("REV TIME DEF");
                        }
                        1 => {
                            self.global_fx.fx2_lp = def.fx2_lp;
                            let _ = self.engine.set_param("fx2_lp", def.fx2_lp);
                            self.show_toast("REV LP DEF");
                        }
                        2 => {
                            self.global_fx.fx2_diffuse = def.fx2_diffuse;
                            let _ = self.engine.set_param("fx2_diffuse", def.fx2_diffuse);
                            self.show_toast("REV DIFF DEF");
                        }
                        3 => {
                            self.global_fx.reverb_level = def.reverb_level;
                            let _ = self.engine.set_param("fx2_amount", def.reverb_level);
                            self.show_toast("REV WET DEF");
                        }
                        _ => {}
                    },
                    _ => match col {
                        0 => {
                            self.global_fx.fx2_input_gain = def.fx2_input_gain;
                            let _ = self.engine.set_param("fx2_input_gain", def.fx2_input_gain);
                            self.show_toast("REV IN DEF");
                        }
                        1 => {
                            self.global_fx.fx2_predelay = 0;
                            let _ = self.engine.set_param("fx2_predelay", 0);
                            self.show_toast("PREDELAY 0ms");
                        }
                        2 => {
                            self.global_fx.fx2_hp = 0;
                            let _ = self.engine.set_param("fx2_hp", 0);
                            self.show_toast("REV HP OFF");
                        }
                        3 => {
                            self.fx2_page = 0;
                        }
                        _ => {}
                    },
                }
                UiAction::None
            }
            Screen::Master => {
                let def = GlobalFxState::default();
                match self.master_page {
                    0 => match col {
                        0 => {
                            self.global_fx.master_level = def.master_level;
                            let _ = self.engine.set_param("sum_lev", def.master_level);
                            self.show_toast("MASTER LEV DEF");
                        }
                        1 => {
                            self.global_fx.master_drive = def.master_drive;
                            let _ = self.engine.set_param("sum_drive", def.master_drive);
                            self.show_toast("DRIVE DEF");
                        }
                        2 => {
                            self.global_fx.comp_mix = def.comp_mix;
                            let _ = self.engine.set_param("c_mix", def.comp_mix);
                            self.show_toast("COMP MIX DEF");
                        }
                        3 => {
                            self.global_fx.master_muted = !self.global_fx.master_muted;
                            let _ = self
                                .engine
                                .set_param("sum_mute", i32::from(self.global_fx.master_muted));
                            self.show_toast(if self.global_fx.master_muted {
                                "MASTER MUTED"
                            } else {
                                "MASTER ACTIVE"
                            });
                        }
                        _ => {}
                    },
                    _ => match col {
                        0 => {
                            self.global_fx.comp_ratio = def.comp_ratio;
                            let _ = self.engine.set_param("c_ratio", def.comp_ratio);
                            self.show_toast("COMP RATIO DEF");
                        }
                        1 => {
                            self.global_fx.comp_atk = def.comp_atk;
                            let _ = self.engine.set_param("c_atk", def.comp_atk);
                            self.show_toast("COMP ATK DEF");
                        }
                        2 => {
                            self.global_fx.comp_rel = def.comp_rel;
                            let _ = self.engine.set_param("c_rel", def.comp_rel);
                            self.show_toast("COMP REL DEF");
                        }
                        3 => {
                            self.global_fx.comp_lpf = !self.global_fx.comp_lpf;
                            let _ = self.engine.set_param("c_lpf", i32::from(self.global_fx.comp_lpf));
                            self.show_toast(if self.global_fx.comp_lpf { "SC LPF ON" } else { "SC LPF OFF" });
                        }
                        _ => {}
                    },
                }
                UiAction::None
            }
        };
        self.refresh_oled_and_leds();
        action
    }

    fn cycle_active_track_machine(&mut self, dir: i32) {
        let tr = &mut self.sequencer.tracks[self.active_track];
        let n = tr.available_machines.len();
        if n <= 1 {
            return;
        }
        tr.machine_idx = (tr.machine_idx as i32 + dir).rem_euclid(n as i32) as usize;
        let mid = tr.active_machine_id().to_string();
        if let Some(mdef) = self.defs.machine_by_id(&mid) {
            tr.param_values = mdef.parameters.iter().map(|p| p.def).collect();
            if mid == "ro" && tr.param_values.len() > 10 && tr.param_values[10] == 64 {
                tr.param_values[10] = 96; // +1.0x natural forward speed
            }
        }
        let vm = self.sd_library.volmult_for_machine(&mid);
        let _ = self.engine.set_track_machine(self.active_track as u8, &mid, vm);
        self.param_page = 0;
        self.show_toast(format!("T{} -> {}", self.active_track + 1, mid.to_uppercase()));
    }

    fn active_track_param_count(&self) -> usize {
        let mid = self.sequencer.tracks[self.active_track].active_machine_id();
        self.defs
            .machine_by_id(mid)
            .map(|m| m.parameters.len())
            .unwrap_or(0)
    }

    pub fn refresh_oled_and_leds(&mut self) {
        self.render_oled();
        self.update_leds();
    }

    fn update_leds(&mut self) {
        // FUNC1 LED: frosted neutral gray when off, crisp mint/amber when Project/Firmware menu active
        self.leds.func1_rgb = match self.screen {
            Screen::ProjectMenu | Screen::CtagPluginBrowser | Screen::FirmwareInfo => [145, 245, 160],
            _ => [118, 124, 128],
        };
        // FUNC2 LED: frosted neutral gray when off, crisp cyan-white when in Global/Mixer/Tempo/FX
        self.leds.func2_rgb = match self.screen {
            Screen::GlobalSound | Screen::Mixer | Screen::Tempo | Screen::Fx1 | Screen::Fx2 | Screen::Master => {
                [135, 215, 255]
            }
            _ => [118, 124, 128],
        };
        // Center status LED above REC: soft pastel lavender-pink-white (matching actual TBD-16 photo!), red in live rec
        self.leds.rec_led_rgb = match self.record_mode {
            RecordMode::Off => {
                if self.sequencer.playing {
                    [150, 248, 162]
                } else {
                    [236, 198, 245]
                }
            }
            RecordMode::Live => [255, 68, 64],
            RecordMode::Step => [242, 200, 250],
        };

        // 16 WS2812 step LEDs matching the actual TBD-16 mint-green frosted LED hardware aesthetic
        for i in 0..16 {
            self.leds.step_rgb[i] = match self.overlay {
                Overlay::TrackSelect => {
                    let tr = &self.sequencer.tracks[i];
                    if tr.muted {
                        [235, 65, 65]
                    } else if i == self.active_track {
                        [255, 255, 255]
                    } else if tr.trigger_flash > 0.1 {
                        [142, 250, 152]
                    } else {
                        [88, 134, 96]
                    }
                }
                Overlay::MixerSelect => match i {
                    0 => [245, 68, 68],
                    1 => [125, 245, 145],
                    2 => [80, 165, 255],
                    3 => [245, 68, 68],
                    4 => [125, 245, 145],
                    5 => [80, 165, 255],
                    _ => [96, 118, 102],
                },
                _ => {
                    if self.screen == Screen::PatternSelect {
                        let tr = &self.sequencer.tracks[i];
                        if tr.muted {
                            [235, 68, 68]
                        } else if i == self.active_track {
                            [255, 232, 130]
                        } else {
                            [130, 235, 145]
                        }
                    } else {
                        let tr = &self.sequencer.tracks[self.active_track];
                        let pat = tr.active_pattern_data();
                        let step_idx = self.step_page * 16 + i;
                        let is_playhead = self.sequencer.playing && tr.current_step == step_idx;
                        let is_active = step_idx < pat.length && pat.steps[step_idx].active;
                        let has_plock = step_idx < pat.length && !pat.steps[step_idx].plocks.is_empty();

                        if is_playhead {
                            if is_active {
                                [255, 255, 255]
                            } else {
                                [170, 235, 255]
                            }
                        } else if has_plock && is_active {
                            [245, 135, 235]
                        } else if is_active {
                            [152, 248, 158] // Exact bright mint-green glow from actual TBD-16 photo!
                        } else if step_idx >= pat.length {
                            [86, 94, 92]
                        } else {
                            [98, 132, 104] // Subtle dim sage-green frosted lens like actual TBD-16 photo!
                        }
                    }
                }
            };
        }
    }

    fn render_oled(&mut self) {
        self.oled.clear();

        if self.global_fx.master_muted {
            self.oled.stroke_rect(8, 14, 112, 36, true);
            self.oled.draw_text_centered(64, 24, 16, "MASTER MUTED", true);
            self.oled.draw_text_centered(64, 37, 18, "CLICK K4 UNMUTE", true);
            return;
        }

        let track_flashes: Vec<f32> = self.sequencer.tracks.iter().map(|t| t.trigger_flash).collect();
        let tr = &self.sequencer.tracks[self.active_track];
        let pat = tr.active_pattern_data();
        let step_actives: Vec<bool> = (0..16)
            .map(|i| {
                let s = self.step_page * 16 + i;
                s < pat.length && pat.steps[s].active
            })
            .collect();
        let playhead = if self.sequencer.playing {
            let cur = tr.current_step;
            if cur >= self.step_page * 16 && cur < (self.step_page + 1) * 16 {
                Some(cur - self.step_page * 16)
            } else {
                None
            }
        } else {
            None
        };

        let mid = tr.active_machine_id();
        let mname = self
            .defs
            .machine_by_id(mid)
            .map(|m| m.name.as_str())
            .unwrap_or(mid);

        match self.screen {
            Screen::BootSplash => {
                self.oled.draw_boot_splash();
                return;
            }
            Screen::Sound => {
                let page_label = format!("Page {}", self.param_page + 1);
                self.oled.draw_groovebox_header(
                    self.active_track + 1,
                    mname,
                    self.sequencer.bpm,
                    self.sequencer.playing,
                    self.record_mode != RecordMode::Off,
                    "SOUND",
                    tr.mode.label(),
                    pat.length,
                    tr.active_pattern + 1,
                    &page_label,
                    &track_flashes,
                    self.active_track,
                    &step_actives,
                    playhead,
                );

                let mdef = self.defs.machine_by_id(mid);
                let total_params = mdef.map(|m| m.parameters.len()).unwrap_or(0);
                let pages = ((total_params.max(1) + 3) / 4).max(1);

                let cols: [OledParamColumn; 4] = std::array::from_fn(|c| {
                    let pidx = self.param_page * 4 + c;
                    if let Some(pdef) = mdef.and_then(|m| m.parameters.get(pidx)) {
                        let mut val = tr.param_values.get(pidx).copied().unwrap_or(pdef.def);
                        let mut locked = false;
                        if let Some(hs) = self.held_step {
                            let sidx = self.step_page * 16 + hs;
                            if let Some(&lv) = pat.steps.get(sidx).and_then(|st| st.plocks.get(&pidx)) {
                                val = lv;
                                locked = true;
                            }
                        }
                        let raw_val_text = pdef.format_oled_value(val);
                        let value_text = match tr.param_auto.get(&pidx).map(|a| a.mode) {
                            Some(ParamAutoMode::Lfo) => format!("L{raw_val_text}"),
                            Some(ParamAutoMode::Random) => format!("R{raw_val_text}"),
                            _ => raw_val_text,
                        };
                        OledParamColumn {
                            label: pdef.name.clone(),
                            value_text,
                            norm: pdef.normalize(val),
                            graphic: pdef.graphic_kind(),
                            locked,
                        }
                    } else {
                        OledParamColumn {
                            label: String::new(),
                            value_text: String::new(),
                            norm: 0.0,
                            graphic: ParamGraphic::RingDial,
                            locked: false,
                        }
                    }
                });

                self.oled
                    .draw_four_param_columns(&cols, self.param_page, pages, self.last_touched_knob);
            }
            Screen::TrackMixer => {
                self.oled.draw_groovebox_header(
                    self.active_track + 1,
                    mname,
                    self.sequencer.bpm,
                    self.sequencer.playing,
                    self.record_mode != RecordMode::Off,
                    "TRK MIX",
                    tr.mode.label(),
                    pat.length,
                    tr.active_pattern + 1,
                    if tr.muted { "MUTED" } else { "ACTIVE" },
                    &track_flashes,
                    self.active_track,
                    &step_actives,
                    playhead,
                );
                let cols = [
                    OledParamColumn {
                        label: "Level".into(),
                        value_text: format_level_db(tr.level),
                        norm: tr.level as f32 / 4095.0,
                        graphic: ParamGraphic::LevelBar,
                        locked: false,
                    },
                    OledParamColumn {
                        label: "Pan".into(),
                        value_text: format_pan(tr.pan),
                        norm: (tr.pan as f32 + 4095.0) / 8190.0,
                        graphic: ParamGraphic::PanDial,
                        locked: false,
                    },
                    OledParamColumn {
                        label: "FX1".into(),
                        value_text: format!("{}%", (tr.send_fx1 * 100) / 4095),
                        norm: tr.send_fx1 as f32 / 4095.0,
                        graphic: ParamGraphic::DecayCurve,
                        locked: false,
                    },
                    OledParamColumn {
                        label: "FX2".into(),
                        value_text: format!("{}%", (tr.send_fx2 * 100) / 4095),
                        norm: tr.send_fx2 as f32 / 4095.0,
                        graphic: ParamGraphic::RingDial,
                        locked: false,
                    },
                ];
                self.oled
                    .draw_four_param_columns(&cols, 0, 1, self.last_touched_knob);
            }
            Screen::TrackParams => {
                let page_lbl = if self.track_params_page == 0 {
                    "PG 1/2"
                } else {
                    match tr.mode {
                        crate::sequencer::TrackPlayMode::Arp => "ARP 2/2",
                        crate::sequencer::TrackPlayMode::Eucl => "EUC 2/2",
                        crate::sequencer::TrackPlayMode::Normal => "PAT 2/2",
                    }
                };
                self.oled.draw_groovebox_header(
                    self.active_track + 1,
                    mname,
                    self.sequencer.bpm,
                    self.sequencer.playing,
                    self.record_mode != RecordMode::Off,
                    "TRACK",
                    tr.mode.label(),
                    pat.length,
                    tr.active_pattern + 1,
                    page_lbl,
                    &track_flashes,
                    self.active_track,
                    &step_actives,
                    playhead,
                );
                let cols = if self.track_params_page == 0 {
                    [
                        OledParamColumn {
                            label: "Mode".into(),
                            value_text: tr.mode.label()[..4.min(tr.mode.label().len())].to_string(),
                            norm: match tr.mode {
                                crate::sequencer::TrackPlayMode::Normal => 0.15,
                                crate::sequencer::TrackPlayMode::Arp => 0.55,
                                crate::sequencer::TrackPlayMode::Eucl => 0.95,
                            },
                            graphic: ParamGraphic::RingDial,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Len".into(),
                            value_text: format!("{}", pat.length),
                            norm: pat.length as f32 / 64.0,
                            graphic: ParamGraphic::LevelBar,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Spd".into(),
                            value_text: tr.speed.label().to_string(),
                            norm: ((tr.speed.multiplier().log2() + 2.0) / 4.0) as f32,
                            graphic: ParamGraphic::SineWave,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Pat".into(),
                            value_text: format!("P{}", tr.active_pattern + 1),
                            norm: tr.active_pattern as f32 / 5.0,
                            graphic: ParamGraphic::TriangleFilter,
                            locked: false,
                        },
                    ]
                } else {
                    match tr.mode {
                        crate::sequencer::TrackPlayMode::Arp => [
                            OledParamColumn {
                                label: "Dir".into(),
                                value_text: tr.arp.direction.label().to_string(),
                                norm: match tr.arp.direction {
                                    crate::sequencer::ArpDirection::Up => 0.15,
                                    crate::sequencer::ArpDirection::Down => 0.45,
                                    crate::sequencer::ArpDirection::UpDown => 0.75,
                                    crate::sequencer::ArpDirection::Random => 1.0,
                                },
                                graphic: ParamGraphic::RingDial,
                                locked: false,
                            },
                            OledParamColumn {
                                label: "Stps".into(),
                                value_text: format!("{}", tr.arp.steps),
                                norm: tr.arp.steps as f32 / 8.0,
                                graphic: ParamGraphic::LevelBar,
                                locked: false,
                            },
                            OledParamColumn {
                                label: "Dist".into(),
                                value_text: format!("{:+}", tr.arp.interval),
                                norm: (tr.arp.interval as f32 + 12.0) / 24.0,
                                graphic: ParamGraphic::PanDial,
                                locked: false,
                            },
                            OledParamColumn {
                                label: "Oct".into(),
                                value_text: format!("{}o", tr.arp.octaves),
                                norm: tr.arp.octaves as f32 / 4.0,
                                graphic: ParamGraphic::SineWave,
                                locked: false,
                            },
                        ],
                        crate::sequencer::TrackPlayMode::Eucl => [
                            OledParamColumn {
                                label: "Hits".into(),
                                value_text: format!("{}", tr.eucl_k),
                                norm: tr.eucl_k as f32 / tr.eucl_n.max(1) as f32,
                                graphic: ParamGraphic::TriangleFilter,
                                locked: false,
                            },
                            OledParamColumn {
                                label: "Stps".into(),
                                value_text: format!("{}", tr.eucl_n),
                                norm: tr.eucl_n as f32 / 64.0,
                                graphic: ParamGraphic::LevelBar,
                                locked: false,
                            },
                            OledParamColumn {
                                label: "Rot".into(),
                                value_text: format!("{}", tr.eucl_rot),
                                norm: tr.eucl_rot as f32 / tr.eucl_n.max(1) as f32,
                                graphic: ParamGraphic::RingDial,
                                locked: false,
                            },
                            OledParamColumn {
                                label: "Spd".into(),
                                value_text: tr.speed.label().to_string(),
                                norm: ((tr.speed.multiplier().log2() + 2.0) / 4.0) as f32,
                                graphic: ParamGraphic::SineWave,
                                locked: false,
                            },
                        ],
                        crate::sequencer::TrackPlayMode::Normal => [
                            OledParamColumn {
                                label: "Copy".into(),
                                value_text: "CLK".into(),
                                norm: if self.sequencer.pattern_clipboard.is_some() { 1.0 } else { 0.2 },
                                graphic: ParamGraphic::LevelBar,
                                locked: false,
                            },
                            OledParamColumn {
                                label: "Past".into(),
                                value_text: if self.sequencer.pattern_clipboard.is_some() { "RDY".into() } else { "---".into() },
                                norm: if self.sequencer.pattern_clipboard.is_some() { 1.0 } else { 0.0 },
                                graphic: ParamGraphic::LevelBar,
                                locked: false,
                            },
                            OledParamColumn {
                                label: "Clr".into(),
                                value_text: "CLK".into(),
                                norm: 0.3,
                                graphic: ParamGraphic::DecayCurve,
                                locked: false,
                            },
                            OledParamColumn {
                                label: "Solo".into(),
                                value_text: if tr.soloed { "ON".into() } else { "OFF".into() },
                                norm: if tr.soloed { 1.0 } else { 0.0 },
                                graphic: ParamGraphic::RingDial,
                                locked: tr.soloed,
                            },
                        ],
                    }
                };
                self.oled
                    .draw_four_param_columns(&cols, self.track_params_page, 2, self.last_touched_knob);
            }
            Screen::GlobalSound => {
                self.oled.draw_text(0, 0, "GLOBAL SOUND", true);
                self.oled
                    .draw_text(86, 0, &format!("{:3}BPM", self.sequencer.bpm.round() as i32), true);
                self.oled.draw_hline(0, 127, 10, true);
                self.oled
                    .draw_text(0, 14, &format!("FW: {}", self.firmware.active_plugin_id), true);
                // Live stereo level meter bar
                let ml = (self.peak_l.clamp(0.0, 1.0) * 56.0) as i32;
                let mr = (self.peak_r.clamp(0.0, 1.0) * 56.0) as i32;
                self.oled.draw_text(0, 23, "L", true);
                self.oled.fill_rect(8, 24, ml, 2, true);
                self.oled.draw_text(66, 23, "R", true);
                self.oled.fill_rect(74, 24, mr, 2, true);

                let cols = [
                    OledParamColumn {
                        label: "Input".into(),
                        value_text: format_level_db(self.global_fx.input_level),
                        norm: self.global_fx.input_level as f32 / 4095.0,
                        graphic: ParamGraphic::LevelBar,
                        locked: false,
                    },
                    OledParamColumn {
                        label: "Delay".into(),
                        value_text: format_level_db(self.global_fx.delay_level),
                        norm: self.global_fx.delay_level as f32 / 4095.0,
                        graphic: ParamGraphic::DecayCurve,
                        locked: false,
                    },
                    OledParamColumn {
                        label: "Revrb".into(),
                        value_text: format_level_db(self.global_fx.reverb_level),
                        norm: self.global_fx.reverb_level as f32 / 4095.0,
                        graphic: ParamGraphic::RingDial,
                        locked: false,
                    },
                    OledParamColumn {
                        label: "Mastr".into(),
                        value_text: format_level_db(self.global_fx.master_level),
                        norm: self.global_fx.master_level as f32 / 4095.0,
                        graphic: ParamGraphic::LevelBar,
                        locked: false,
                    },
                ];
                self.oled
                    .draw_four_param_columns(&cols, 0, 3, self.last_touched_knob);
            }
            Screen::Mixer => {
                let start = self.mixer_group_page * 4;
                let row_names = ["LEVEL", "PAN", "FX1", "FX2", "FILT"];
                let row_name = row_names[self.mixer_param_row.min(4)];
                self.oled.draw_text(
                    0,
                    0,
                    &format!("MIX {:<5} T{:02}-T{:02}", row_name, start + 1, start + 4),
                    true,
                );
                self.oled.draw_hline(0, 127, 10, true);
                let cols: [OledParamColumn; 4] = std::array::from_fn(|c| {
                    let ti = start + c;
                    let t = &self.sequencer.tracks[ti];
                    let (value_text, norm, graphic) = match self.mixer_param_row {
                        0 => (
                            if t.muted { "MUTE".into() } else { format_level_db(t.level) },
                            t.level as f32 / 4095.0,
                            ParamGraphic::LevelBar,
                        ),
                        1 => (
                            format_pan(t.pan),
                            (t.pan as f32 + 4095.0) / 8190.0,
                            ParamGraphic::PanDial,
                        ),
                        2 => (
                            format!("{}%", (t.send_fx1 * 100) / 4095),
                            t.send_fx1 as f32 / 4095.0,
                            ParamGraphic::DecayCurve,
                        ),
                        3 => (
                            format!("{}%", (t.send_fx2 * 100) / 4095),
                            t.send_fx2 as f32 / 4095.0,
                            ParamGraphic::RingDial,
                        ),
                        _ => {
                            let mid = t.active_machine_id();
                            if let Some(mdef) = self.defs.machine_by_id(mid) {
                                let pidx = mdef
                                    .parameters
                                    .iter()
                                    .position(|p| {
                                        let n = p.name.to_ascii_lowercase();
                                        n.contains("cut") || n.contains("flt") || n.contains("tone")
                                    })
                                    .unwrap_or(0);
                                if let Some(pdef) = mdef.parameters.get(pidx) {
                                    let v = t.param_values.get(pidx).copied().unwrap_or(pdef.def);
                                    (
                                        pdef.format_oled_value(v),
                                        pdef.normalize(v),
                                        ParamGraphic::TriangleFilter,
                                    )
                                } else {
                                    ("--".into(), 0.5, ParamGraphic::TriangleFilter)
                                }
                            } else {
                                ("--".into(), 0.5, ParamGraphic::TriangleFilter)
                            }
                        }
                    };
                    OledParamColumn {
                        label: format!("T{:02}", ti + 1),
                        value_text,
                        norm,
                        graphic,
                        locked: t.muted,
                    }
                });
                self.oled
                    .draw_four_param_columns(&cols, self.mixer_group_page, 4, self.last_touched_knob);
            }
            Screen::Tempo => {
                self.oled.draw_text(0, 0, "TEMPO & CLOCK", true);
                self.oled.draw_hline(0, 127, 10, true);
                self.oled.draw_text(
                    0,
                    16,
                    if self.sequencer.playing {
                        "PLAYING (DAW SYNC)"
                    } else {
                        "STOPPED"
                    },
                    true,
                );
                let cols = [
                    OledParamColumn {
                        label: "BPM".into(),
                        value_text: format!("{:.1}", self.sequencer.bpm),
                        norm: (self.sequencer.bpm - 30.0) / 270.0,
                        graphic: ParamGraphic::SineWave,
                        locked: false,
                    },
                    OledParamColumn {
                        label: "Swng".into(),
                        value_text: format!("{}%", self.sequencer.shuffle.round() as i32),
                        norm: self.sequencer.shuffle / 100.0,
                        graphic: ParamGraphic::RingDial,
                        locked: false,
                    },
                    OledParamColumn {
                        label: "Top".into(),
                        value_text: format!("{}", self.sequencer.time_sig_top),
                        norm: self.sequencer.time_sig_top as f32 / 16.0,
                        graphic: ParamGraphic::LevelBar,
                        locked: false,
                    },
                    OledParamColumn {
                        label: "Bot".into(),
                        value_text: format!("{}", self.sequencer.time_sig_bottom),
                        norm: self.sequencer.time_sig_bottom as f32 / 16.0,
                        graphic: ParamGraphic::LevelBar,
                        locked: false,
                    },
                ];
                self.oled
                    .draw_four_param_columns(&cols, 2, 3, self.last_touched_knob);
            }
            Screen::Fx1 => {
                self.oled.draw_text(
                    0,
                    0,
                    &format!("FX1 DELAY   PG {}/3", self.fx1_page + 1),
                    true,
                );
                self.oled.draw_hline(0, 127, 10, true);
                let cols = match self.fx1_page {
                    0 => [
                        OledParamColumn {
                            label: "Time".into(),
                            value_text: format!("{}ms", 20 + (self.global_fx.fx1_time * 980) / 4095),
                            norm: self.global_fx.fx1_time as f32 / 4095.0,
                            graphic: ParamGraphic::DecayCurve,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Fdbk".into(),
                            value_text: format!("{}%", (self.global_fx.fx1_feedback * 100) / 4095),
                            norm: self.global_fx.fx1_feedback as f32 / 4095.0,
                            graphic: ParamGraphic::RingDial,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Wdth".into(),
                            value_text: format!("{}%", (self.global_fx.fx1_width * 100) / 4095),
                            norm: self.global_fx.fx1_width as f32 / 4095.0,
                            graphic: ParamGraphic::PanDial,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Wet".into(),
                            value_text: format!("{}%", (self.global_fx.delay_level * 100) / 4095),
                            norm: self.global_fx.delay_level as f32 / 4095.0,
                            graphic: ParamGraphic::LevelBar,
                            locked: false,
                        },
                    ],
                    1 => [
                        OledParamColumn {
                            label: "Sync".into(),
                            value_text: if self.global_fx.fx1_sync { "ON".into() } else { "OFF".into() },
                            norm: if self.global_fx.fx1_sync { 1.0 } else { 0.0 },
                            graphic: ParamGraphic::RingDial,
                            locked: self.global_fx.fx1_sync,
                        },
                        OledParamColumn {
                            label: "Frze".into(),
                            value_text: if self.global_fx.fx1_freeze { "ON".into() } else { "OFF".into() },
                            norm: if self.global_fx.fx1_freeze { 1.0 } else { 0.0 },
                            graphic: ParamGraphic::RingDial,
                            locked: self.global_fx.fx1_freeze,
                        },
                        OledParamColumn {
                            label: "Mode".into(),
                            value_text: if self.global_fx.fx1_tape_digital { "DIG".into() } else { "TAPE".into() },
                            norm: if self.global_fx.fx1_tape_digital { 1.0 } else { 0.2 },
                            graphic: ParamGraphic::SineWave,
                            locked: false,
                        },
                        OledParamColumn {
                            label: ">Rev".into(),
                            value_text: format!("{}%", (self.global_fx.fx1_fx_send * 100) / 4095),
                            norm: self.global_fx.fx1_fx_send as f32 / 4095.0,
                            graphic: ParamGraphic::LevelBar,
                            locked: false,
                        },
                    ],
                    _ => [
                        OledParamColumn {
                            label: "Base".into(),
                            value_text: format!("{}%", (self.global_fx.fx1_base * 100) / 4095),
                            norm: self.global_fx.fx1_base as f32 / 4095.0,
                            graphic: ParamGraphic::TriangleFilter,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "FWdt".into(),
                            value_text: format!("{}%", (self.global_fx.fx1_filter_width * 100) / 4095),
                            norm: self.global_fx.fx1_filter_width as f32 / 4095.0,
                            graphic: ParamGraphic::TriangleFilter,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "InHP".into(),
                            value_text: format!("{}%", (self.global_fx.fx1_input_hp * 100) / 4095),
                            norm: self.global_fx.fx1_input_hp as f32 / 4095.0,
                            graphic: ParamGraphic::TriangleFilter,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Wet".into(),
                            value_text: format!("{}%", (self.global_fx.delay_level * 100) / 4095),
                            norm: self.global_fx.delay_level as f32 / 4095.0,
                            graphic: ParamGraphic::LevelBar,
                            locked: false,
                        },
                    ],
                };
                self.oled
                    .draw_four_param_columns(&cols, self.fx1_page, 3, self.last_touched_knob);
            }
            Screen::Fx2 => {
                self.oled.draw_text(
                    0,
                    0,
                    &format!("FX2 REVERB  PG {}/2", self.fx2_page + 1),
                    true,
                );
                self.oled.draw_hline(0, 127, 10, true);
                let cols = if self.fx2_page == 0 {
                    [
                        OledParamColumn {
                            label: "Time".into(),
                            value_text: format!("{}%", (self.global_fx.fx2_time * 100) / 4095),
                            norm: self.global_fx.fx2_time as f32 / 4095.0,
                            graphic: ParamGraphic::DecayCurve,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Damp".into(),
                            value_text: format!("{}%", (self.global_fx.fx2_lp * 100) / 4095),
                            norm: self.global_fx.fx2_lp as f32 / 4095.0,
                            graphic: ParamGraphic::TriangleFilter,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Diff".into(),
                            value_text: format!("{}%", (self.global_fx.fx2_diffuse * 100) / 4095),
                            norm: self.global_fx.fx2_diffuse as f32 / 4095.0,
                            graphic: ParamGraphic::DirtWave,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Wet".into(),
                            value_text: format!("{}%", (self.global_fx.reverb_level * 100) / 4095),
                            norm: self.global_fx.reverb_level as f32 / 4095.0,
                            graphic: ParamGraphic::LevelBar,
                            locked: false,
                        },
                    ]
                } else {
                    [
                        OledParamColumn {
                            label: "InGn".into(),
                            value_text: format!("{}%", (self.global_fx.fx2_input_gain * 100) / 4095),
                            norm: self.global_fx.fx2_input_gain as f32 / 4095.0,
                            graphic: ParamGraphic::LevelBar,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "PDly".into(),
                            value_text: format!("{}ms", (self.global_fx.fx2_predelay * 200) / 4095),
                            norm: self.global_fx.fx2_predelay as f32 / 4095.0,
                            graphic: ParamGraphic::DecayCurve,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "InHP".into(),
                            value_text: format!("{}%", (self.global_fx.fx2_hp * 100) / 4095),
                            norm: self.global_fx.fx2_hp as f32 / 4095.0,
                            graphic: ParamGraphic::TriangleFilter,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Wet".into(),
                            value_text: format!("{}%", (self.global_fx.reverb_level * 100) / 4095),
                            norm: self.global_fx.reverb_level as f32 / 4095.0,
                            graphic: ParamGraphic::LevelBar,
                            locked: false,
                        },
                    ]
                };
                self.oled
                    .draw_four_param_columns(&cols, self.fx2_page, 2, self.last_touched_knob);
            }
            Screen::Master => {
                self.oled.draw_text(
                    0,
                    0,
                    &format!("MASTER/COMP PG {}/2", self.master_page + 1),
                    true,
                );
                self.oled.draw_hline(0, 127, 10, true);
                let cols = if self.master_page == 0 {
                    [
                        OledParamColumn {
                            label: "Lev".into(),
                            value_text: format_level_db(self.global_fx.master_level),
                            norm: self.global_fx.master_level as f32 / 4095.0,
                            graphic: ParamGraphic::LevelBar,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Drv".into(),
                            value_text: format!("{}%", (self.global_fx.master_drive * 100) / 4095),
                            norm: self.global_fx.master_drive as f32 / 4095.0,
                            graphic: ParamGraphic::DirtWave,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "CMix".into(),
                            value_text: format!("{}%", (self.global_fx.comp_mix * 100) / 4095),
                            norm: self.global_fx.comp_mix as f32 / 4095.0,
                            graphic: ParamGraphic::RingDial,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Thrs".into(),
                            value_text: format!("{}dB", -80 + (self.global_fx.comp_thresh * 80) / 4095),
                            norm: self.global_fx.comp_thresh as f32 / 4095.0,
                            graphic: ParamGraphic::TriangleFilter,
                            locked: false,
                        },
                    ]
                } else {
                    [
                        OledParamColumn {
                            label: "Rat".into(),
                            value_text: format!("{}%", (self.global_fx.comp_ratio * 100) / 4095),
                            norm: self.global_fx.comp_ratio as f32 / 4095.0,
                            graphic: ParamGraphic::RingDial,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Atk".into(),
                            value_text: format!("{}ms", (self.global_fx.comp_atk * 30) / 4095),
                            norm: self.global_fx.comp_atk as f32 / 4095.0,
                            graphic: ParamGraphic::DecayCurve,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Rel".into(),
                            value_text: format!("{}ms", 40 + (self.global_fx.comp_rel * 1960) / 4095),
                            norm: self.global_fx.comp_rel as f32 / 4095.0,
                            graphic: ParamGraphic::DecayCurve,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Gain".into(),
                            value_text: format!("+{}dB", (self.global_fx.comp_gain * 60) / 4095),
                            norm: self.global_fx.comp_gain as f32 / 4095.0,
                            graphic: ParamGraphic::LevelBar,
                            locked: self.global_fx.comp_lpf,
                        },
                    ]
                };
                self.oled
                    .draw_four_param_columns(&cols, self.master_page, 2, self.last_touched_knob);
            }
            Screen::PatternSelect => {
                let hdr = if let Some(q) = self.sequencer.pending_global_pattern {
                    format!("PAT T{:02}  [NEXT:P{}]", self.active_track + 1, q + 1)
                } else {
                    format!("PAT T{:02}  [SHF:ALL]", self.active_track + 1)
                };
                self.oled.draw_text(0, 0, &hdr, true);
                self.oled.draw_hline(0, 127, 9, true);
                for row in 0..NUM_PATTERNS {
                    let y = 12 + (row as i32) * 8;
                    let selected = row == self.pattern_cursor;
                    let active = row == tr.active_pattern;
                    let queued = self.sequencer.pending_global_pattern == Some(row);
                    if selected {
                        self.oled.fill_rect(0, y - 1, 128, 8, true);
                    }
                    let tag = if queued {
                        "[QUEUE]"
                    } else if active {
                        "[ACTIVE]"
                    } else {
                        ""
                    };
                    let line = format!(
                        "{} P{}  LEN:{:02} {}",
                        if selected { ">" } else { " " },
                        row + 1,
                        tr.patterns[row].length,
                        tag
                    );
                    self.oled.draw_text(2, y, &line, !selected);
                }
            }
            Screen::ProjectMenu => {
                self.oled.draw_text(0, 0, "PROJECT / SD CARD", true);
                self.oled.draw_hline(0, 127, 9, true);
                let visible = 5usize;
                let scroll = self.project_cursor.saturating_sub(visible - 1);
                for i in 0..visible {
                    let idx = scroll + i;
                    if idx >= PROJECT_MENU_ITEMS.len() {
                        break;
                    }
                    let y = 13 + (i as i32) * 10;
                    let sel = idx == self.project_cursor;
                    if sel {
                        self.oled.fill_rect(0, y - 1, 128, 9, true);
                    }
                    self.oled
                        .draw_text(3, y, PROJECT_MENU_ITEMS[idx], !sel);
                }
            }
            Screen::SoundPresetBrowser => {
                let presets = self
                    .sd_library
                    .presets_for_machines(&self.sequencer.tracks[self.active_track].available_machines);
                self.oled.draw_text(
                    0,
                    0,
                    &format!("T{:02} PRESETS ({})", self.active_track + 1, presets.len()),
                    true,
                );
                self.oled.draw_hline(0, 127, 9, true);
                let visible = 5usize;
                let scroll = self.sound_preset_cursor.saturating_sub(visible - 1);
                for i in 0..visible {
                    let idx = scroll + i;
                    let Some(pr) = presets.get(idx) else {
                        break;
                    };
                    let y = 13 + (i as i32) * 10;
                    let sel = idx == self.sound_preset_cursor;
                    if sel {
                        self.oled.fill_rect(0, y - 1, 128, 9, true);
                    }
                    let short: String = pr.name.chars().take(19).collect();
                    let line = format!("{}{}", if sel { ">" } else { " " }, short);
                    self.oled.draw_text(2, y, &line, !sel);
                }
            }
            Screen::TrackKitBrowser => {
                self.oled.draw_text(
                    0,
                    0,
                    &format!("SD CARD KITS ({})", self.sd_library.track_kits.len()),
                    true,
                );
                self.oled.draw_hline(0, 127, 9, true);
                let visible = 5usize;
                let scroll = self.track_kit_cursor.saturating_sub(visible - 1);
                for i in 0..visible {
                    let idx = scroll + i;
                    let Some(kit) = self.sd_library.track_kits.get(idx) else {
                        break;
                    };
                    let y = 13 + (i as i32) * 10;
                    let sel = idx == self.track_kit_cursor;
                    let act = kit.name == self.active_kit_name;
                    if sel {
                        self.oled.fill_rect(0, y - 1, 128, 9, true);
                    }
                    let short: String = kit.name.chars().take(18).collect();
                    let line = format!("{}{}", if act { "*" } else if sel { ">" } else { " " }, short);
                    self.oled.draw_text(2, y, &line, !sel);
                }
            }
            Screen::SdSampleBrowser => {
                self.oled.draw_text(
                    0,
                    0,
                    &format!(
                        "SD WAVS {}/{}",
                        (self.sd_sample_cursor + 1).min(self.sd_library.samples.len()),
                        self.sd_library.samples.len()
                    ),
                    true,
                );
                self.oled.draw_hline(0, 127, 9, true);
                let visible = 5usize;
                let scroll = self.sd_sample_cursor.saturating_sub(visible - 1);
                for i in 0..visible {
                    let idx = scroll + i;
                    let Some(smp) = self.sd_library.samples.get(idx) else {
                        break;
                    };
                    let y = 13 + (i as i32) * 10;
                    let sel = idx == self.sd_sample_cursor;
                    if sel {
                        self.oled.fill_rect(0, y - 1, 128, 9, true);
                    }
                    let tag: String = smp.category.chars().take(3).collect();
                    let nm: String = smp.name.chars().take(14).collect();
                    let line = format!("[{tag}] {nm}");
                    self.oled.draw_text(2, y, &line, !sel);
                }
            }
            Screen::CtagPluginBrowser => {
                self.oled.draw_text(
                    0,
                    0,
                    &format!("CTAG PLUGINS ({})", self.ctag_plugins.len()),
                    true,
                );
                self.oled.draw_hline(0, 127, 9, true);
                let visible = 5usize;
                let scroll = self.ctag_plugin_cursor.saturating_sub(visible - 1);
                for i in 0..visible {
                    let idx = scroll + i;
                    let Some(pid) = self.ctag_plugins.get(idx) else {
                        break;
                    };
                    let y = 13 + (i as i32) * 10;
                    let sel = idx == self.ctag_plugin_cursor;
                    let is_act = pid == &self.firmware.active_plugin_id;
                    if sel {
                        self.oled.fill_rect(0, y - 1, 128, 9, true);
                    }
                    let label = if is_act {
                        format!("* {pid}")
                    } else {
                        format!("  {pid}")
                    };
                    self.oled.draw_text(2, y, &label, !sel);
                }
            }
            Screen::CtagPluginControl => {
                let title = format!("CTAG: {}", self.firmware.active_plugin_id);
                self.oled.draw_text(0, 0, &title, true);
                self.oled.draw_hline(0, 127, 9, true);
                let pages = ((self.ctag_active_params.len().max(1) + 3) / 4).max(1);
                let patch_info = self
                    .sd_library
                    .plugin_patches
                    .get(&self.firmware.active_plugin_id)
                    .and_then(|v| v.get(self.ctag_patch_idx).map(|p| (self.ctag_patch_idx + 1, v.len(), p.name.as_str())));
                let sub_line = if let Some((pi, pn, pname)) = patch_info {
                    let short: String = pname.chars().take(11).collect();
                    format!("P{pi}/{pn} {short}")
                } else {
                    format!("Page {}/{}  F1:Menu", self.ctag_param_page + 1, pages)
                };
                self.oled.draw_text(0, 14, &sub_line, true);
                let cols: [OledParamColumn; 4] = std::array::from_fn(|c| {
                    let idx = self.ctag_param_page * 4 + c;
                    if let Some(p) = self.ctag_active_params.get(idx) {
                        let span = (p.max - p.min).max(1) as f32;
                        let norm = ((p.current - p.min) as f32 / span).clamp(0.0, 1.0);
                        OledParamColumn {
                            label: p.name.clone(),
                            value_text: format!("{}", p.current),
                            norm,
                            graphic: match c {
                                0 => ParamGraphic::SineWave,
                                1 => ParamGraphic::TriangleFilter,
                                2 => ParamGraphic::DecayCurve,
                                _ => ParamGraphic::DirtWave,
                            },
                            locked: false,
                        }
                    } else {
                        OledParamColumn {
                            label: String::new(),
                            value_text: String::new(),
                            norm: 0.0,
                            graphic: ParamGraphic::RingDial,
                            locked: false,
                        }
                    }
                });
                self.oled
                    .draw_four_param_columns(&cols, self.ctag_param_page, pages, self.last_touched_knob);
            }
            Screen::FirmwareInfo => {
                self.oled.draw_text(0, 0, "FIRMWARE INFO", true);
                self.oled.draw_hline(0, 127, 9, true);
                self.oled
                    .draw_text(0, 13, &format!("FW: {}", self.firmware.name), true);
                self.oled
                    .draw_text(0, 23, &format!("VER: {}", self.firmware.version), true);
                self.oled
                    .draw_text(0, 33, &format!("DSP: {}", self.firmware.active_plugin_id), true);
                self.oled
                    .draw_text(0, 43, &format!("ROM: {}", self.firmware.sample_rom_name), true);
                self.oled.draw_text(0, 54, &self.firmware.notes, true);
            }
        }

        // Overlays
        match self.overlay {
            Overlay::TrackSelect => {
                self.oled.fill_rect(4, 12, 120, 42, false);
                self.oled.stroke_rect(4, 12, 120, 42, true);
                self.oled.draw_text_centered(64, 16, 18, "SELECT TRACK 1-16", true);
                self.oled.draw_text_centered(
                    64,
                    28,
                    18,
                    &format!(
                        "T{:02} {}{}",
                        self.active_track + 1,
                        tr.name,
                        if tr.soloed { " [S]" } else if tr.muted { " [M]" } else { "" }
                    ),
                    true,
                );
                self.oled.draw_text_centered(64, 41, 18, "SHF:MUTE HYP:SOLO", true);
            }
            Overlay::StepEditor(step_idx) => {
                let st = pat.steps.get(step_idx).cloned().unwrap_or_default();
                self.oled.fill_rect(0, 10, 128, 54, false);
                self.oled.draw_hline(0, 127, 10, true);
                self.oled.draw_text(
                    2,
                    12,
                    &format!("STEP {:02}  PG {}/2", step_idx + 1, self.step_editor_page + 1),
                    true,
                );
                let cols = if self.step_editor_page == 0 {
                    let names = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
                    let note_txt = format!("{}{}", names[(st.note % 12) as usize], (st.note as i32 / 12) - 1);
                    [
                        OledParamColumn {
                            label: "Note".into(),
                            value_text: note_txt,
                            norm: st.note as f32 / 127.0,
                            graphic: ParamGraphic::SineWave,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Vel".into(),
                            value_text: format!("{}", st.velocity),
                            norm: st.velocity as f32 / 127.0,
                            graphic: ParamGraphic::LevelBar,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Gate".into(),
                            value_text: format!("{}st", st.gate_steps),
                            norm: st.gate_steps as f32 / 16.0,
                            graphic: ParamGraphic::DecayCurve,
                            locked: false,
                        },
                        OledParamColumn {
                            label: "Prob".into(),
                            value_text: format!("{}%", st.probability),
                            norm: st.probability as f32 / 100.0,
                            graphic: ParamGraphic::RingDial,
                            locked: false,
                        },
                    ]
                } else {
                    [
                        OledParamColumn {
                            label: "Rtch".into(),
                            value_text: format!("{}x", st.ratchets),
                            norm: (st.ratchets.saturating_sub(1)) as f32 / 7.0,
                            graphic: ParamGraphic::DirtWave,
                            locked: st.ratchets > 1,
                        },
                        OledParamColumn {
                            label: "Mcro".into(),
                            value_text: format!("{:+}%", st.micro_timing),
                            norm: (st.micro_timing as f32 + 50.0) / 100.0,
                            graphic: ParamGraphic::PanDial,
                            locked: st.micro_timing != 0,
                        },
                        OledParamColumn {
                            label: "PLks".into(),
                            value_text: format!("{}", st.plocks.len()),
                            norm: (st.plocks.len().min(8) as f32) / 8.0,
                            graphic: ParamGraphic::RingDial,
                            locked: !st.plocks.is_empty(),
                        },
                        OledParamColumn {
                            label: "Step".into(),
                            value_text: if st.active { "ON".into() } else { "OFF".into() },
                            norm: if st.active { 1.0 } else { 0.0 },
                            graphic: ParamGraphic::LevelBar,
                            locked: st.active,
                        },
                    ]
                };
                self.oled
                    .draw_four_param_columns(&cols, self.step_editor_page, 2, self.last_touched_knob);
            }
            Overlay::MixerSelect => {
                self.oled.fill_rect(4, 10, 120, 44, false);
                self.oled.stroke_rect(4, 10, 120, 44, true);
                self.oled.draw_text_centered(64, 14, 18, "QUICK JUMP", true);
                self.oled.draw_text(10, 26, "1:TRK 2:PAT 3:MIX", true);
                self.oled.draw_text(10, 38, "4:TMP 5:MST 6:FX1", true);
            }
            Overlay::ParamEditor { param_idx, col } => {
                let pname = self
                    .defs
                    .machine_by_id(mid)
                    .and_then(|m| m.parameters.get(param_idx))
                    .map(|p| p.name.as_str())
                    .unwrap_or("PARAM");
                let auto = tr.param_auto.get(&param_idx).copied().unwrap_or_default();
                self.oled.fill_rect(0, 10, 128, 54, false);
                self.oled.draw_hline(0, 127, 10, true);
                self.oled.draw_text(
                    2,
                    12,
                    &format!("AUTO:{} [K{}:OK]", pname, col + 1),
                    true,
                );
                let cols = [
                    OledParamColumn {
                        label: "Mode".into(),
                        value_text: auto.mode.label().into(),
                        norm: match auto.mode {
                            ParamAutoMode::Fixed => 0.0,
                            ParamAutoMode::Lfo => 0.5,
                            ParamAutoMode::Random => 1.0,
                        },
                        graphic: ParamGraphic::SineWave,
                        locked: false,
                    },
                    OledParamColumn {
                        label: "Amt".into(),
                        value_text: format!("{:+}", auto.amount),
                        norm: (auto.amount as f32 + 127.0) / 254.0,
                        graphic: ParamGraphic::PanDial,
                        locked: false,
                    },
                    OledParamColumn {
                        label: "Spd".into(),
                        value_text: format!("{}x", auto.speed),
                        norm: auto.speed as f32 / 64.0,
                        graphic: ParamGraphic::RingDial,
                        locked: false,
                    },
                    OledParamColumn {
                        label: "Per".into(),
                        value_text: format!("{}st", auto.period_steps),
                        norm: auto.period_steps as f32 / 64.0,
                        graphic: ParamGraphic::LevelBar,
                        locked: false,
                    },
                ];
                self.oled
                    .draw_four_param_columns(&cols, 0, 1, self.last_touched_knob);
            }
            Overlay::MidiCcMap { param_idx, .. } => {
                let pname = self
                    .defs
                    .machine_by_id(mid)
                    .and_then(|m| m.parameters.get(param_idx))
                    .map(|p| p.name.as_str())
                    .unwrap_or("PARAM");
                let cc_str = match tr.midi_cc_map.get(&param_idx) {
                    Some(&cc) => format!("CC {:03}", cc),
                    None => "OFF".to_string(),
                };
                self.oled.fill_rect(6, 12, 116, 42, false);
                self.oled.stroke_rect(6, 12, 116, 42, true);
                self.oled.draw_text_centered(64, 16, 18, &format!("MIDI CC: {pname}"), true);
                self.oled.draw_text_centered(64, 29, 18, &cc_str, true);
                self.oled.draw_text_centered(64, 42, 18, "TURN:SET  CLK:OK", true);
            }
            _ => {}
        }

        // Live Input Sampling indicator
        if self.input_recording {
            let secs = self.input_record_buf.len() as f32 / self.input_record_sr.max(1.0);
            self.oled.fill_rect(0, 0, 74, 9, true);
            self.oled
                .draw_text(2, 1, &format!("REC IN {:.1}s", secs), false);
        }

        // Modifier indicator badge (top-right corner) while keyboard or button SHIFT / HYPER is held
        if self.shift_held || self.hyper_held {
            let badge = match (self.shift_held, self.hyper_held) {
                (true, true) => "S+H",
                (true, false) => "SHF",
                (false, true) => "HYP",
                _ => "",
            };
            self.oled.fill_rect(107, 0, 21, 9, true);
            self.oled.draw_text(109, 1, badge, false);
        }

        // Toast banner at bottom
        if let Some((msg, _)) = &self.toast {
            self.oled.fill_rect(2, 52, 124, 11, true);
            self.oled.draw_text_centered(64, 54, 20, msg, false);
        }
    }
}

fn sync_all_tracks_to_engine(
    engine: &mut CtagEngine,
    seq: &Sequencer,
    _defs: &SynthDefinitions,
    fx: &GlobalFxState,
) {
    for tr in &seq.tracks {
        let mid = tr.active_machine_id();
        let vm = SdCardLibrary::default_volmult_for_machine(mid);
        let _ = engine.set_track_machine(tr.index as u8, mid, vm);
        let eff_muted = !seq.is_track_audible(tr.index);
        let _ = engine.set_track_mute(tr.index as u8, eff_muted);
        let ch = format!("ch{}", tr.index + 1);
        let _ = engine.set_param(&format!("{ch}_lev"), tr.level);
        let _ = engine.set_param(&format!("{ch}_pan"), tr.pan);
        let _ = engine.set_param(&format!("{ch}_fx1"), tr.send_fx1);
        let _ = engine.set_param(&format!("{ch}_fx2"), tr.send_fx2);
    }
    let _ = engine.set_param("sum_lev", fx.master_level);
    let _ = engine.set_param("sum_drive", fx.master_drive);
    let _ = engine.set_param("sum_mute", i32::from(fx.master_muted));
    let _ = engine.set_param("c_mix", fx.comp_mix);
    let _ = engine.set_param("c_thres", fx.comp_thresh);
    let _ = engine.set_param("c_ratio", fx.comp_ratio);
    let _ = engine.set_param("c_atk", fx.comp_atk);
    let _ = engine.set_param("c_rel", fx.comp_rel);
    let _ = engine.set_param("c_gain", fx.comp_gain);
    let _ = engine.set_param("c_lpf", i32::from(fx.comp_lpf));
    let _ = engine.set_param("fx1_amount", fx.delay_level);
    let _ = engine.set_param("fx1_time_ms", fx.fx1_time);
    let _ = engine.set_param("fx1_feedback", fx.fx1_feedback);
    let _ = engine.set_param("fx1_st_width", fx.fx1_width);
    let _ = engine.set_param("fx1_sync", i32::from(fx.fx1_sync));
    let _ = engine.set_param("fx1_freeze", i32::from(fx.fx1_freeze));
    let _ = engine.set_param("fx1_tape_digital", i32::from(fx.fx1_tape_digital));
    let _ = engine.set_param("fx1_fx_send", fx.fx1_fx_send);
    let _ = engine.set_param("fx1_base", fx.fx1_base);
    let _ = engine.set_param("fx1_width", fx.fx1_filter_width);
    let _ = engine.set_param("fx1_input_hp", fx.fx1_input_hp);
    let _ = engine.set_param("fx2_amount", fx.reverb_level);
    let _ = engine.set_param("fx2_time", fx.fx2_time);
    let _ = engine.set_param("fx2_lp", fx.fx2_lp);
    let _ = engine.set_param("fx2_diffuse", fx.fx2_diffuse);
    let _ = engine.set_param("fx2_input_gain", fx.fx2_input_gain);
    let _ = engine.set_param("fx2_predelay", fx.fx2_predelay);
    let _ = engine.set_param("fx2_hp", fx.fx2_hp);
}

fn step_to_chromatic_note(step: usize, octave: i8) -> Option<u8> {
    // Steps 2..7 (indices 1..6) = black keys / upper row, steps 9..16 (indices 8..15) = white keys
    let semitone: i32 = match step {
        8 => 0,  // C
        1 => 1,  // C#
        9 => 2,  // D
        2 => 3,  // D#
        10 => 4, // E
        11 => 5, // F
        4 => 6,  // F#
        12 => 7, // G
        5 => 8,  // G#
        13 => 9, // A
        6 => 10, // A#
        14 => 11,// B
        15 => 12,// C+1
        _ => return None,
    };
    let note = 48 + (octave as i32) * 12 + semitone;
    Some(note.clamp(0, 127) as u8)
}

fn format_level_db(val: i32) -> String {
    if val <= 8 {
        "OFF".to_string()
    } else if (val - 2048).abs() < 64 {
        "0dB".to_string()
    } else {
        let ratio = (val as f32 / 2048.0).max(0.001);
        let db = 20.0 * ratio.log10() * 2.0; // squared fader law
        if db >= 0.0 {
            format!("+{:.0}dB", db)
        } else {
            format!("{:.0}dB", db)
        }
    }
}

fn format_pan(pan: i32) -> String {
    let p = ((pan as f32 / 4095.0) * 50.0).round() as i32;
    if p == 0 {
        "C".to_string()
    } else if p < 0 {
        format!("L{}", -p)
    } else {
        format!("R{}", p)
    }
}
