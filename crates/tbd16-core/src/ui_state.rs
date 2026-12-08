use serde::{Deserialize, Serialize};
use tbd16_dsp::{available_plugin_ids, CtagEngine, CtagParamSpec};

use crate::firmware::{FirmwareInfo, FirmwareKind};
use crate::io_jobs::{IoRequest, RecordedInput};
use crate::midi_map::{
    scale14, scale7, CcInput, GlobalParam, MixParam, NrpnParser, SeqCc, SeqParam, Target,
    DEFAULT_CONTROL_CHANNEL,
};
use crate::oled::{OledFramebuffer, OledParamColumn};
use crate::sdcard_library::{SdCardLibrary, SoundPresetEntry};
use crate::sequencer::{
    param_cc, sort_timed_midi, ParamAutoMode, Sequencer, TimedMidi, NUM_PATTERNS, NUM_TRACKS,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RecordMode {
    Off,
    Live,
    #[default]
    Step,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Screen {
    BootSplash,
    #[default]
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
#[serde(default)]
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

impl GlobalFxState {
    /// Clamps every value into the engine's 0..=4095 parameter range.
    pub fn sanitize(&mut self) {
        for v in [
            &mut self.input_level,
            &mut self.delay_level,
            &mut self.reverb_level,
            &mut self.master_level,
            &mut self.master_drive,
            &mut self.comp_mix,
            &mut self.comp_thresh,
            &mut self.comp_ratio,
            &mut self.comp_atk,
            &mut self.comp_rel,
            &mut self.comp_gain,
            &mut self.fx1_time,
            &mut self.fx1_feedback,
            &mut self.fx1_width,
            &mut self.fx1_base,
            &mut self.fx1_fx_send,
            &mut self.fx1_filter_width,
            &mut self.fx1_input_hp,
            &mut self.fx2_time,
            &mut self.fx2_lp,
            &mut self.fx2_diffuse,
            &mut self.fx2_input_gain,
            &mut self.fx2_predelay,
            &mut self.fx2_hp,
        ] {
            *v = (*v).clamp(0, 4095);
        }
    }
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
#[derive(Debug, Clone, Default)]
pub struct HardwareLeds {
    pub func1_rgb: [u8; 3],
    pub func2_rgb: [u8; 3],
    pub rec_led_rgb: [u8; 3],
    pub step_rgb: [[u8; 3]; 16],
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

/// Persistent project state (host session / project file). Transient playback state is never
/// serialized; use [`Tbd16Runtime::snapshot_json`] / [`Tbd16Runtime::restore_snapshot_json`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tbd16Snapshot {
    pub sequencer: Sequencer,
    #[serde(default)]
    pub global_fx: GlobalFxState,
    #[serde(default)]
    pub active_track: usize,
    #[serde(default)]
    pub active_plugin_id: String,
    #[serde(default)]
    pub record_mode: RecordMode,
    #[serde(default)]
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

/// The host's transport as reported for one process block.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HostTransport {
    pub playing: bool,
    pub tempo_bpm: Option<f64>,
    /// Song position in quarter notes; negative during a count-in or pre-roll.
    pub pos_beats: Option<f64>,
}

/// Follows the host transport: starts the sequencer from the top when the host starts, stops it
/// and releases every sounding note when the host stops, and hands tempo and song position to
/// [`Tbd16Runtime::process_audio_synced`].
#[derive(Clone, Copy, Debug, Default)]
pub struct HostSync {
    last_playing: bool,
}

impl HostSync {
    /// Call once per block before [`Tbd16Runtime::process_audio_synced`], with `None` when
    /// syncing is off. Returns the `(host_bpm, host_pos_beats)` arguments for that call.
    pub fn update(
        &mut self,
        rt: &mut Tbd16Runtime,
        transport: Option<HostTransport>,
    ) -> (Option<f32>, Option<f64>) {
        rt.following_host = transport.is_some();
        let Some(t) = transport else {
            // Re-arm edge detection so turning sync back on mid-playback starts the sequencer.
            self.last_playing = false;
            return (None, None);
        };
        if t.playing && !self.last_playing {
            rt.sequencer.playing = true;
            rt.sequencer.reset_playhead();
            rt.state_rev = rt.state_rev.wrapping_add(1);
        } else if !t.playing && self.last_playing {
            rt.sequencer.playing = false;
            rt.stop_all_notes();
            rt.sequencer.reset_playhead();
            rt.state_rev = rt.state_rev.wrapping_add(1);
        }
        self.last_playing = t.playing;
        let bpm = t.tempo_bpm.map(|b| b as f32);
        let pos = if t.playing { t.pos_beats } else { None };
        (bpm, pos)
    }
}

/// Appends `ev` unless the scratch buffer is full (it never reallocates on the audio thread).
fn push_scratch(v: &mut Vec<TimedMidi>, ev: TimedMidi) {
    if v.len() < v.capacity() {
        v.push(ev);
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
    /// Track the current input recording will be assigned to.
    pub(crate) input_record_track: usize,
    /// Stopped recording waiting for [`Tbd16Runtime::take_pending_recording`].
    pub(crate) pending_recording: Option<RecordedInput>,
    /// Last host sample rate seen by the audio path (used to size the record buffer).
    pub(crate) last_sample_rate: f32,
    /// Disk I/O requested by UI actions, serviced outside the lock by the editor.
    pub(crate) io_requests: Vec<IoRequest>,

    // Held modifier / tactile button states
    pub shift_held: bool,
    pub hyper_held: bool,
    pub func3_held: bool,
    pub func4_held: bool,
    pub func5_held: bool,
    pub held_step: Option<usize>,
    /// Active step (pattern index) pressed in step-record mode: it is removed when its button is
    /// released, unless a parameter was locked on it while it was held.
    pub(crate) step_off_on_release: Option<usize>,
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

    // Reusable audio-thread MIDI buffer (avoids allocations in audio callback)
    pub(crate) midi_scratch: Vec<TimedMidi>,
    /// MIDI for the host's MIDI output, stamped with offsets inside the current block (events
    /// produced outside processing, e.g. by [`Tbd16Runtime::stop_all_notes`], use offset 0).
    /// The core only appends; the plugin drains it after each `process_audio_synced`.
    pub daw_midi_out: Vec<TimedMidi>,
    /// MIDI channel index (0-based) of the extended map and sequencer controls.
    pub midi_control_channel: u8,
    /// True while the host transport drives the sequencer (set by [`HostSync::update`]).
    pub following_host: bool,
    nrpn: NrpnParser,
}

/// Capacity of the internal per-block MIDI scratch buffer.
pub(crate) const MIDI_SCRATCH_CAPACITY: usize = 4096;
/// Capacity reserved for [`Tbd16Runtime::daw_midi_out`].
pub const DAW_MIDI_OUT_CAPACITY: usize = 8192;
/// If the host stops draining `daw_midi_out`, the oldest events beyond this count are dropped
/// at the start of a block so the buffer never reallocates on the audio thread.
const DAW_MIDI_OUT_SOFT_LIMIT: usize = DAW_MIDI_OUT_CAPACITY / 2;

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
            fw.sample_rom_bytes = std::fs::metadata(rom)
                .map(|m| m.len() as usize)
                .unwrap_or(0);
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
            input_record_track: 0,
            pending_recording: None,
            last_sample_rate: 48_000.0,
            io_requests: Vec::with_capacity(16),
            shift_held: false,
            hyper_held: false,
            func3_held: false,
            func4_held: false,
            func5_held: false,
            held_step: None,
            step_off_on_release: None,
            last_touched_knob: Some(0),
            encoder_angles: [0.0; 4],
            toast: None,
            oled: OledFramebuffer::default(),
            leds: HardwareLeds::default(),
            peak_l: 0.0,
            peak_r: 0.0,
            state_rev: 1,
            midi_scratch: Vec::with_capacity(MIDI_SCRATCH_CAPACITY),
            daw_midi_out: Vec::with_capacity(DAW_MIDI_OUT_CAPACITY),
            midi_control_channel: DEFAULT_CONTROL_CHANNEL,
            following_host: false,
            nrpn: NrpnParser::default(),
        };
        // The engine prints the details to stderr; the OLED has room for one short line.
        if !rt.engine.startup_warnings().is_empty() {
            rt.show_toast(if rt.engine.sample_rom_path().is_none() {
                "NO SAMPLE ROM FOUND"
            } else {
                "ENGINE WARNING: LOG"
            });
        }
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

    /// Installs a project snapshot after validating/sanitizing it (indices, lengths, ranges).
    ///
    /// Sustaining notes are released first; the restored sequencer is stopped and all transient
    /// playback/UI state (playhead, flashes, held steps, overlays) is reset.
    pub fn restore_snapshot(&mut self, snap: Tbd16Snapshot) {
        let mut snap = snap;
        snap.sanitize(&self.defs);
        self.stop_all_notes();
        self.sequencer = snap.sequencer;
        self.sequencer.playing = false;
        self.global_fx = snap.global_fx;
        self.active_track = snap.active_track.min(NUM_TRACKS - 1);
        self.record_mode = snap.record_mode;
        self.screen = snap.screen;
        self.overlay = Overlay::None;
        self.held_step = None;
        self.step_off_on_release = None;
        self.param_page = 0;
        self.step_page = 0;

        if !snap.active_plugin_id.is_empty()
            && !snap.active_plugin_id.starts_with("EXT:")
            && self
                .ctag_plugins
                .iter()
                .any(|p| p == &snap.active_plugin_id)
        {
            let _ = self.engine.load_plugin(&snap.active_plugin_id);
            self.firmware.active_plugin_id = snap.active_plugin_id;
        }
        if self.engine.is_groovebox() {
            sync_all_tracks_to_engine(
                &mut self.engine,
                &self.sequencer,
                &self.defs,
                &self.global_fx,
            );
        } else {
            self.ctag_active_params = self.engine.get_param_specs();
        }
        self.state_rev = self.state_rev.wrapping_add(1);
        self.refresh_oled_and_leds();
    }

    pub fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), 2.4));
    }

    pub fn spi_command(&mut self, req: SpiRequest) -> SpiResponse {
        // A plugin switch also updates the firmware info and, for the groovebox, the tracks
        if let SpiRequest::SetActivePlugin { plugin_id } = &req {
            return match self.switch_ctag_plugin(plugin_id) {
                Ok(()) => SpiResponse::Ok(plugin_id.clone()),
                Err(e) => SpiResponse::Err(e),
            };
        }
        let resp = execute_spi_command(&mut self.engine, &self.firmware, req);
        self.ctag_active_params = self.engine.get_param_specs();
        resp
    }

    pub fn switch_ctag_plugin(&mut self, plugin_id: &str) -> Result<(), String> {
        self.engine.load_plugin(plugin_id)?;
        self.firmware.active_plugin_id = plugin_id.to_string();
        if plugin_id == "GrooveBoxRack" {
            self.firmware.name = "GrooveBoxRack".to_string();
            self.firmware.kind = FirmwareKind::BuiltInGrooveBox;
            self.ctag_patch_idx = 0;
            sync_all_tracks_to_engine(
                &mut self.engine,
                &self.sequencer,
                &self.defs,
                &self.global_fx,
            );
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
    ///
    /// Note-offs for the host are appended to `daw_midi_out` at offset 0 (never cleared here).
    pub fn stop_all_notes(&mut self) {
        self.midi_scratch.clear();
        self.sequencer
            .stop_active_notes_split(&mut self.midi_scratch, &mut self.daw_midi_out);
        for i in 0..self.midi_scratch.len() {
            let ev = self.midi_scratch[i];
            self.engine.queue_midi(ev.as_bytes());
        }
        self.midi_scratch.clear();
    }

    /// Synchronizes all 16 tracks' effective mute state (combining Mute + Solo) into GrooveBoxRack.
    pub fn sync_track_mutes_to_engine(&mut self) {
        // Mute/solo changes invalidate any pending negative-microtiming lookahead
        self.sequencer.clear_early_fired(None);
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

    /// Processes a stereo audio buffer at `sample_rate` with incoming timed MIDI.
    /// When `accept_audio_input` is false (instrument mode), incoming buffer contents are ignored
    /// and zeroed before feeding the DSP so host buffer garbage or CV/clock buses never leak in.
    pub fn process_audio(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        sample_rate: f32,
        midi_in: &[TimedMidi],
        host_bpm: Option<f32>,
        accept_audio_input: bool,
    ) {
        self.process_audio_synced(
            left,
            right,
            sample_rate,
            midi_in,
            host_bpm,
            None,
            accept_audio_input,
        );
    }

    /// Processes one host block with optional DAW transport quarter-note beat phase-lock.
    ///
    /// `midi_in` events carry sample offsets inside this block. The block is rendered in
    /// sub-slices split at every incoming-event and sequencer-event offset, queueing each event
    /// into the engine right before the sample it belongs to (sample-accurate up to the engine's
    /// 32-frame native block). Sequencer MIDI for the host is appended to `daw_midi_out` with
    /// offsets; this function never clears it and performs no disk I/O or allocation in normal use.
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors the host process callback inputs"
    )]
    pub fn process_audio_synced(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        sample_rate: f32,
        midi_in: &[TimedMidi],
        host_bpm: Option<f32>,
        host_pos_beats: Option<f64>,
        accept_audio_input: bool,
    ) {
        let n = left.len().min(right.len());
        let left = &mut left[..n];
        let right = &mut right[..n];
        let sample_rate = if sample_rate.is_finite() && sample_rate >= 1.0 {
            sample_rate
        } else {
            44_100.0
        };
        self.last_sample_rate = sample_rate;

        // Capture live Track 16 / host audio input when input sampling is armed (even if Track 16 is muted!)
        if self.input_recording {
            self.capture_input_block(left, right, sample_rate);
        }
        if !accept_audio_input {
            left.fill(0.0);
            right.fill(0.0);
        }
        self.engine.set_sample_rate(sample_rate);
        if let Some(bpm) = host_bpm.filter(|b| b.is_finite() && *b > 0.0) {
            // Out-of-range host tempi are clamped (not ignored) so the clock never drifts silently
            let bpm = bpm.clamp(30.0, 300.0);
            if (bpm - self.sequencer.bpm).abs() > 0.01 {
                self.sequencer.bpm = bpm;
                self.state_rev = self.state_rev.wrapping_add(1);
            }
        }

        // Tick toast timer (the String is kept so nothing is freed on the audio thread)
        let dt = n as f32 / sample_rate;
        if let Some((_, rem)) = &mut self.toast {
            *rem = (*rem - dt).max(0.0);
        }

        // If the host stopped draining DAW MIDI out, drop the oldest events instead of growing
        if self.daw_midi_out.len() > DAW_MIDI_OUT_SOFT_LIMIT {
            let excess = self.daw_midi_out.len() - DAW_MIDI_OUT_SOFT_LIMIT;
            self.daw_midi_out.drain(..excess);
        }

        self.midi_scratch.clear();
        let max_offset = n.saturating_sub(1) as u32;
        for ev in midi_in {
            self.handle_incoming_midi(TimedMidi::new(ev.offset.min(max_offset), ev.bytes));
        }

        let erase_track = if self.func5_held
            && self.screen == Screen::Sound
            && !self.shift_held
            && !self.hyper_held
        {
            Some(self.active_track)
        } else {
            None
        };
        let erase_all =
            self.func5_held && self.screen == Screen::Sound && (self.shift_held || self.hyper_held);

        self.sequencer.advance_with_host_and_daw_out(
            n,
            sample_rate,
            &self.defs,
            erase_track,
            erase_all,
            host_pos_beats,
            &mut self.midi_scratch,
            &mut self.daw_midi_out,
        );
        sort_timed_midi(&mut self.midi_scratch);

        // Render sub-slices split at event offsets, queueing each event just before its sample
        let bpm = self.sequencer.bpm;
        let quantum = self.sequencer.time_sig_top;
        let mut pos = 0usize;
        let mut i = 0usize;
        loop {
            while i < self.midi_scratch.len() && (self.midi_scratch[i].offset as usize) <= pos {
                let ev = self.midi_scratch[i];
                self.engine.queue_midi(ev.as_bytes());
                i += 1;
            }
            if pos >= n {
                break;
            }
            let next = self
                .midi_scratch
                .get(i)
                .map_or(n, |ev| (ev.offset as usize).clamp(pos + 1, n));
            self.engine.process_stereo(
                &mut left[pos..next],
                &mut right[pos..next],
                &[0.0; 4],
                &[0; 2],
                bpm,
                quantum,
            );
            pos = next;
        }
        while i < self.midi_scratch.len() {
            let ev = self.midi_scratch[i];
            self.engine.queue_midi(ev.as_bytes());
            i += 1;
        }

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

    /// Appends input audio to the record buffer without ever growing it; when the 4 s limit (or
    /// the reserved capacity) is reached, recording stops and the buffer is stashed for
    /// [`Tbd16Runtime::take_pending_recording`]. No I/O, no allocation.
    fn capture_input_block(&mut self, left: &[f32], right: &[f32], sample_rate: f32) {
        self.input_record_sr = sample_rate;
        let max_frames =
            ((sample_rate.max(8000.0) * 4.0) as usize).min(self.input_record_buf.capacity());
        for (&l, &r) in left.iter().zip(right.iter()) {
            if self.input_record_buf.len() >= max_frames {
                break;
            }
            self.input_record_buf.push(0.5 * (l + r));
        }
        if self.input_record_buf.len() >= max_frames {
            self.input_recording = false;
            if self.pending_recording.is_none() {
                self.pending_recording = Some(RecordedInput {
                    samples: std::mem::take(&mut self.input_record_buf),
                    sample_rate,
                    track: self.input_record_track,
                });
            }
        }
    }

    /// Handles one incoming host MIDI event: forwards it to the engine at its offset, updates
    /// held arp notes / live recording, and translates mapped CCs to machine parameter CCs.
    fn handle_incoming_midi(&mut self, ev: TimedMidi) {
        if ev.msg_len() == 0 {
            return;
        }
        let kind = ev.bytes[0] & 0xF0;
        let ch = ev.bytes[0] & 0x0F;
        match kind {
            0xB0 => {
                self.handle_incoming_cc(ev, ch, ev.bytes[1] & 0x7F, ev.bytes[2] & 0x7F);
                return;
            }
            0xC0 => {
                // The engine mis-parses Program Change, so it never gets it.
                if ch == self.midi_control_channel {
                    let pat = ev.bytes[1] as usize;
                    if pat < NUM_PATTERNS {
                        for tr in &mut self.sequencer.tracks {
                            tr.active_pattern = pat;
                            tr.early_fired_step = None;
                        }
                        self.state_rev = self.state_rev.wrapping_add(1);
                    }
                }
                return;
            }
            _ => {}
        }
        push_scratch(&mut self.midi_scratch, ev);
        if kind == 0x90 || kind == 0x80 {
            let note = ev.bytes[1] & 0x7F;
            let vel = ev.bytes[2] & 0x7F;
            let is_on = kind == 0x90 && vel > 0;
            let Some(tr) = self.sequencer.tracks.get_mut(self.active_track) else {
                return;
            };
            if tr.mode == crate::sequencer::TrackPlayMode::Arp && !tr.is_drum {
                if is_on {
                    if !tr.held_arp_notes.contains(&note)
                        && tr.held_arp_notes.len() < tr.held_arp_notes.capacity()
                    {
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
                    if let Some(st) = pat.steps.get_mut(cur) {
                        st.active = true;
                        if !is_drum {
                            st.note = note;
                        }
                        st.velocity = vel.max(1);
                        self.state_rev = self.state_rev.wrapping_add(1);
                    }
                }
            }
        }
    }

    /// One controller message: NRPN assembly, then the extended, learned and hardware maps.
    /// A controller no map claims goes to the engine unchanged.
    fn handle_incoming_cc(&mut self, ev: TimedMidi, ch: u8, cc: u8, value: u8) {
        let control = ch == self.midi_control_channel;
        match self.nrpn.feed(ch, cc, value) {
            CcInput::Consumed => {}
            CcInput::Nrpn { number, value, .. } => {
                let target = if control {
                    Target::from_nrpn(number)
                } else if number < 128 {
                    // Hardware 14-bit form: NRPN 0/cc on the track's channel.
                    self.hardware_target(ch, number as u8)
                } else {
                    None
                };
                if let Some(t) = target {
                    if let Some((lo, hi)) = self.target_range(t) {
                        self.apply_midi_target(t, scale14(value, lo, hi));
                    }
                }
            }
            CcInput::Plain { cc, value, .. } => {
                let mut handled = false;
                // MIDI learn: with the CC map overlay open, the controller that moves is assigned.
                if let Overlay::MidiCcMap { param_idx, .. } = self.overlay {
                    if !(control && SeqCc::from_cc(cc).is_some()) {
                        let tr = &mut self.sequencer.tracks[self.active_track];
                        if tr.midi_cc_map.get(&param_idx) != Some(&cc) {
                            tr.midi_cc_map.insert(param_idx, cc);
                            self.state_rev = self.state_rev.wrapping_add(1);
                        }
                    }
                }
                if control {
                    if let Some(seq) = SeqCc::from_cc(cc) {
                        self.apply_seq_cc(seq, value);
                        handled = true;
                    }
                }
                handled |= self.apply_learned_cc(cc, value);
                if !control && !handled {
                    if let Some(t) = self.hardware_target(ch, cc) {
                        if let Some((lo, hi)) = self.target_range(t) {
                            self.apply_midi_target(t, scale7(value, lo, hi));
                            handled = true;
                        }
                    }
                }
                if !handled && !control {
                    push_scratch(&mut self.midi_scratch, ev);
                }
            }
        }
    }

    /// Learned CCs (any channel), per track. Returns whether any mapping matched.
    fn apply_learned_cc(&mut self, cc: u8, value: u8) -> bool {
        let mut hits = [(0u8, 0u8); 8];
        let mut n = 0;
        for (ti, tr) in self.sequencer.tracks.iter().enumerate() {
            for (&pidx, &mapped) in &tr.midi_cc_map {
                if mapped == cc && n < hits.len() {
                    hits[n] = (ti as u8, pidx.min(255) as u8);
                    n += 1;
                }
            }
        }
        for &(track, param) in &hits[..n] {
            let t = Target::Machine { track, param };
            if let Some((lo, hi)) = self.target_range(t) {
                self.apply_midi_target(t, scale7(value, lo, hi));
            }
        }
        n > 0
    }

    /// The hardware-map target of controller `cc` on channel `ch`: a machine parameter of a
    /// track on that channel, or a global parameter of the FX tracks.
    fn hardware_target(&self, ch: u8, cc: u8) -> Option<Target> {
        for (ti, tr) in self.sequencer.tracks.iter().enumerate() {
            if tr.midi_channel & 0x0F != ch || cc < tr.base_cc {
                continue;
            }
            let Some(mdef) = self.defs.machine_by_id(tr.active_machine_id()) else {
                continue;
            };
            if let Some(pidx) = mdef
                .parameters
                .iter()
                .position(|p| param_cc(tr.base_cc, p.ctrl) == cc)
            {
                return Some(Target::Machine {
                    track: ti as u8,
                    param: pidx as u8,
                });
            }
        }
        for td in self.defs.tracks.iter().filter(|t| t.track_type == "fx") {
            if td.midichannel & 0x0F != ch || cc < td.basecc {
                continue;
            }
            for mid in &td.machines {
                let Some(mdef) = self.defs.machine_by_id(mid) else {
                    continue;
                };
                for p in &mdef.parameters {
                    if param_cc(td.basecc, p.ctrl) == cc {
                        return GlobalParam::from_hardware_fx(mid, &p.id).map(Target::Global);
                    }
                }
            }
        }
        None
    }

    /// The value range of `target`, or `None` if it names nothing (e.g. a machine parameter
    /// the track's current machine does not have).
    pub fn target_range(&self, target: Target) -> Option<(i32, i32)> {
        match target {
            Target::Machine { track, param } => {
                let tr = self.sequencer.tracks.get(track as usize)?;
                let mdef = self.defs.machine_by_id(tr.active_machine_id())?;
                let pdef = mdef.parameters.get(param as usize)?;
                Some((0, pdef.max_value()))
            }
            Target::Mix { track, param } => ((track as usize) < NUM_TRACKS).then(|| param.range()),
            Target::Global(g) => Some(g.range()),
            Target::Seq(p) => Some(p.range()),
        }
    }

    /// Sets `target` to `value` (clamped to its range): the panel state first, then the engine.
    pub fn apply_midi_target(&mut self, target: Target, value: i32) {
        let Some((lo, hi)) = self.target_range(target) else {
            return;
        };
        let v = value.clamp(lo, hi);
        match target {
            Target::Machine { track, param } => {
                let (ti, pidx) = (track as usize, param as usize);
                let tr = &mut self.sequencer.tracks[ti];
                if tr.param_values.len() <= pidx {
                    // Grows to at most the machine's parameter count, once.
                    tr.param_values.resize(pidx + 1, 0);
                }
                tr.param_values[pidx] = v;
                self.send_machine_param(ti, pidx);
            }
            Target::Mix { track, param } => {
                let ti = track as usize;
                let tr = &mut self.sequencer.tracks[ti];
                match param {
                    MixParam::Level => tr.level = v,
                    MixParam::Pan => tr.pan = v,
                    MixParam::Send1 => tr.send_fx1 = v,
                    MixParam::Send2 => tr.send_fx2 = v,
                    MixParam::Mute => tr.muted = v != 0,
                    MixParam::Solo => tr.soloed = v != 0,
                }
                match param.engine_id(ti) {
                    Some(id) => {
                        let _ = self.engine.set_param(id, v);
                    }
                    None => self.sync_track_mutes_to_engine(),
                }
            }
            Target::Global(g) => {
                let v = g.set(&mut self.global_fx, v);
                let _ = self.engine.set_param(g.engine_id(), v);
            }
            Target::Seq(SeqParam::Tempo) => {
                if !self.following_host {
                    self.sequencer.bpm = v as f32;
                }
            }
            Target::Seq(SeqParam::Swing) => self.sequencer.shuffle = v as f32,
        }
        self.state_rev = self.state_rev.wrapping_add(1);
    }

    fn apply_seq_cc(&mut self, seq: SeqCc, value: u8) {
        let on = value >= 64;
        match seq {
            SeqCc::Mute(t) => self.apply_midi_target(
                Target::Mix {
                    track: t,
                    param: MixParam::Mute,
                },
                on as i32,
            ),
            SeqCc::Solo(t) => self.apply_midi_target(
                Target::Mix {
                    track: t,
                    param: MixParam::Solo,
                },
                on as i32,
            ),
            SeqCc::Transport => {
                if self.following_host || on == self.sequencer.playing {
                    return;
                }
                self.sequencer.playing = on;
                if on {
                    self.sequencer.reset_playhead();
                } else {
                    self.stop_all_notes();
                }
                self.state_rev = self.state_rev.wrapping_add(1);
            }
            SeqCc::Record => {
                self.record_mode = match value {
                    0..=42 => RecordMode::Off,
                    43..=84 => RecordMode::Live,
                    _ => RecordMode::Step,
                };
                self.state_rev = self.state_rev.wrapping_add(1);
            }
            SeqCc::SelectTrack => {
                if (value as usize) < NUM_TRACKS {
                    self.active_track = value as usize;
                    self.state_rev = self.state_rev.wrapping_add(1);
                }
            }
        }
    }

    /// Sends machine parameter `pidx` of track `ti` to the engine at its full resolution:
    /// 14-bit for 12-bit ("nrpm") parameters, a plain CC otherwise.
    fn send_machine_param(&mut self, ti: usize, pidx: usize) {
        queue_machine_param(
            &mut self.engine,
            &self.defs,
            &self.sequencer.tracks[ti],
            pidx,
        );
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
                    self.sequencer.clear_early_fired(None);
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
                        Screen::GlobalSound
                        | Screen::Mixer
                        | Screen::Tempo
                        | Screen::Fx1
                        | Screen::Fx2
                        | Screen::Master => {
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
                        self.stop_input_sampling();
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
                    if let Some(step_idx) = self.step_off_on_release.take() {
                        let pat =
                            self.sequencer.tracks[self.active_track].active_pattern_data_mut();
                        if let Some(st) = pat.steps.get_mut(step_idx) {
                            st.active = false;
                        }
                    }
                }
                if let Overlay::StepEditor(es) = self.overlay {
                    if es == self.step_page * 16 + s {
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
                    self.stop_input_sampling();
                } else {
                    self.start_input_sampling();
                }
                self.screen = Screen::Sound;
                UiAction::None
            }
            5 => {
                self.request_io(IoRequest::SaveTrackPreset);
                self.screen = Screen::Sound;
                UiAction::None
            }
            6 => {
                self.request_io(IoRequest::SaveTrackKit);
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
                let next_kit = if self.firmware.sample_rom_name.contains("A4 Dub") {
                    0
                } else {
                    1
                };
                if self.engine.set_active_sample_kit(next_kit).is_ok() {
                    let label = if next_kit == 0 {
                        "Kit: Default"
                    } else {
                        "Kit: A4 Dub"
                    };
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
        if let Some(pos) = tr
            .available_machines
            .iter()
            .position(|m| m == &preset.machine_id)
        {
            if pos != tr.machine_idx {
                tr.clear_param_locks_and_automation();
            }
            tr.machine_idx = pos;
        }
        tr.param_values = preset.param_values.clone();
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
                    tr.param_values[0] = bank.min(127) as i32;
                }
            }
            if let Some(slice) = preset.sample_slice {
                if tr.param_values.len() >= 2 {
                    tr.param_values[1] = slice.min(127) as i32;
                }
            }
            if tr.param_values.len() > 10 && tr.param_values[10] == 64 {
                tr.param_values[10] = 96;
            }
            if tr.param_values.len() > 11 && tr.param_values[11] == 0 {
                tr.param_values[11] = 64;
            }
        }
        let n_values = tr.param_values.len();
        let n_params = self
            .defs
            .machine_by_id(&preset.machine_id)
            .map_or(0, |m| m.parameters.len());
        for pidx in 0..n_params.min(n_values) {
            self.send_machine_param(track_idx, pidx);
        }
        if preset.machine_id == "ro" {
            let ch_prefix = format!("ch{}_smp", track_idx + 1);
            if let Some(bank) = preset.sample_bank {
                let _ = self
                    .engine
                    .set_param(&format!("{ch_prefix}_bank"), sample_index_param(bank));
            }
            if let Some(slice) = preset.sample_slice {
                let _ = self
                    .engine
                    .set_param(&format!("{ch_prefix}_slice"), sample_index_param(slice));
            }
            let _ = self.engine.set_param(&format!("{ch_prefix}_speed"), 3072);
            let _ = self.engine.set_param(&format!("{ch_prefix}_pitch"), 2048);
        }
    }

    pub fn apply_selected_sound_preset(&mut self, audition: bool) {
        let machines = self.sequencer.tracks[self.active_track]
            .available_machines
            .clone();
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
        let Some(kit) = self
            .sd_library
            .track_kits
            .get(self.track_kit_cursor)
            .cloned()
        else {
            return;
        };
        if self
            .engine
            .set_active_sample_kit(kit.sample_kit_index)
            .is_ok()
        {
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
                        preset.param_values[0] = b.min(127) as i32;
                    }
                }
                if let Some(s) = spec.sample_slice {
                    preset.sample_slice = Some(s);
                    if preset.machine_id == "ro" && preset.param_values.len() >= 2 {
                        preset.param_values[1] = s.min(127) as i32;
                    }
                }
                self.apply_preset_to_track(spec.index, &preset);
            } else if let Some(ref mid) = spec.machine_id {
                let vm = self.sd_library.volmult_for_machine(mid);
                let _ = self.engine.set_track_machine(spec.index as u8, mid, vm);
                let tr = &mut self.sequencer.tracks[spec.index];
                if let Some(pos) = tr.available_machines.iter().position(|m| m == mid) {
                    if pos != tr.machine_idx {
                        tr.clear_param_locks_and_automation();
                    }
                    tr.machine_idx = pos;
                }
            }
        }
        self.active_kit_name = kit.name.clone();
        self.show_toast(format!("KIT: {}", kit.name.to_uppercase()));
        self.audition_active_track();
    }

    /// Requests loading the selected SD-card sample onto the active track. The WAV decode and
    /// cache write happen outside the lock: the request is queued for
    /// [`Tbd16Runtime::take_io_requests`].
    pub fn apply_selected_sd_sample(&mut self) {
        let Some(sample) = self.sd_library.samples.get(self.sd_sample_cursor) else {
            return;
        };
        let path = sample.path.clone();
        self.request_io(IoRequest::Load(path));
        self.show_toast("LOADING SAMPLE...");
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
        if matches!(
            self.overlay,
            Overlay::ParamEditor { .. } | Overlay::MidiCcMap { .. }
        ) {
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
            self.show_toast(format!(
                "STEPS {}-{}",
                self.step_page * 16 + 1,
                self.step_page * 16 + 16
            ));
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
                    .presets_for_machines(
                        &self.sequencer.tracks[self.active_track].available_machines,
                    )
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
                    let delta = if dy != 0 {
                        dy
                    } else if dx != 0 {
                        dx * 12
                    } else {
                        0
                    };
                    if delta != 0 {
                        self.sd_sample_cursor =
                            (self.sd_sample_cursor as i32 + delta).rem_euclid(n as i32) as usize;
                    }
                }
            }
            Screen::CtagPluginBrowser => {
                if dy != 0 && !self.ctag_plugins.is_empty() {
                    let n = self.ctag_plugins.len() as i32;
                    self.ctag_plugin_cursor =
                        (self.ctag_plugin_cursor as i32 + dy).rem_euclid(n) as usize;
                }
            }
            Screen::CtagPluginControl => {
                if dy != 0 {
                    let pages = self.ctag_active_params.len().max(1).div_ceil(4);
                    self.ctag_param_page =
                        (self.ctag_param_page as i32 + dy).rem_euclid(pages as i32) as usize;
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
                    self.mixer_param_row =
                        (self.mixer_param_row as i32 + dy).rem_euclid(5) as usize;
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
                    let pages = count.max(1).div_ceil(4);
                    self.param_page =
                        (self.param_page as i32 + dy).rem_euclid(pages as i32) as usize;
                } else if dy != 0 && self.screen == Screen::TrackParams {
                    self.track_params_page =
                        (self.track_params_page as i32 + dy).rem_euclid(2) as usize;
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
                if pat.steps[step_idx].active {
                    // Removed on release, so the step can be held to lock parameters on it
                    self.step_off_on_release = Some(step_idx);
                } else {
                    pat.steps[step_idx].active = true;
                    let note = if is_drum {
                        drum_note
                    } else {
                        pat.steps[step_idx].note
                    };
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
                    self.engine
                        .queue_midi(&[0x90 | (dt.midi_channel & 0x0F), dt.drum_note, 118]);
                    dt.trigger_flash = 1.0;
                    if self.record_mode == RecordMode::Live && self.sequencer.playing {
                        let cur = dt.current_step;
                        dt.active_pattern_data_mut().steps[cur].active = true;
                    }
                } else {
                    self.active_track = s;
                    self.param_page = 0;
                    let dt = &mut self.sequencer.tracks[s];
                    self.engine
                        .queue_midi(&[0x90 | (dt.midi_channel & 0x0F), dt.drum_note, 110]);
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
                self.engine
                    .queue_midi(&[0x90 | (tr.midi_channel & 0x0F), note, 112]);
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
        // Bound the delta so acceleration (`delta * |delta|`) can never overflow
        let raw_delta = raw_delta.clamp(-64, 64);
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
                                let d = if self.hyper_held {
                                    raw_delta.signum()
                                } else {
                                    step * 2
                                };
                                st.velocity = (st.velocity as i32 + d).clamp(1, 127) as u8;
                            }
                            2 => {
                                st.gate_steps =
                                    (st.gate_steps as i32 + raw_delta.signum()).clamp(1, 16) as u8;
                            }
                            3 => {
                                let d = if self.hyper_held {
                                    raw_delta.signum()
                                } else {
                                    raw_delta.signum() * 5
                                };
                                st.probability = (st.probability as i32 + d).clamp(0, 100) as u8;
                            }
                            _ => {}
                        }
                    } else {
                        match col {
                            0 => {
                                st.ratchets =
                                    (st.ratchets as i32 + raw_delta.signum()).clamp(1, 8) as u8;
                            }
                            1 => {
                                let d = if self.hyper_held {
                                    raw_delta.signum()
                                } else {
                                    raw_delta.signum() * 5
                                };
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
                let entry = tr.param_auto.entry(param_idx).or_default();
                match col {
                    0 => {
                        entry.mode = if raw_delta > 0 {
                            entry.mode.next()
                        } else {
                            entry.mode.prev()
                        };
                    }
                    1 => {
                        let d = if self.hyper_held {
                            raw_delta.signum()
                        } else {
                            step * 2
                        };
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
                let cur: i32 = tr
                    .midi_cc_map
                    .get(&param_idx)
                    .map(|&c| c as i32)
                    .unwrap_or(-1);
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
                    .presets_for_machines(
                        &self.sequencer.tracks[self.active_track].available_machines,
                    )
                    .len();
                if n > 0 {
                    self.sound_preset_cursor = (self.sound_preset_cursor as i32
                        + raw_delta.signum())
                    .rem_euclid(n as i32) as usize;
                    self.apply_selected_sound_preset(true);
                }
            }
            Screen::TrackKitBrowser => {
                let n = self.sd_library.track_kits.len();
                if n > 0 {
                    self.track_kit_cursor = (self.track_kit_cursor as i32 + raw_delta.signum())
                        .rem_euclid(n as i32) as usize;
                }
            }
            Screen::SdSampleBrowser => {
                let n = self.sd_library.samples.len();
                if n > 0 {
                    let jump = if col >= 2 {
                        raw_delta.signum() * 8
                    } else {
                        raw_delta.signum()
                    };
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
                            if max_v > 127 {
                                raw_delta * 32
                            } else {
                                raw_delta
                            }
                        } else if max_v > 127 {
                            step * 48
                        } else if max_v <= 16 {
                            raw_delta.signum()
                        } else {
                            step * 2
                        };

                        if let Some(hs) = self.held_step {
                            // Parameter Lock! The held step keeps playing
                            let step_idx = self.step_page * 16 + hs;
                            self.step_off_on_release = None;
                            let tr = &mut self.sequencer.tracks[self.active_track];
                            let base_val = tr.param_values.get(pidx).copied().unwrap_or(pdef.def);
                            let pat = tr.active_pattern_data_mut();
                            if step_idx < pat.steps.len() {
                                let cur =
                                    *pat.steps[step_idx].plocks.get(&pidx).unwrap_or(&base_val);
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
                            self.send_machine_param(self.active_track, pidx);
                        }
                    }
                }
            }
            Screen::TrackMixer => {
                let tr = &mut self.sequencer.tracks[self.active_track];
                let delta = if self.hyper_held {
                    raw_delta.signum() * 32
                } else {
                    step * 64
                };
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
                        let _ = self
                            .engine
                            .set_param(&format!("{ch_prefix}_fx1"), tr.send_fx1);
                    }
                    3 => {
                        tr.send_fx2 = (tr.send_fx2 + delta).clamp(0, 4095);
                        let _ = self
                            .engine
                            .set_param(&format!("{ch_prefix}_fx2"), tr.send_fx2);
                    }
                    _ => {}
                }
            }
            Screen::TrackParams => {
                let tr = &mut self.sequencer.tracks[self.active_track];
                if self.track_params_page == 0 {
                    match col {
                        0 => {
                            tr.mode = if raw_delta > 0 {
                                tr.mode.next()
                            } else {
                                tr.mode.prev()
                            };
                            if tr.mode == crate::sequencer::TrackPlayMode::Eucl {
                                tr.apply_euclidean();
                            }
                        }
                        1 => {
                            let pat = tr.active_pattern_data_mut();
                            pat.length =
                                (pat.length as i32 + raw_delta.signum()).clamp(1, 64) as usize;
                            tr.early_fired_step = None;
                        }
                        2 => {
                            tr.speed = if raw_delta > 0 {
                                tr.speed.next()
                            } else {
                                tr.speed.prev()
                            };
                        }
                        3 => {
                            tr.active_pattern = (tr.active_pattern as i32 + raw_delta.signum())
                                .rem_euclid(NUM_PATTERNS as i32)
                                as usize;
                            tr.early_fired_step = None;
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
                                tr.arp.steps =
                                    (tr.arp.steps as i32 + raw_delta.signum()).clamp(1, 8) as u8;
                            }
                            2 => {
                                tr.arp.interval = (tr.arp.interval as i32 + raw_delta.signum())
                                    .clamp(-12, 12)
                                    as i8;
                            }
                            3 => {
                                tr.arp.octaves =
                                    (tr.arp.octaves as i32 + raw_delta.signum()).clamp(1, 4) as u8;
                            }
                            _ => {}
                        },
                        crate::sequencer::TrackPlayMode::Eucl => match col {
                            0 => {
                                tr.eucl_k = (tr.eucl_k as i32 + raw_delta.signum())
                                    .clamp(0, tr.eucl_n as i32)
                                    as usize;
                                tr.apply_euclidean();
                            }
                            1 => {
                                tr.eucl_n =
                                    (tr.eucl_n as i32 + raw_delta.signum()).clamp(1, 64) as usize;
                                tr.eucl_k = tr.eucl_k.min(tr.eucl_n);
                                tr.apply_euclidean();
                            }
                            2 => {
                                let n = tr.eucl_n.max(1) as i32;
                                tr.eucl_rot = (tr.eucl_rot as i32 + raw_delta.signum())
                                    .rem_euclid(n)
                                    as usize;
                                tr.apply_euclidean();
                            }
                            3 => {
                                tr.speed = if raw_delta > 0 {
                                    tr.speed.next()
                                } else {
                                    tr.speed.prev()
                                };
                            }
                            _ => {}
                        },
                        crate::sequencer::TrackPlayMode::Normal => {}
                    }
                }
            }
            Screen::GlobalSound => {
                let d = if self.hyper_held {
                    raw_delta.signum() * 32
                } else {
                    step * 64
                };
                match col {
                    0 => {
                        self.global_fx.input_level =
                            (self.global_fx.input_level + d).clamp(0, 4095);
                        let _ = self
                            .engine
                            .set_param("ch16_lev", self.global_fx.input_level);
                    }
                    1 => {
                        self.global_fx.delay_level =
                            (self.global_fx.delay_level + d).clamp(0, 4095);
                        let _ = self
                            .engine
                            .set_param("fx1_amount", self.global_fx.delay_level);
                    }
                    2 => {
                        self.global_fx.reverb_level =
                            (self.global_fx.reverb_level + d).clamp(0, 4095);
                        let _ = self
                            .engine
                            .set_param("fx2_amount", self.global_fx.reverb_level);
                    }
                    3 => {
                        self.global_fx.master_level =
                            (self.global_fx.master_level + d).clamp(0, 4095);
                        let _ = self
                            .engine
                            .set_param("sum_lev", self.global_fx.master_level);
                    }
                    _ => {}
                }
            }
            Screen::Mixer => {
                let track_idx = self.mixer_group_page * 4 + col;
                if track_idx < NUM_TRACKS {
                    let d = if self.hyper_held {
                        raw_delta.signum() * 32
                    } else {
                        step * 64
                    };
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
                            let _ = self
                                .engine
                                .set_param(&format!("{ch_prefix}_fx1"), tr.send_fx1);
                        }
                        3 => {
                            tr.send_fx2 = (tr.send_fx2 + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param(&format!("{ch_prefix}_fx2"), tr.send_fx2);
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
                                    let cc = param_cc(tr.base_cc, pdef.ctrl);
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
                    let delta_bpm = if self.hyper_held {
                        raw_delta as f32 * 0.1
                    } else {
                        raw_delta as f32
                    };
                    self.sequencer.bpm = (self.sequencer.bpm + delta_bpm).clamp(30.0, 300.0);
                }
                1 => {
                    self.sequencer.shuffle =
                        (self.sequencer.shuffle + raw_delta as f32).clamp(0.0, 100.0);
                }
                2 => {
                    self.sequencer.time_sig_top = (self.sequencer.time_sig_top as i32
                        + raw_delta.signum())
                    .clamp(1, 16) as u8;
                }
                3 => {
                    self.sequencer.time_sig_bottom = (self.sequencer.time_sig_bottom as i32
                        + raw_delta.signum())
                    .clamp(1, 16) as u8;
                }
                _ => {}
            },
            Screen::Fx1 => {
                let d = if self.hyper_held {
                    raw_delta.signum() * 32
                } else {
                    step * 64
                };
                match self.fx1_page {
                    0 => match col {
                        0 => {
                            self.global_fx.fx1_time = (self.global_fx.fx1_time + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param("fx1_time_ms", self.global_fx.fx1_time);
                        }
                        1 => {
                            self.global_fx.fx1_feedback =
                                (self.global_fx.fx1_feedback + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param("fx1_feedback", self.global_fx.fx1_feedback);
                        }
                        2 => {
                            self.global_fx.fx1_width =
                                (self.global_fx.fx1_width + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param("fx1_st_width", self.global_fx.fx1_width);
                        }
                        3 => {
                            self.global_fx.delay_level =
                                (self.global_fx.delay_level + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param("fx1_amount", self.global_fx.delay_level);
                        }
                        _ => {}
                    },
                    1 => match col {
                        0 => {
                            self.global_fx.fx1_sync = raw_delta > 0;
                            let _ = self
                                .engine
                                .set_param("fx1_sync", i32::from(self.global_fx.fx1_sync));
                        }
                        1 => {
                            self.global_fx.fx1_freeze = raw_delta > 0;
                            let _ = self
                                .engine
                                .set_param("fx1_freeze", i32::from(self.global_fx.fx1_freeze));
                        }
                        2 => {
                            self.global_fx.fx1_tape_digital = raw_delta > 0;
                            let _ = self.engine.set_param(
                                "fx1_tape_digital",
                                i32::from(self.global_fx.fx1_tape_digital),
                            );
                        }
                        3 => {
                            self.global_fx.fx1_fx_send =
                                (self.global_fx.fx1_fx_send + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param("fx1_fx_send", self.global_fx.fx1_fx_send);
                        }
                        _ => {}
                    },
                    _ => match col {
                        0 => {
                            self.global_fx.fx1_base = (self.global_fx.fx1_base + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx1_base", self.global_fx.fx1_base);
                        }
                        1 => {
                            self.global_fx.fx1_filter_width =
                                (self.global_fx.fx1_filter_width + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param("fx1_width", self.global_fx.fx1_filter_width);
                        }
                        2 => {
                            self.global_fx.fx1_input_hp =
                                (self.global_fx.fx1_input_hp + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param("fx1_input_hp", self.global_fx.fx1_input_hp);
                        }
                        3 => {
                            self.global_fx.delay_level =
                                (self.global_fx.delay_level + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param("fx1_amount", self.global_fx.delay_level);
                        }
                        _ => {}
                    },
                }
            }
            Screen::Fx2 => {
                let d = if self.hyper_held {
                    raw_delta.signum() * 32
                } else {
                    step * 64
                };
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
                            self.global_fx.fx2_diffuse =
                                (self.global_fx.fx2_diffuse + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param("fx2_diffuse", self.global_fx.fx2_diffuse);
                        }
                        3 => {
                            self.global_fx.reverb_level =
                                (self.global_fx.reverb_level + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param("fx2_amount", self.global_fx.reverb_level);
                        }
                        _ => {}
                    },
                    _ => match col {
                        0 => {
                            self.global_fx.fx2_input_gain =
                                (self.global_fx.fx2_input_gain + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param("fx2_input_gain", self.global_fx.fx2_input_gain);
                        }
                        1 => {
                            self.global_fx.fx2_predelay =
                                (self.global_fx.fx2_predelay + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param("fx2_predelay", self.global_fx.fx2_predelay);
                        }
                        2 => {
                            self.global_fx.fx2_hp = (self.global_fx.fx2_hp + d).clamp(0, 4095);
                            let _ = self.engine.set_param("fx2_hp", self.global_fx.fx2_hp);
                        }
                        3 => {
                            self.global_fx.reverb_level =
                                (self.global_fx.reverb_level + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param("fx2_amount", self.global_fx.reverb_level);
                        }
                        _ => {}
                    },
                }
            }
            Screen::Master => {
                let d = if self.hyper_held {
                    raw_delta.signum() * 32
                } else {
                    step * 64
                };
                match self.master_page {
                    0 => match col {
                        0 => {
                            self.global_fx.master_level =
                                (self.global_fx.master_level + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param("sum_lev", self.global_fx.master_level);
                        }
                        1 => {
                            self.global_fx.master_drive =
                                (self.global_fx.master_drive + d).clamp(0, 4095);
                            let _ = self
                                .engine
                                .set_param("sum_drive", self.global_fx.master_drive);
                        }
                        2 => {
                            self.global_fx.comp_mix = (self.global_fx.comp_mix + d).clamp(0, 4095);
                            let _ = self.engine.set_param("c_mix", self.global_fx.comp_mix);
                        }
                        3 => {
                            self.global_fx.comp_thresh =
                                (self.global_fx.comp_thresh + d).clamp(0, 4095);
                            let _ = self.engine.set_param("c_thres", self.global_fx.comp_thresh);
                        }
                        _ => {}
                    },
                    _ => match col {
                        0 => {
                            self.global_fx.comp_ratio =
                                (self.global_fx.comp_ratio + d).clamp(0, 4095);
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
                            self.global_fx.comp_gain =
                                (self.global_fx.comp_gain + d).clamp(0, 4095);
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
                        let cc = param_cc(tr.base_cc, pdef.ctrl);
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
                        if spec.current == spec.min {
                            spec.max
                        } else {
                            spec.min
                        }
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
                    self.sequencer.clear_early_fired(Some(self.active_track));
                    self.show_toast(format!("T{} -> P{}", self.active_track + 1, pat + 1));
                }
                UiAction::None
            }
            Screen::Sound => {
                // Close or interact with Parameter Editor / MIDI CC Map overlay
                match self.overlay {
                    Overlay::ParamEditor {
                        param_idx,
                        col: open_col,
                    } => {
                        if col == open_col {
                            self.overlay = Overlay::None;
                        } else if col == 0 {
                            let entry = self.sequencer.tracks[self.active_track]
                                .param_auto
                                .entry(param_idx)
                                .or_default();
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
                    self.step_off_on_release = None;
                    let pat = self.sequencer.tracks[self.active_track].active_pattern_data_mut();
                    if step_idx < pat.steps.len() {
                        pat.steps[step_idx].plocks.remove(&pidx);
                    }
                    self.show_toast("P-LOCK CLEARED");
                } else if self.shift_held {
                    // SHIFT + Click Knob -> open MIDI CC Map editor overlay (official TBD-16)
                    self.overlay = Overlay::MidiCcMap {
                        param_idx: pidx,
                        col,
                    };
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
                            let cc = param_cc(tr.base_cc, pdef.ctrl);
                            let cc_val = pdef.to_midi_cc7(next);
                            let ch = tr.midi_channel & 0x0F;
                            self.engine.queue_midi(&[0xB0 | ch, cc, cc_val]);
                            self.show_toast(format!(
                                "{}: {}",
                                pdef.name.to_uppercase(),
                                if next != 0 { "ON" } else { "OFF" }
                            ));
                        } else {
                            self.overlay = Overlay::ParamEditor {
                                param_idx: pidx,
                                col,
                            };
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
                        // Through the solo-aware sync, so a solo elsewhere still silences it
                        self.sync_track_mutes_to_engine();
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
                            tr.early_fired_step = None;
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
                        self.show_toast(if self.sequencer.playing {
                            "PLAY"
                        } else {
                            "STOP"
                        });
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
                            let _ = self
                                .engine
                                .set_param("fx1_sync", i32::from(self.global_fx.fx1_sync));
                            self.show_toast(if self.global_fx.fx1_sync {
                                "DLY SYNC ON"
                            } else {
                                "DLY SYNC OFF"
                            });
                        }
                        1 => {
                            self.global_fx.fx1_freeze = !self.global_fx.fx1_freeze;
                            let _ = self
                                .engine
                                .set_param("fx1_freeze", i32::from(self.global_fx.fx1_freeze));
                            self.show_toast(if self.global_fx.fx1_freeze {
                                "DLY FREEZE ON"
                            } else {
                                "DLY FREEZE OFF"
                            });
                        }
                        2 => {
                            self.global_fx.fx1_tape_digital = !self.global_fx.fx1_tape_digital;
                            let _ = self.engine.set_param(
                                "fx1_tape_digital",
                                i32::from(self.global_fx.fx1_tape_digital),
                            );
                            self.show_toast(if self.global_fx.fx1_tape_digital {
                                "DLY: DIGITAL"
                            } else {
                                "DLY: TAPE"
                            });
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
                            let _ = self
                                .engine
                                .set_param("c_lpf", i32::from(self.global_fx.comp_lpf));
                            self.show_toast(if self.global_fx.comp_lpf {
                                "SC LPF ON"
                            } else {
                                "SC LPF OFF"
                            });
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
        let ti = self.active_track;
        let n = self.sequencer.tracks[ti].available_machines.len();
        if n <= 1 {
            return;
        }
        let idx = (self.sequencer.tracks[ti].machine_idx as i32 + dir).rem_euclid(n as i32);
        self.select_track_machine(ti, idx as usize);
        let mid = self.sequencer.tracks[ti].active_machine_id().to_string();
        self.param_page = 0;
        self.show_toast(format!(
            "T{} -> {}",
            self.active_track + 1,
            mid.to_uppercase()
        ));
    }

    /// Switches track `ti` to its machine number `idx`, starting it from that machine's defaults
    /// in both the track state and the engine (the rack keeps a track's controller values across
    /// machine changes, so the new machine would otherwise play with the old one's settings).
    pub(crate) fn select_track_machine(&mut self, ti: usize, idx: usize) {
        let tr = &mut self.sequencer.tracks[ti];
        if idx >= tr.available_machines.len() {
            return;
        }
        tr.machine_idx = idx;
        // Locks/automation are parameter indices of the old machine: drop them
        tr.clear_param_locks_and_automation();
        let mid = tr.active_machine_id().to_string();
        tr.param_values = crate::sequencer::machine_default_params(&self.defs, &mid);
        let vm = self.sd_library.volmult_for_machine(&mid);
        let _ = self.engine.set_track_machine(ti as u8, &mid, vm);
        for pidx in 0..self.sequencer.tracks[ti].param_values.len() {
            self.send_machine_param(ti, pidx);
        }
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
            Screen::ProjectMenu | Screen::CtagPluginBrowser | Screen::FirmwareInfo => {
                [145, 245, 160]
            }
            _ => [118, 124, 128],
        };
        // FUNC2 LED: frosted neutral gray when off, crisp cyan-white when in Global/Mixer/Tempo/FX
        self.leds.func2_rgb = match self.screen {
            Screen::GlobalSound
            | Screen::Mixer
            | Screen::Tempo
            | Screen::Fx1
            | Screen::Fx2
            | Screen::Master => [135, 215, 255],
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
                        let has_plock =
                            step_idx < pat.length && !pat.steps[step_idx].plocks.is_empty();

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
            self.oled
                .draw_text_centered(64, 24, 16, "MASTER MUTED", true);
            self.oled
                .draw_text_centered(64, 37, 18, "CLICK K4 UNMUTE", true);
            return;
        }

        let track_flashes: Vec<f32> = self
            .sequencer
            .tracks
            .iter()
            .map(|t| t.trigger_flash)
            .collect();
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
                let pages = total_params.max(1).div_ceil(4);

                let cols: [OledParamColumn; 4] = std::array::from_fn(|c| {
                    let pidx = self.param_page * 4 + c;
                    if let Some(pdef) = mdef.and_then(|m| m.parameters.get(pidx)) {
                        let mut val = tr.param_values.get(pidx).copied().unwrap_or(pdef.def);
                        let mut locked = false;
                        if let Some(hs) = self.held_step {
                            let sidx = self.step_page * 16 + hs;
                            if let Some(&lv) =
                                pat.steps.get(sidx).and_then(|st| st.plocks.get(&pidx))
                            {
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

                self.oled.draw_four_param_columns(
                    &cols,
                    self.param_page,
                    pages,
                    self.last_touched_knob,
                );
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
                                norm: if self.sequencer.pattern_clipboard.is_some() {
                                    1.0
                                } else {
                                    0.2
                                },
                                graphic: ParamGraphic::LevelBar,
                                locked: false,
                            },
                            OledParamColumn {
                                label: "Past".into(),
                                value_text: if self.sequencer.pattern_clipboard.is_some() {
                                    "RDY".into()
                                } else {
                                    "---".into()
                                },
                                norm: if self.sequencer.pattern_clipboard.is_some() {
                                    1.0
                                } else {
                                    0.0
                                },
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
                self.oled.draw_four_param_columns(
                    &cols,
                    self.track_params_page,
                    2,
                    self.last_touched_knob,
                );
            }
            Screen::GlobalSound => {
                self.oled.draw_text(0, 0, "GLOBAL SOUND", true);
                self.oled.draw_text(
                    86,
                    0,
                    &format!("{:3}BPM", self.sequencer.bpm.round() as i32),
                    true,
                );
                self.oled.draw_hline(0, 127, 10, true);
                self.oled.draw_text(
                    0,
                    14,
                    &format!("FW: {}", self.firmware.active_plugin_id),
                    true,
                );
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
                            if t.muted {
                                "MUTE".into()
                            } else {
                                format_level_db(t.level)
                            },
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
                self.oled.draw_four_param_columns(
                    &cols,
                    self.mixer_group_page,
                    4,
                    self.last_touched_knob,
                );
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
                            value_text: format!(
                                "{}ms",
                                20 + (self.global_fx.fx1_time * 980) / 4095
                            ),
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
                            value_text: if self.global_fx.fx1_sync {
                                "ON".into()
                            } else {
                                "OFF".into()
                            },
                            norm: if self.global_fx.fx1_sync { 1.0 } else { 0.0 },
                            graphic: ParamGraphic::RingDial,
                            locked: self.global_fx.fx1_sync,
                        },
                        OledParamColumn {
                            label: "Frze".into(),
                            value_text: if self.global_fx.fx1_freeze {
                                "ON".into()
                            } else {
                                "OFF".into()
                            },
                            norm: if self.global_fx.fx1_freeze { 1.0 } else { 0.0 },
                            graphic: ParamGraphic::RingDial,
                            locked: self.global_fx.fx1_freeze,
                        },
                        OledParamColumn {
                            label: "Mode".into(),
                            value_text: if self.global_fx.fx1_tape_digital {
                                "DIG".into()
                            } else {
                                "TAPE".into()
                            },
                            norm: if self.global_fx.fx1_tape_digital {
                                1.0
                            } else {
                                0.2
                            },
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
                            value_text: format!(
                                "{}%",
                                (self.global_fx.fx1_filter_width * 100) / 4095
                            ),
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
                            value_text: format!(
                                "{}%",
                                (self.global_fx.fx2_input_gain * 100) / 4095
                            ),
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
                            value_text: format!(
                                "{}dB",
                                -80 + (self.global_fx.comp_thresh * 80) / 4095
                            ),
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
                            value_text: format!(
                                "{}ms",
                                40 + (self.global_fx.comp_rel * 1960) / 4095
                            ),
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
                self.oled.draw_four_param_columns(
                    &cols,
                    self.master_page,
                    2,
                    self.last_touched_knob,
                );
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
                    self.oled.draw_text(3, y, PROJECT_MENU_ITEMS[idx], !sel);
                }
            }
            Screen::SoundPresetBrowser => {
                let presets = self.sd_library.presets_for_machines(
                    &self.sequencer.tracks[self.active_track].available_machines,
                );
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
                    let line = format!(
                        "{}{}",
                        if act {
                            "*"
                        } else if sel {
                            ">"
                        } else {
                            " "
                        },
                        short
                    );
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
                let pages = self.ctag_active_params.len().max(1).div_ceil(4);
                let patch_info = self
                    .sd_library
                    .plugin_patches
                    .get(&self.firmware.active_plugin_id)
                    .and_then(|v| {
                        v.get(self.ctag_patch_idx)
                            .map(|p| (self.ctag_patch_idx + 1, v.len(), p.name.as_str()))
                    });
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
                self.oled.draw_four_param_columns(
                    &cols,
                    self.ctag_param_page,
                    pages,
                    self.last_touched_knob,
                );
            }
            Screen::FirmwareInfo => {
                self.oled.draw_text(0, 0, "FIRMWARE INFO", true);
                self.oled.draw_hline(0, 127, 9, true);
                self.oled
                    .draw_text(0, 13, &format!("FW: {}", self.firmware.name), true);
                self.oled
                    .draw_text(0, 23, &format!("VER: {}", self.firmware.version), true);
                self.oled.draw_text(
                    0,
                    33,
                    &format!("DSP: {}", self.firmware.active_plugin_id),
                    true,
                );
                self.oled.draw_text(
                    0,
                    43,
                    &format!("ROM: {}", self.firmware.sample_rom_name),
                    true,
                );
                self.oled.draw_text(0, 54, &self.firmware.notes, true);
            }
        }

        // Overlays
        match self.overlay {
            Overlay::TrackSelect => {
                self.oled.fill_rect(4, 12, 120, 42, false);
                self.oled.stroke_rect(4, 12, 120, 42, true);
                self.oled
                    .draw_text_centered(64, 16, 18, "SELECT TRACK 1-16", true);
                self.oled.draw_text_centered(
                    64,
                    28,
                    18,
                    &format!(
                        "T{:02} {}{}",
                        self.active_track + 1,
                        tr.name,
                        if tr.soloed {
                            " [S]"
                        } else if tr.muted {
                            " [M]"
                        } else {
                            ""
                        }
                    ),
                    true,
                );
                self.oled
                    .draw_text_centered(64, 41, 18, "SHF:MUTE HYP:SOLO", true);
            }
            Overlay::StepEditor(step_idx) => {
                let st = pat.steps.get(step_idx).cloned().unwrap_or_default();
                self.oled.fill_rect(0, 10, 128, 54, false);
                self.oled.draw_hline(0, 127, 10, true);
                self.oled.draw_text(
                    2,
                    12,
                    &format!(
                        "STEP {:02}  PG {}/2",
                        step_idx + 1,
                        self.step_editor_page + 1
                    ),
                    true,
                );
                let cols = if self.step_editor_page == 0 {
                    let names = [
                        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
                    ];
                    let note_txt = format!(
                        "{}{}",
                        names[(st.note % 12) as usize],
                        (st.note as i32 / 12) - 1
                    );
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
                self.oled.draw_four_param_columns(
                    &cols,
                    self.step_editor_page,
                    2,
                    self.last_touched_knob,
                );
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
                self.oled
                    .draw_text(2, 12, &format!("AUTO:{} [K{}:OK]", pname, col + 1), true);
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
                self.oled
                    .draw_text_centered(64, 16, 18, &format!("MIDI CC: {pname}"), true);
                self.oled.draw_text_centered(64, 29, 18, &cc_str, true);
                self.oled
                    .draw_text_centered(64, 42, 18, "MOVE/TURN CLK:OK", true);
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
        if let Some((msg, rem)) = &self.toast {
            if *rem <= 0.0 {
                return;
            }
            self.oled.fill_rect(2, 52, 124, 11, true);
            self.oled.draw_text_centered(64, 54, 20, msg, false);
        }
    }
}

/// Sends machine parameter `pidx` of `tr` to the engine at its full resolution: 14-bit for
/// 12-bit ("nrpm") parameters, a plain CC otherwise.
fn queue_machine_param(
    engine: &mut CtagEngine,
    defs: &SynthDefinitions,
    tr: &crate::sequencer::TrackState,
    pidx: usize,
) {
    let Some(pdef) = defs
        .machine_by_id(tr.active_machine_id())
        .and_then(|m| m.parameters.get(pidx))
    else {
        return;
    };
    let val = tr.param_values.get(pidx).copied().unwrap_or(pdef.def);
    let ch = tr.midi_channel & 0x0F;
    let cc = param_cc(tr.base_cc, pdef.ctrl);
    if pdef.param_type == "nrpm" {
        // 0..=4095 onto 0..=16383: the rack scales back by 4096/16384, exactly.
        engine.queue_cc14(ch, cc, (val.clamp(0, 4095) as u16) << 2);
    } else {
        engine.queue_midi(&[0xB0 | ch, cc, pdef.to_midi_cc7(val)]);
    }
}

/// Puts the whole groovebox state (machines, sound parameters, mixer, global FX) into the engine,
/// after a plugin (re)load, a project or kit load or a new sample ROM.
pub(crate) fn sync_all_tracks_to_engine(
    engine: &mut CtagEngine,
    seq: &Sequencer,
    defs: &SynthDefinitions,
    fx: &GlobalFxState,
) {
    for tr in &seq.tracks {
        let mid = tr.active_machine_id();
        let vm = SdCardLibrary::default_volmult_for_machine(mid);
        let _ = engine.set_track_machine(tr.index as u8, mid, vm);
        // The rack starts a newly set machine from its defaults: restore the track's sound
        let n_params = defs.machine_by_id(mid).map_or(0, |m| m.parameters.len());
        for pidx in 0..n_params {
            queue_machine_param(engine, defs, tr, pidx);
        }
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
        8 => 0,   // C
        1 => 1,   // C#
        9 => 2,   // D
        2 => 3,   // D#
        10 => 4,  // E
        11 => 5,  // F
        4 => 6,   // F#
        12 => 7,  // G
        5 => 8,   // G#
        13 => 9,  // A
        6 => 10,  // A#
        14 => 11, // B
        15 => 12, // C+1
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

/// Engine parameter value for a Rompler bank/slice index (index * 32, saturating, max 4095).
fn sample_index_param(idx: u32) -> i32 {
    idx.saturating_mul(32).min(4095) as i32
}

#[cfg(test)]
mod host_sync_tests {
    use super::*;
    use crate::test_util::SROM_TEST_LOCK;

    const SR: f32 = 48_000.0;
    const BLOCK: usize = 64;

    /// Runtime with one kick on step 1 of track 1's 16-step pattern: one note-on per bar.
    fn one_hit_per_bar() -> Tbd16Runtime {
        crate::test_util::init_test_env();
        let mut rt = Tbd16Runtime::new().expect("runtime init");
        rt.sequencer.clear_all_patterns();
        rt.sequencer.midi_out_all_tracks = true;
        rt.sequencer.shuffle = 0.0;
        let pat = rt.sequencer.tracks[0].active_pattern_data_mut();
        pat.length = 16;
        pat.steps[0].active = true;
        rt
    }

    /// Plays `blocks` blocks through `sync`; `transport(block_start_sample)` gives the host state.
    /// Returns (absolute sample, bytes) of every MIDI message sent to the host.
    fn run(
        rt: &mut Tbd16Runtime,
        sync: &mut HostSync,
        blocks: usize,
        start_sample: u64,
        mut transport: impl FnMut(u64) -> Option<HostTransport>,
    ) -> Vec<(u64, [u8; 3])> {
        let mut out = Vec::new();
        let mut l = vec![0.0f32; BLOCK];
        let mut r = vec![0.0f32; BLOCK];
        for b in 0..blocks as u64 {
            let at = start_sample + b * BLOCK as u64;
            let (bpm, pos) = sync.update(rt, transport(at));
            rt.process_audio_synced(&mut l, &mut r, SR, &[], bpm, pos, false);
            out.extend(
                rt.daw_midi_out
                    .drain(..)
                    .map(|e| (at + e.offset as u64, e.bytes)),
            );
        }
        out
    }

    fn note_ons(events: &[(u64, [u8; 3])]) -> Vec<u64> {
        events
            .iter()
            .filter(|(_, b)| b[0] & 0xF0 == 0x90 && b[2] > 0)
            .map(|(t, _)| *t)
            .collect()
    }

    /// Host transport at `bpm` whose beat 0 falls on absolute sample `zero` (may be negative).
    fn rolling(bpm: f64, zero: i64) -> impl FnMut(u64) -> Option<HostTransport> {
        move |at| {
            let secs = (at as i64 - zero) as f64 / SR as f64;
            Some(HostTransport {
                playing: true,
                tempo_bpm: Some(bpm),
                pos_beats: Some(secs * bpm / 60.0),
            })
        }
    }

    fn samples_per_beat(bpm: f64) -> f64 {
        SR as f64 * 60.0 / bpm
    }

    fn assert_near(actual: &[u64], expected: &[f64]) {
        assert_eq!(
            actual.len(),
            expected.len(),
            "note-ons at {actual:?}, expected {expected:?}"
        );
        for (a, e) in actual.iter().zip(expected) {
            assert!(
                (*a as f64 - e).abs() <= 2.0,
                "note-on at sample {a}, expected {e} (all: {actual:?})"
            );
        }
    }

    #[test]
    fn host_start_from_zero_hits_every_downbeat() {
        let _guard = SROM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rt = one_hit_per_bar();
        let mut sync = HostSync::default();
        let spb = samples_per_beat(120.0);
        // Just over 3 bars.
        let blocks = (12.5 * spb) as usize / BLOCK;
        let events = run(&mut rt, &mut sync, blocks, 0, rolling(120.0, 0));
        let ons = note_ons(&events);
        assert!(rt.sequencer.playing);
        assert!((rt.sequencer.bpm - 120.0).abs() < 0.01);
        assert_near(&ons, &[0.0, 4.0 * spb, 8.0 * spb, 12.0 * spb]);
        // Every note sent to the host is released again, drums included.
        let offs: Vec<u64> = events
            .iter()
            .filter(|(_, b)| b[0] & 0xF0 == 0x80 || (b[0] & 0xF0 == 0x90 && b[2] == 0))
            .map(|(t, _)| *t)
            .collect();
        assert_eq!(
            offs.len(),
            ons.len(),
            "note-ons {ons:?}, note-offs {offs:?}"
        );
        for (on, off) in ons.iter().zip(&offs) {
            assert!(
                off > on && off - on < spb as u64,
                "note-on {on}, note-off {off}"
            );
        }
    }

    #[test]
    fn host_start_mid_bar_waits_for_the_next_downbeat() {
        let _guard = SROM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rt = one_hit_per_bar();
        let mut sync = HostSync::default();
        let spb = samples_per_beat(128.0);
        // The host starts at beat 6 (halfway through bar 2): beat 0 lay 6 beats before sample 0.
        let zero = -(6.0 * spb) as i64;
        let blocks = (7.0 * spb) as usize / BLOCK;
        let ons = note_ons(&run(&mut rt, &mut sync, blocks, 0, rolling(128.0, zero)));
        // Next bar lines: beat 8 and beat 12, i.e. 2 and 6 beats after the start.
        assert_near(&ons, &[2.0 * spb, 6.0 * spb]);
    }

    #[test]
    fn count_in_is_silent_and_step_one_lands_on_beat_zero() {
        let _guard = SROM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rt = one_hit_per_bar();
        let mut sync = HostSync::default();
        let spb = samples_per_beat(100.0);
        // One bar of count-in that does not divide into whole blocks.
        let zero = (4.0 * spb) as i64 + 17;
        let blocks = (6.0 * spb) as usize / BLOCK;
        let ons = note_ons(&run(&mut rt, &mut sync, blocks, 0, rolling(100.0, zero)));
        assert_near(&ons, &[zero as f64]);
    }

    #[test]
    fn loop_and_seek_relock_to_the_host_position() {
        let _guard = SROM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rt = one_hit_per_bar();
        let mut sync = HostSync::default();
        let spb = samples_per_beat(120.0);
        // A 2-bar loop (beats 0..8) that the host plays twice.
        let loop_len = (8.0 * spb) as u64;
        let blocks = (2 * loop_len) as usize / BLOCK;
        let ons = note_ons(&run(&mut rt, &mut sync, blocks, 0, |at| {
            let pos = (at % loop_len) as f64 / spb;
            Some(HostTransport {
                playing: true,
                tempo_bpm: Some(120.0),
                pos_beats: Some(pos),
            })
        }));
        // Each loop pass: beat 0 and beat 4. The wrap lands on a block start.
        let wrap = loop_len.div_ceil(BLOCK as u64) * BLOCK as u64;
        assert_eq!(ons.len(), 4, "note-ons at {ons:?}");
        assert!(ons[0] <= 2 && (ons[1] as f64 - 4.0 * spb).abs() <= 2.0);
        assert!(
            ons[2].abs_diff(wrap) <= BLOCK as u64,
            "loop restart at {}",
            ons[2]
        );
        assert!(ons[3] > ons[2]);
    }

    #[test]
    fn host_tempo_changes_follow_the_song_position() {
        let _guard = SROM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rt = one_hit_per_bar();
        let mut sync = HostSync::default();
        // 90 BPM for the first bar, then 150 BPM.
        let spb90 = samples_per_beat(90.0);
        let spb150 = samples_per_beat(150.0);
        let bar1_end = 4.0 * spb90;
        let blocks = (bar1_end + 8.5 * spb150) as usize / BLOCK;
        let ons = note_ons(&run(&mut rt, &mut sync, blocks, 0, |at| {
            let at = at as f64;
            let (pos, bpm) = if at < bar1_end {
                (at / spb90, 90.0)
            } else {
                (4.0 + (at - bar1_end) / spb150, 150.0)
            };
            Some(HostTransport {
                playing: true,
                tempo_bpm: Some(bpm),
                pos_beats: Some(pos),
            })
        }));
        assert!((rt.sequencer.bpm - 150.0).abs() < 0.01);
        assert_near(
            &ons,
            &[
                0.0,
                bar1_end,
                bar1_end + 4.0 * spb150,
                bar1_end + 8.0 * spb150,
            ],
        );
    }

    #[test]
    fn host_stop_releases_notes_and_stops_the_sequencer() {
        let _guard = SROM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rt = one_hit_per_bar();
        let mut sync = HostSync::default();
        let mut events = run(&mut rt, &mut sync, 4, 0, rolling(120.0, 0));
        assert_eq!(note_ons(&events).len(), 1);
        events.extend(run(&mut rt, &mut sync, 2, 4 * BLOCK as u64, |_| {
            Some(HostTransport {
                playing: false,
                tempo_bpm: Some(120.0),
                pos_beats: Some(0.1),
            })
        }));
        assert!(!rt.sequencer.playing);
        let (on_t, on) = events.iter().find(|(_, b)| b[0] & 0xF0 == 0x90).unwrap();
        let released = events.iter().any(|(t, b)| {
            t >= on_t
                && b[1] == on[1]
                && (b[0] & 0xF0 == 0x80 || (b[0] & 0xF0 == 0x90 && b[2] == 0))
        });
        assert!(released, "no note-off after stop: {events:?}");
        assert!(rt.sequencer.tracks.iter().all(|t| t.active_note.is_none()));

        // Starting again begins from the top of the pattern.
        let ons = note_ons(&run(&mut rt, &mut sync, 2, 0, rolling(120.0, 0)));
        assert_eq!(ons, vec![0]);
    }

    #[test]
    fn sync_off_leaves_the_panel_in_charge() {
        let _guard = SROM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rt = one_hit_per_bar();
        let mut sync = HostSync::default();
        rt.sequencer.bpm = 97.0;
        assert_eq!(sync.update(&mut rt, None), (None, None));
        assert!(!rt.sequencer.playing);
        // Panel PLAY runs the free clock at the panel tempo.
        rt.sequencer.playing = true;
        let spb = samples_per_beat(97.0);
        let blocks = (4.5 * spb) as usize / BLOCK;
        let ons = note_ons(&run(&mut rt, &mut sync, blocks, 0, |_| None));
        assert!((rt.sequencer.bpm - 97.0).abs() < 0.01);
        assert_near(&ons, &[0.0, 4.0 * spb]);
    }
}

#[cfg(test)]
mod midi_input_tests {
    use super::*;
    use crate::midi_map::{GROUP_MASTER, GROUP_REVERB, GROUP_SEQUENCER};

    fn rt() -> Tbd16Runtime {
        crate::test_util::init_test_env();
        Tbd16Runtime::new().expect("runtime init")
    }

    /// Feeds `msgs` (3-byte messages) through one audio block.
    fn feed(rt: &mut Tbd16Runtime, msgs: &[[u8; 3]]) {
        let midi: Vec<TimedMidi> = msgs.iter().map(|&b| TimedMidi::new(0, b)).collect();
        let mut l = vec![0.0f32; 64];
        let mut r = vec![0.0f32; 64];
        rt.process_audio(&mut l, &mut r, 48_000.0, &midi, None, false);
    }

    /// NRPN `msb/lsb` = 14-bit `value` on channel index `ch`.
    fn nrpn(ch: u8, msb: u8, lsb: u8, value: u16) -> [[u8; 3]; 4] {
        let s = 0xB0 | ch;
        [
            [s, 99, msb],
            [s, 98, lsb],
            [s, 6, (value >> 7) as u8],
            [s, 38, (value & 0x7F) as u8],
        ]
    }

    #[test]
    fn hardware_cc_moves_the_panel_value() {
        let mut rt = rt();
        let tr = &rt.sequencer.tracks[0];
        let mdef = rt
            .defs
            .machine_by_id(tr.active_machine_id())
            .unwrap()
            .clone();
        let (pidx, pdef) = mdef
            .parameters
            .iter()
            .enumerate()
            .find(|(_, p)| p.param_type == "cc")
            .expect("a 7-bit parameter");
        let cc = param_cc(tr.base_cc, pdef.ctrl);
        let ch = tr.midi_channel & 0x0F;
        feed(&mut rt, &[[0xB0 | ch, cc, 99]]);
        assert_eq!(rt.sequencer.tracks[0].param_values[pidx], 99);
    }

    #[test]
    fn hardware_nrpn_sets_12_bit_parameters_exactly() {
        let mut rt = rt();
        let tr = &rt.sequencer.tracks[0];
        let mdef = rt
            .defs
            .machine_by_id(tr.active_machine_id())
            .unwrap()
            .clone();
        let (pidx, pdef) = mdef
            .parameters
            .iter()
            .enumerate()
            .find(|(_, p)| p.param_type == "nrpm")
            .expect("a 12-bit parameter");
        let cc = param_cc(tr.base_cc, pdef.ctrl);
        let ch = tr.midi_channel & 0x0F;
        feed(&mut rt, &nrpn(ch, 0, cc, 16383));
        assert_eq!(rt.sequencer.tracks[0].param_values[pidx], 4095);
        feed(&mut rt, &nrpn(ch, 0, cc, 4 * 1234));
        assert_eq!(rt.sequencer.tracks[0].param_values[pidx], 1234);
    }

    #[test]
    fn extended_map_reaches_mix_global_and_sequencer() {
        let mut rt = rt();
        let c = DEFAULT_CONTROL_CHANNEL;
        feed(&mut rt, &nrpn(c, 4, 0, 16383)); // track 4 level
        assert_eq!(rt.sequencer.tracks[3].level, 4095);
        feed(&mut rt, &nrpn(c, 4, 1, 0)); // track 4 pan
        assert_eq!(rt.sequencer.tracks[3].pan, -4095);
        feed(&mut rt, &nrpn(c, 4, 4, 16383)); // track 4 mute
        assert!(rt.sequencer.tracks[3].muted);
        feed(&mut rt, &nrpn(c, GROUP_REVERB, 0, 0)); // reverb level
        assert_eq!(rt.global_fx.reverb_level, 0);
        feed(&mut rt, &nrpn(c, GROUP_MASTER, 2, 16383)); // master mute
        assert!(rt.global_fx.master_muted);
        feed(&mut rt, &nrpn(c, GROUP_SEQUENCER, 0, 16383)); // tempo
        assert_eq!(rt.sequencer.bpm, 300.0);
        feed(&mut rt, &nrpn(c, 1, 16, 16383)); // track 1, machine parameter 1
        let max = rt
            .target_range(Target::Machine { track: 0, param: 0 })
            .unwrap()
            .1;
        assert_eq!(rt.sequencer.tracks[0].param_values[0], max);
    }

    #[test]
    fn fx_track_ccs_set_global_parameters() {
        let mut rt = rt();
        // Reverb level: FX2 track, channel 13, base CC 20, controller 10.
        feed(&mut rt, &[[0xBC, 30, 127]]);
        assert_eq!(rt.global_fx.reverb_level, 4095);
        feed(&mut rt, &[[0xBC, 30, 0]]);
        assert_eq!(rt.global_fx.reverb_level, 0);
    }

    #[test]
    fn sequencer_controls_on_the_control_channel() {
        let mut rt = rt();
        let s = 0xB0 | DEFAULT_CONTROL_CHANNEL;
        feed(&mut rt, &[[s, 102, 127]]);
        assert!(rt.sequencer.playing);
        feed(&mut rt, &[[s, 102, 0]]);
        assert!(!rt.sequencer.playing);
        feed(&mut rt, &[[s, 22, 127], [s, 104, 5], [s, 103, 60]]);
        assert!(rt.sequencer.tracks[2].muted);
        assert_eq!(rt.active_track, 5);
        assert_eq!(rt.record_mode, RecordMode::Live);
        feed(&mut rt, &[[0xC0 | DEFAULT_CONTROL_CHANNEL, 3, 0]]);
        assert!(rt.sequencer.tracks.iter().all(|t| t.active_pattern == 3));
        // Program Change elsewhere does nothing.
        feed(&mut rt, &[[0xC0, 1, 0]]);
        assert!(rt.sequencer.tracks.iter().all(|t| t.active_pattern == 3));
    }

    #[test]
    fn transport_cc_is_ignored_while_following_the_host() {
        let mut rt = rt();
        rt.following_host = true;
        feed(&mut rt, &[[0xB0 | DEFAULT_CONTROL_CHANNEL, 102, 127]]);
        assert!(!rt.sequencer.playing);
    }

    #[test]
    fn learned_cc_still_works() {
        let mut rt = rt();
        rt.sequencer.tracks[0].midi_cc_map.insert(0, 74);
        feed(&mut rt, &[[0xB5, 74, 127]]);
        let max = rt
            .target_range(Target::Machine { track: 0, param: 0 })
            .unwrap()
            .1;
        assert_eq!(rt.sequencer.tracks[0].param_values[0], max);
    }

    #[test]
    fn moving_a_controller_while_the_cc_overlay_is_open_learns_it() {
        let mut rt = rt();
        rt.press_button(ButtonId::Shift);
        rt.click_encoder(EncoderId::Knob1);
        rt.release_button(ButtonId::Shift);
        assert!(matches!(
            rt.overlay,
            Overlay::MidiCcMap { param_idx: 0, .. }
        ));
        feed(&mut rt, &[[0xB3, 71, 127]]);
        assert_eq!(rt.sequencer.tracks[0].midi_cc_map.get(&0), Some(&71));
        let max = rt
            .target_range(Target::Machine { track: 0, param: 0 })
            .unwrap()
            .1;
        assert_eq!(rt.sequencer.tracks[0].param_values[0], max);
    }
}

#[cfg(test)]
mod test_rig;

#[cfg(test)]
mod panel_tests;

#[cfg(test)]
mod encoder_tests;

#[cfg(test)]
mod api_tests;
#[cfg(test)]
mod display_tests;
#[cfg(test)]
mod load_tests;
#[cfg(test)]
mod midi_note_tests;
#[cfg(test)]
mod state_tests;
