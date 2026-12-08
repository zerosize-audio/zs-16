use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::synthdefs::SynthDefinitions;

pub const NUM_TRACKS: usize = 16;
pub const NUM_PATTERNS: usize = 6;
pub const MAX_STEPS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackPlayMode {
    Normal,
    Arp,
    Eucl,
}

impl TrackPlayMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "NORMAL",
            Self::Arp => "ARP",
            Self::Eucl => "EUCL",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Normal => Self::Arp,
            Self::Arp => Self::Eucl,
            Self::Eucl => Self::Normal,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Normal => Self::Eucl,
            Self::Arp => Self::Normal,
            Self::Eucl => Self::Arp,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TrackSpeed {
    Quarter,       // 1/4x
    Half,          // 1/2x
    ThreeQuarters, // 3/4x
    #[default]
    Normal, // 1x
    ThreeHalves,   // 3/2x
    Double,        // 2x
    Quad,          // 4x
}

impl TrackSpeed {
    pub fn multiplier(self) -> f64 {
        match self {
            Self::Quarter => 0.25,
            Self::Half => 0.5,
            Self::ThreeQuarters => 0.75,
            Self::Normal => 1.0,
            Self::ThreeHalves => 1.5,
            Self::Double => 2.0,
            Self::Quad => 4.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Quarter => "1/4x",
            Self::Half => "1/2x",
            Self::ThreeQuarters => "3/4x",
            Self::Normal => "1x",
            Self::ThreeHalves => "3/2x",
            Self::Double => "2x",
            Self::Quad => "4x",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Quarter => Self::Half,
            Self::Half => Self::ThreeQuarters,
            Self::ThreeQuarters => Self::Normal,
            Self::Normal => Self::ThreeHalves,
            Self::ThreeHalves => Self::Double,
            Self::Double => Self::Quad,
            Self::Quad => Self::Quad,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Quarter => Self::Quarter,
            Self::Half => Self::Quarter,
            Self::ThreeQuarters => Self::Half,
            Self::Normal => Self::ThreeQuarters,
            Self::ThreeHalves => Self::Normal,
            Self::Double => Self::ThreeHalves,
            Self::Quad => Self::Double,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ArpDirection {
    #[default]
    Up,
    Down,
    UpDown,
    Random,
}

impl ArpDirection {
    pub fn label(self) -> &'static str {
        match self {
            Self::Up => "UP",
            Self::Down => "DOWN",
            Self::UpDown => "UPDN",
            Self::Random => "RAND",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Up => Self::Down,
            Self::Down => Self::UpDown,
            Self::UpDown => Self::Random,
            Self::Random => Self::Up,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Up => Self::Random,
            Self::Down => Self::Up,
            Self::UpDown => Self::Down,
            Self::Random => Self::UpDown,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ArpConfig {
    pub direction: ArpDirection,
    /// Number of arp steps in generated motif (1..=8)
    pub steps: u8,
    /// Semitone distance between steps (1..=12, default 3 = minor 3rd / 4 = major 3rd / 7 = fifth)
    pub interval: i8,
    /// Octave span (1..=4)
    pub octaves: u8,
    /// Gate length percentage (15..=100)
    pub gate_pct: u8,
}

impl Default for ArpConfig {
    fn default() -> Self {
        Self {
            direction: ArpDirection::Up,
            steps: 3,
            interval: 3,
            octaves: 1,
            gate_pct: 70,
        }
    }
}

/// A short MIDI message stamped with its sample offset inside the current host audio block.
///
/// `offset` is relative to the first sample of the block being processed; events produced
/// outside audio processing (e.g. [`Sequencer::stop_active_notes_split`]) use offset 0.
/// Only the first [`TimedMidi::msg_len`] bytes of `bytes` are meaningful.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TimedMidi {
    pub offset: u32,
    pub bytes: [u8; 3],
}

impl TimedMidi {
    /// Creates a timed message at `offset` samples into the current block.
    pub const fn new(offset: u32, bytes: [u8; 3]) -> Self {
        Self { offset, bytes }
    }

    /// Number of meaningful bytes for this message's status byte (0 for unsupported/SysEx).
    pub fn msg_len(&self) -> usize {
        midi_message_len(self.bytes[0])
    }

    /// The meaningful bytes of this message (empty for unsupported status bytes).
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.msg_len()]
    }
}

/// Length in bytes of a MIDI message starting with `status` (0 = not a supported status byte).
pub fn midi_message_len(status: u8) -> usize {
    match status {
        0x80..=0xBF | 0xE0..=0xEF | 0xF2 => 3,
        0xC0..=0xDF | 0xF1 | 0xF3 => 2,
        0xF6 | 0xF8..=0xFF => 1,
        _ => 0,
    }
}

/// Stable, allocation-free sort of timed MIDI events by sample offset.
///
/// Uses insertion sort: event lists are short and usually consist of a few already-sorted runs.
pub fn sort_timed_midi(events: &mut [TimedMidi]) {
    insertion_sort_by_key(events, |e| e.offset);
}

/// A MIDI message scheduled for later emission (ratchets, microtiming, delayed note-offs).
#[derive(Debug, Clone, Copy)]
pub struct ScheduledMidiEvent {
    /// Samples from the start of the *current* audio block until this event is due.
    pub delay_samples: u32,
    pub bytes: [u8; 3],
    pub len: u8,
    pub to_internal: bool,
    pub to_daw: bool,
    pub track_idx: usize,
    pub is_note_on: bool,
}

impl ScheduledMidiEvent {
    fn is_note_off(&self) -> bool {
        let kind = self.bytes[0] & 0xF0;
        kind == 0x80 || (kind == 0x90 && self.bytes[2] == 0)
    }
}

/// Capacity reserved for the scheduled-event queue so the audio thread never reallocates
/// (16 tracks x 8 ratchets x note on/off x several steps per block, plus delayed p-lock CCs).
pub const SCHEDULED_EVENTS_CAPACITY: usize = 2048;
/// Capacity reserved per track for the arpeggiator note pool (128 held notes x 4 octaves).
const ARP_POOL_CAPACITY: usize = 512;
/// Upper bound on per-track parameter values kept after sanitizing loaded state.
const MAX_PARAMS_PER_TRACK: usize = 128;
/// Safety bound on the number of steps fired per track/clock in one audio block.
const MAX_STEPS_PER_BLOCK: u32 = 4096;

fn default_one_u8() -> u8 {
    1
}

/// Rompler Speed parameter: 64 is a 0.0x scrub-stop in RackRompler, 96 is +1.0x forward.
const RO_SPEED: usize = 10;
/// Input Gain at 0 dB (-60..+24 dB over 0..4095), as the firmware's default input preset sets it.
const INP_UNITY_GAIN: i32 = 2925;

/// The values a track starts machine `mid` with: the synth definition defaults, except where those
/// would leave the machine silent (Rompler stopped, Input at -39 dB).
pub fn machine_default_params(defs: &SynthDefinitions, mid: &str) -> Vec<i32> {
    let mut values: Vec<i32> = defs
        .machine_by_id(mid)
        .map(|m| m.parameters.iter().map(|p| p.def).collect())
        .unwrap_or_default();
    match mid {
        "ro" if values.get(RO_SPEED) == Some(&64) => values[RO_SPEED] = 96,
        "inp" if !values.is_empty() => values[0] = INP_UNITY_GAIN,
        _ => {}
    }
    values
}

pub fn is_external_midi_machine(id: &str) -> bool {
    matches!(id, "extdrum" | "extsynth")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepData {
    pub active: bool,
    pub note: u8,
    pub velocity: u8,
    pub gate_steps: u8,
    pub probability: u8, // 0..=100
    /// Number of retriggers/ratchets within this step (1..=8)
    #[serde(default = "default_one_u8")]
    pub ratchets: u8,
    /// Microtiming nudge in percent of a step (-50..=+50)
    #[serde(default)]
    pub micro_timing: i8,
    /// Parameter locks: parameter index in current machine -> locked value
    #[serde(default)]
    pub plocks: BTreeMap<usize, i32>,
}

impl Default for StepData {
    fn default() -> Self {
        Self {
            active: false,
            note: 60,
            velocity: 110,
            gate_steps: 1,
            probability: 100,
            ratchets: 1,
            micro_timing: 0,
            plocks: BTreeMap::new(),
        }
    }
}

impl StepData {
    fn sanitize(&mut self) {
        self.note = self.note.min(127);
        self.velocity = self.velocity.clamp(1, 127);
        self.gate_steps = self.gate_steps.clamp(1, 16);
        self.probability = self.probability.min(100);
        self.ratchets = self.ratchets.clamp(1, 8);
        self.micro_timing = self.micro_timing.clamp(-50, 50);
        self.plocks.retain(|&k, _| k < MAX_PARAMS_PER_TRACK);
        for v in self.plocks.values_mut() {
            *v = (*v).clamp(0, 4095);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatternData {
    pub steps: Vec<StepData>,
    pub length: usize,
}

impl PatternData {
    pub fn new(default_note: u8) -> Self {
        let mut steps = Vec::with_capacity(MAX_STEPS);
        for _ in 0..MAX_STEPS {
            steps.push(StepData {
                note: default_note,
                ..StepData::default()
            });
        }
        Self { steps, length: 16 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ParamAutoMode {
    #[default]
    Fixed,
    Lfo,
    Random,
}

impl ParamAutoMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fixed => "FIXED",
            Self::Lfo => "LFO",
            Self::Random => "RAND",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Fixed => Self::Lfo,
            Self::Lfo => Self::Random,
            Self::Random => Self::Fixed,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Fixed => Self::Random,
            Self::Lfo => Self::Fixed,
            Self::Random => Self::Lfo,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct ParamAutomation {
    pub mode: ParamAutoMode,
    pub amount: i32,      // -127..=127
    pub speed: u8,        // 1..=64
    pub period_steps: u8, // 1..=64
}

impl Default for ParamAutomation {
    fn default() -> Self {
        Self {
            mode: ParamAutoMode::Fixed,
            amount: 32,
            speed: 1,
            period_steps: 16,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackState {
    pub index: usize,
    pub name: String,
    pub is_drum: bool,
    pub midi_channel: u8,
    pub drum_note: u8,
    pub base_cc: u8,
    pub available_machines: Vec<String>,
    pub machine_idx: usize,
    pub param_values: Vec<i32>,
    #[serde(default)]
    pub param_auto: BTreeMap<usize, ParamAutomation>,
    #[serde(default)]
    pub midi_cc_map: BTreeMap<usize, u8>,
    // Track mixer state (0..=4095, pan -4095..=4095)
    pub level: i32,
    pub pan: i32,
    pub send_fx1: i32,
    pub send_fx2: i32,
    pub muted: bool,
    #[serde(default)]
    pub soloed: bool,
    // Sequencer track settings
    pub mode: TrackPlayMode,
    #[serde(default)]
    pub speed: TrackSpeed,
    #[serde(default)]
    pub arp: ArpConfig,
    pub eucl_k: usize,
    pub eucl_n: usize,
    #[serde(default)]
    pub eucl_rot: usize,
    pub active_pattern: usize,
    pub patterns: Vec<PatternData>,
    /// Playhead position inside the active pattern (transient, not persisted).
    #[serde(skip)]
    pub current_step: usize,
    /// Sustaining melodic note: (note, samples from the current block start until its note-off).
    #[serde(skip)]
    pub active_note: Option<(u8, u32)>,
    /// 0..1 UI flash decay (transient, not persisted).
    #[serde(skip)]
    pub trigger_flash: f32,
    #[serde(skip)]
    pub step_phase: f64,
    #[serde(skip)]
    pub track_step_counter: u64,
    /// `(pattern, local step)` already fired early by negative-microtiming lookahead.
    /// Consumed by the very next step trigger on this track, so it can never go stale.
    #[serde(skip)]
    pub early_fired_step: Option<(usize, usize)>,
    #[serde(skip)]
    pub arp_index: usize,
    #[serde(skip)]
    pub held_arp_notes: Vec<u8>,
    /// Bitmask of parameters (index < 64) whose last value sent to the engine was a p-lock or
    /// automation value; they are reverted to the base value on the next unlocked hit.
    #[serde(skip)]
    pub plock_dirty: u64,
    #[serde(skip)]
    arp_pool: Vec<u8>,
}

impl TrackState {
    pub fn active_machine_id(&self) -> &str {
        self.available_machines
            .get(self.machine_idx)
            .map(|s| s.as_str())
            .unwrap_or("nodrum")
    }

    pub fn active_pattern_data(&self) -> &PatternData {
        &self.patterns[self.active_pattern.min(NUM_PATTERNS - 1)]
    }

    pub fn active_pattern_data_mut(&mut self) -> &mut PatternData {
        let idx = self.active_pattern.min(NUM_PATTERNS - 1);
        &mut self.patterns[idx]
    }

    /// Removes every parameter lock (all patterns) and LFO/random automation from this track.
    ///
    /// Must be called whenever the track's machine changes: parameter indices refer to the
    /// machine's parameter list, so old locks would otherwise hit unrelated parameters.
    pub fn clear_param_locks_and_automation(&mut self) {
        for p in &mut self.patterns {
            for st in &mut p.steps {
                st.plocks.clear();
            }
        }
        self.param_auto.clear();
        self.plock_dirty = 0;
    }

    pub fn apply_euclidean(&mut self) {
        let n = self.eucl_n.clamp(1, MAX_STEPS);
        let k = self.eucl_k.min(n);
        let rot = self.eucl_rot % n;
        self.eucl_n = n;
        self.eucl_k = k;
        self.eucl_rot = rot;
        let pat = self.active_pattern_data_mut();
        let n = n.min(pat.steps.len());
        if n == 0 {
            return;
        }
        pat.length = n;
        for (i, step) in pat.steps.iter_mut().enumerate().take(n) {
            let src = (i + n - rot % n) % n;
            step.active = k != 0 && ((src * k) % n) < k;
        }
    }

    /// Resets all playback-only state (playhead, sustaining notes, flashes, arp/held notes).
    fn reset_transient(&mut self) {
        self.current_step = 0;
        self.active_note = None;
        self.trigger_flash = 0.0;
        self.step_phase = 0.0;
        self.track_step_counter = 0;
        self.early_fired_step = None;
        self.arp_index = 0;
        self.held_arp_notes.clear();
        self.plock_dirty = 0;
    }

    /// Reserves the scratch capacity used on the audio thread.
    fn ensure_capacity(&mut self) {
        if self.held_arp_notes.capacity() < 128 {
            self.held_arp_notes.reserve(128 - self.held_arp_notes.len());
        }
        if self.arp_pool.capacity() < ARP_POOL_CAPACITY {
            self.arp_pool
                .reserve(ARP_POOL_CAPACITY - self.arp_pool.len());
        }
    }

    /// Clamps every field of a (possibly untrusted) track into its valid range and pads/truncates
    /// patterns to `NUM_PATTERNS` x `MAX_STEPS`. `template` supplies the machine list if it is empty.
    fn sanitize(&mut self, index: usize, template: &TrackState) {
        self.index = index;
        self.midi_channel &= 0x0F;
        self.drum_note = self.drum_note.min(127);
        self.base_cc = self.base_cc.min(127);
        if self.available_machines.is_empty() {
            self.available_machines = template.available_machines.clone();
        }
        if self.available_machines.is_empty() {
            self.available_machines.push("ro".to_string());
        }
        if self.machine_idx >= self.available_machines.len() {
            self.machine_idx = 0;
        }
        self.param_values.truncate(MAX_PARAMS_PER_TRACK);
        // Coarse bound only (some factory defaults exceed 4095); per-machine ranges are applied
        // by `Tbd16Snapshot::sanitize`, which knows the machine definitions
        for v in &mut self.param_values {
            *v = (*v).clamp(0, 16_383);
        }
        self.param_auto.retain(|&k, _| k < MAX_PARAMS_PER_TRACK);
        for a in self.param_auto.values_mut() {
            a.amount = a.amount.clamp(-127, 127);
            a.speed = a.speed.clamp(1, 64);
            a.period_steps = a.period_steps.clamp(1, 64);
        }
        self.midi_cc_map.retain(|&k, _| k < MAX_PARAMS_PER_TRACK);
        for cc in self.midi_cc_map.values_mut() {
            *cc = (*cc).min(127);
        }
        self.level = self.level.clamp(0, 4095);
        self.pan = self.pan.clamp(-4095, 4095);
        self.send_fx1 = self.send_fx1.clamp(0, 4095);
        self.send_fx2 = self.send_fx2.clamp(0, 4095);
        self.arp.steps = self.arp.steps.clamp(1, 8);
        self.arp.interval = self.arp.interval.clamp(-12, 12);
        self.arp.octaves = self.arp.octaves.clamp(1, 4);
        self.arp.gate_pct = self.arp.gate_pct.clamp(15, 100);
        self.eucl_n = self.eucl_n.clamp(1, MAX_STEPS);
        self.eucl_k = self.eucl_k.min(self.eucl_n);
        self.eucl_rot %= self.eucl_n;
        self.active_pattern = self.active_pattern.min(NUM_PATTERNS - 1);

        let default_note = if self.is_drum { self.drum_note } else { 48 };
        self.patterns.truncate(NUM_PATTERNS);
        while self.patterns.len() < NUM_PATTERNS {
            self.patterns.push(PatternData::new(default_note));
        }
        for p in &mut self.patterns {
            p.steps.truncate(MAX_STEPS);
            while p.steps.len() < MAX_STEPS {
                p.steps.push(StepData {
                    note: default_note,
                    ..StepData::default()
                });
            }
            p.length = p.length.clamp(1, MAX_STEPS);
            for st in &mut p.steps {
                st.sanitize();
            }
        }
        self.reset_transient();
        self.ensure_capacity();
    }
}

/// Per-call context shared by the step-trigger helpers.
#[derive(Clone, Copy)]
struct StepCtx<'a> {
    defs: &'a SynthDefinitions,
    erase_active_track: Option<usize>,
    erase_all: bool,
    block_len: u32,
}

/// Destination buffers for MIDI generated during one block.
struct MidiSinks<'a> {
    internal: &'a mut Vec<TimedMidi>,
    daw: &'a mut Vec<TimedMidi>,
}

impl MidiSinks<'_> {
    fn emit(&mut self, offset: u32, msg: [u8; 3], to_int: bool, to_daw: bool) {
        let ev = TimedMidi::new(offset, msg);
        if to_int {
            self.internal.push(ev);
        }
        if to_daw {
            self.daw.push(ev);
        }
    }
}

/// Note-level data of one step hit (copied so no `StepData`/`BTreeMap` clone is needed).
#[derive(Clone, Copy)]
struct HitSpec {
    note: u8,
    velocity: u8,
    gate_steps: u8,
    probability: u8,
    ratchets: u8,
    /// `(pattern, step)` holding this hit's parameter locks, if any.
    plock_src: Option<(usize, usize)>,
}

impl HitSpec {
    fn from_step(st: &StepData, src: (usize, usize)) -> Self {
        Self {
            note: st.note,
            velocity: st.velocity,
            gate_steps: st.gate_steps,
            probability: st.probability,
            ratchets: st.ratchets,
            plock_src: Some(src),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sequencer {
    pub tracks: Vec<TrackState>,
    /// Transport state; never persisted so restored projects never start playing by themselves.
    #[serde(skip)]
    pub playing: bool,
    pub bpm: f32,
    pub shuffle: f32, // 0.0..=100.0
    pub time_sig_top: u8,
    pub time_sig_bottom: u8,
    #[serde(skip)]
    pub step_index: usize,
    /// Samples elapsed since the last free-running global step fired.
    #[serde(skip)]
    pub sample_accum: f64,
    #[serde(default = "default_rng_state")]
    pub rng_state: u32,
    #[serde(default)]
    pub midi_out_all_tracks: bool,
    /// Whether the free-running clock already fired the first step since the transport started.
    #[serde(skip)]
    pub clock_started: bool,
    #[serde(skip)]
    pub host_synced_step: Option<u64>,
    #[serde(skip)]
    pub last_host_pos_beats: Option<f64>,
    #[serde(skip)]
    pub host_pos_stalled_blocks: u8,
    #[serde(skip)]
    pub pending_global_pattern: Option<usize>,
    #[serde(skip)]
    pub pattern_clipboard: Option<PatternData>,
    #[serde(skip)]
    pub scheduled_events: Vec<ScheduledMidiEvent>,
}

fn default_rng_state() -> u32 {
    0x1234_5678
}

impl Sequencer {
    pub fn new(defs: &SynthDefinitions) -> Self {
        let mut tracks = Vec::with_capacity(NUM_TRACKS);
        for i in 0..NUM_TRACKS {
            let td = defs.track_by_index(i);
            let is_drum = td.map(|t| t.track_type == "drum").unwrap_or(i < 8);
            let name = td
                .map(|t| t.name.clone())
                .unwrap_or_else(|| format!("Track {}", i + 1));
            let midi_channel =
                td.map(|t| t.midichannel)
                    .unwrap_or(if i < 8 { 9 } else { (i - 8) as u8 });
            let drum_note = td.map(|t| t.drumnote).unwrap_or(36);
            let base_cc = td.map(|t| t.basecc).unwrap_or(0);
            let available_machines: Vec<String> = td
                .map(|t| {
                    t.machines
                        .iter()
                        .filter(|m| !matches!(m.as_str(), "nodrum" | "nosynth"))
                        .cloned()
                        .collect()
                })
                .filter(|v: &Vec<String>| !v.is_empty())
                .unwrap_or_else(|| vec!["ro".to_string()]);

            let default_machine = available_machines.first().cloned().unwrap_or_default();
            let param_values = machine_default_params(defs, &default_machine);

            let default_note = if is_drum { drum_note } else { 48 };
            let patterns = (0..NUM_PATTERNS)
                .map(|_| PatternData::new(default_note))
                .collect();

            let is_input_track = i == 15;
            let mut track = TrackState {
                index: i,
                name,
                is_drum,
                midi_channel: midi_channel & 0x0F,
                drum_note,
                base_cc,
                available_machines,
                machine_idx: 0,
                param_values,
                param_auto: BTreeMap::new(),
                midi_cc_map: BTreeMap::new(),
                level: if is_input_track { 0 } else { 2400 },
                pan: 0,
                send_fx1: if is_input_track {
                    0
                } else if i >= 8 {
                    600
                } else {
                    250
                },
                send_fx2: if is_input_track {
                    0
                } else if i == 2 || i == 5 || i >= 10 {
                    700
                } else {
                    150
                },
                muted: is_input_track,
                soloed: false,
                mode: TrackPlayMode::Normal,
                speed: TrackSpeed::Normal,
                arp: ArpConfig::default(),
                eucl_k: 4,
                eucl_n: 16,
                eucl_rot: 0,
                active_pattern: 0,
                patterns,
                current_step: 0,
                active_note: None,
                trigger_flash: 0.0,
                step_phase: 0.0,
                track_step_counter: 0,
                early_fired_step: None,
                arp_index: 0,
                held_arp_notes: Vec::new(),
                plock_dirty: 0,
                arp_pool: Vec::new(),
            };
            track.ensure_capacity();
            tracks.push(track);
        }

        let mut seq = Self {
            tracks,
            playing: false,
            bpm: 120.0,
            shuffle: 0.0,
            time_sig_top: 4,
            time_sig_bottom: 4,
            step_index: 0,
            sample_accum: 0.0,
            rng_state: default_rng_state(),
            midi_out_all_tracks: false,
            clock_started: false,
            host_synced_step: None,
            last_host_pos_beats: None,
            host_pos_stalled_blocks: 0,
            pending_global_pattern: None,
            pattern_clipboard: None,
            scheduled_events: Vec::with_capacity(SCHEDULED_EVENTS_CAPACITY),
        };
        seq.load_demo_pattern();
        seq
    }

    /// Validates and repairs a (possibly untrusted, older or partial) sequencer state in place.
    ///
    /// Pads/truncates to `NUM_TRACKS` tracks x `NUM_PATTERNS` patterns x `MAX_STEPS` steps, clamps
    /// pattern length, active pattern, euclid settings, note/velocity (0..=127), machine index,
    /// MIDI channel, mixer values, tempo and every other index; resets all transient playback
    /// state and re-reserves the audio-thread scratch capacity. Does not change `playing`.
    pub fn sanitize(&mut self) {
        let template = Sequencer::new(&SynthDefinitions::load_embedded());
        self.sanitize_with_template(&template);
    }

    /// Same as [`Sequencer::sanitize`] but takes default tracks from `template`.
    pub(crate) fn sanitize_with_template(&mut self, template: &Sequencer) {
        self.tracks.truncate(NUM_TRACKS);
        while self.tracks.len() < NUM_TRACKS {
            let idx = self.tracks.len();
            let mut t = template.tracks[idx].clone();
            t.patterns.clear(); // padded tracks start with empty patterns
            self.tracks.push(t);
        }
        for (i, t) in self.tracks.iter_mut().enumerate() {
            t.sanitize(i, &template.tracks[i]);
        }
        self.bpm = if self.bpm.is_finite() {
            self.bpm.clamp(30.0, 300.0)
        } else {
            120.0
        };
        self.shuffle = if self.shuffle.is_finite() {
            self.shuffle.clamp(0.0, 100.0)
        } else {
            0.0
        };
        self.time_sig_top = self.time_sig_top.clamp(1, 16);
        self.time_sig_bottom = self.time_sig_bottom.clamp(1, 16);
        self.step_index = 0;
        self.sample_accum = 0.0;
        self.clock_started = false;
        self.host_synced_step = None;
        self.last_host_pos_beats = None;
        self.host_pos_stalled_blocks = 0;
        self.pending_global_pattern = None;
        if let Some(clip) = &mut self.pattern_clipboard {
            clip.steps.truncate(MAX_STEPS);
            clip.length = clip.length.clamp(1, clip.steps.len().max(1));
            for st in &mut clip.steps {
                st.sanitize();
            }
        }
        self.scheduled_events.clear();
        if self.scheduled_events.capacity() < SCHEDULED_EVENTS_CAPACITY {
            self.scheduled_events.reserve(SCHEDULED_EVENTS_CAPACITY);
        }
    }

    /// Loads 6 ready-to-play classic TBD-16 grooves across Patterns P1..P6
    /// (P1 Berlin Acid, P2 Classic House, P3 Peak Techno, P4 Electro, P5 Boom Bap, P6 Dub Chords).
    pub fn load_demo_pattern(&mut self) {
        self.clear_all_patterns();

        // --- P1 (index 0): Berlin Acid (default startup groove) ---
        for &s in &[0, 4, 8, 12, 14] {
            self.tracks[0].patterns[0].steps[s].active = true;
            self.tracks[0].patterns[0].steps[s].velocity = if s == 14 { 82 } else { 122 };
        }
        for &s in &[4, 12] {
            self.tracks[2].patterns[0].steps[s].active = true;
            self.tracks[2].patterns[0].steps[s].velocity = 115;
        }
        for (s, step) in self.tracks[3].patterns[0]
            .steps
            .iter_mut()
            .enumerate()
            .take(16)
        {
            if s % 2 == 0 || s == 15 {
                step.active = true;
                step.velocity = if s % 4 == 2 { 112 } else { 78 };
            }
        }
        self.tracks[5].patterns[0].steps[12].active = true;
        self.tracks[5].patterns[0].steps[12].velocity = 95;
        for &(s, note, vel) in &[
            (0usize, 36u8, 118u8),
            (3, 36, 95),
            (6, 39, 108),
            (8, 43, 112),
            (10, 41, 98),
            (12, 36, 115),
            (15, 46, 105),
        ] {
            let st = &mut self.tracks[8].patterns[0].steps[s];
            st.active = true;
            st.note = note;
            st.velocity = vel;
            st.gate_steps = 1;
        }
        for &(s, note) in &[(2usize, 60u8), (7, 63), (11, 67)] {
            let st = &mut self.tracks[10].patterns[0].steps[s];
            st.active = true;
            st.note = note;
            st.velocity = 96;
            st.gate_steps = 2;
        }

        // --- P2 (index 1): Classic House ---
        for &s in &[0, 4, 8, 12] {
            self.tracks[0].patterns[1].steps[s].active = true;
            self.tracks[0].patterns[1].steps[s].velocity = 122;
        }
        for &s in &[4, 12] {
            self.tracks[5].patterns[1].steps[s].active = true;
            self.tracks[5].patterns[1].steps[s].velocity = 112;
        }
        for &s in &[2, 6, 10, 14] {
            self.tracks[3].patterns[1].steps[s].active = true;
            self.tracks[3].patterns[1].steps[s].velocity = 114;
        }
        for &s in &[0, 3, 6, 10, 14] {
            self.tracks[6].patterns[1].steps[s].active = true;
            self.tracks[6].patterns[1].steps[s].velocity = 96;
        }
        for &(s, note) in &[(0usize, 36u8), (6, 36), (10, 39), (14, 41)] {
            let st = &mut self.tracks[8].patterns[1].steps[s];
            st.active = true;
            st.note = note;
            st.velocity = 110;
            st.gate_steps = 2;
        }
        for &(s, note) in &[(0usize, 60u8), (6, 63), (12, 67)] {
            let st = &mut self.tracks[14].patterns[1].steps[s];
            st.active = true;
            st.note = note;
            st.velocity = 98;
            st.gate_steps = 3;
        }

        // --- P3 (index 2): Peak-Time Techno ---
        for &s in &[0, 4, 8, 12, 14] {
            self.tracks[0].patterns[2].steps[s].active = true;
            self.tracks[0].patterns[2].steps[s].velocity = 124;
        }
        for &s in &[2, 6, 10, 14] {
            self.tracks[1].patterns[2].steps[s].active = true;
            self.tracks[1].patterns[2].steps[s].velocity = 84;
        }
        for &s in &[4, 12] {
            self.tracks[5].patterns[2].steps[s].active = true;
            self.tracks[5].patterns[2].steps[s].velocity = 118;
        }
        for (s, step) in self.tracks[3].patterns[2]
            .steps
            .iter_mut()
            .enumerate()
            .take(16)
        {
            step.active = true;
            step.velocity = if s % 4 == 2 { 118 } else { 70 };
        }
        for &(s, note) in &[
            (1usize, 36u8),
            (3, 36),
            (5, 36),
            (7, 39),
            (9, 36),
            (11, 36),
            (13, 41),
            (15, 39),
        ] {
            let st = &mut self.tracks[9].patterns[2].steps[s];
            st.active = true;
            st.note = note;
            st.velocity = 112;
            st.gate_steps = 1;
        }

        // --- P4 (index 3): Electro Bounce ---
        for &s in &[0, 6, 10, 13] {
            self.tracks[0].patterns[3].steps[s].active = true;
            self.tracks[0].patterns[3].steps[s].velocity = 122;
        }
        for &s in &[4, 12] {
            self.tracks[2].patterns[3].steps[s].active = true;
            self.tracks[2].patterns[3].steps[s].velocity = 118;
        }
        for &s in &[0, 2, 4, 6, 8, 10, 12, 14] {
            self.tracks[3].patterns[3].steps[s].active = true;
            self.tracks[3].patterns[3].steps[s].velocity = 96;
        }
        for &s in &[3, 11, 15] {
            self.tracks[4].patterns[3].steps[s].active = true;
            self.tracks[4].patterns[3].steps[s].velocity = 104;
        }
        for &(s, note) in &[(0usize, 36u8), (6, 48), (10, 43), (13, 41), (15, 39)] {
            let st = &mut self.tracks[11].patterns[3].steps[s];
            st.active = true;
            st.note = note;
            st.velocity = 108;
            st.gate_steps = 1;
        }

        // --- P5 (index 4): Boom Bap ---
        for &s in &[0, 6, 10] {
            self.tracks[0].patterns[4].steps[s].active = true;
            self.tracks[0].patterns[4].steps[s].velocity = 124;
        }
        for &s in &[4, 12] {
            self.tracks[2].patterns[4].steps[s].active = true;
            self.tracks[2].patterns[4].steps[s].velocity = 118;
        }
        for &s in &[0, 2, 4, 6, 8, 10, 12, 14] {
            self.tracks[3].patterns[4].steps[s].active = true;
            self.tracks[3].patterns[4].steps[s].velocity = if s % 4 == 0 { 98 } else { 72 };
        }
        for &s in &[2, 9, 14] {
            self.tracks[7].patterns[4].steps[s].active = true;
            self.tracks[7].patterns[4].steps[s].velocity = 92;
        }
        for &(s, note) in &[(0usize, 53u8), (8, 56)] {
            let st = &mut self.tracks[12].patterns[4].steps[s];
            st.active = true;
            st.note = note;
            st.velocity = 102;
            st.gate_steps = 4;
        }

        // --- P6 (index 5): Dub Chords & Sub ---
        for &s in &[0, 4, 8, 12] {
            self.tracks[0].patterns[5].steps[s].active = true;
            self.tracks[0].patterns[5].steps[s].velocity = 112;
        }
        for &s in &[2, 6, 10, 14] {
            self.tracks[3].patterns[5].steps[s].active = true;
            self.tracks[3].patterns[5].steps[s].velocity = 86;
        }
        for &s in &[3, 11] {
            self.tracks[4].patterns[5].steps[s].active = true;
            self.tracks[4].patterns[5].steps[s].velocity = 96;
        }
        for &(s, note) in &[(2usize, 60u8), (9, 63), (14, 58)] {
            let st = &mut self.tracks[14].patterns[5].steps[s];
            st.active = true;
            st.note = note;
            st.velocity = 104;
            st.gate_steps = 2;
        }
        for &(s, note) in &[(0usize, 36u8), (8, 39)] {
            let st = &mut self.tracks[8].patterns[5].steps[s];
            st.active = true;
            st.note = note;
            st.velocity = 106;
            st.gate_steps = 4;
        }
    }

    pub fn clear_all_patterns(&mut self) {
        for t in &mut self.tracks {
            for p in &mut t.patterns {
                for st in &mut p.steps {
                    st.active = false;
                    st.plocks.clear();
                    st.ratchets = 1;
                    st.micro_timing = 0;
                }
            }
            t.early_fired_step = None;
        }
    }

    pub fn is_track_audible(&self, track_idx: usize) -> bool {
        let Some(t) = self.tracks.get(track_idx) else {
            return false;
        };
        let any_solo = self.tracks.iter().any(|tr| tr.soloed);
        if any_solo {
            t.soloed
        } else {
            !t.muted
        }
    }

    /// Drops any pending negative-microtiming lookahead marker (`None` = all tracks).
    ///
    /// Call after mutes, pattern switches or length changes so a step fired early for the old
    /// pattern can never suppress a step of the new one.
    pub fn clear_early_fired(&mut self, track_idx: Option<usize>) {
        match track_idx {
            Some(i) => {
                if let Some(t) = self.tracks.get_mut(i) {
                    t.early_fired_step = None;
                }
            }
            None => {
                for t in &mut self.tracks {
                    t.early_fired_step = None;
                }
            }
        }
    }

    pub fn copy_active_pattern(&mut self, track_idx: usize) -> bool {
        if let Some(tr) = self.tracks.get(track_idx) {
            self.pattern_clipboard = Some(tr.active_pattern_data().clone());
            true
        } else {
            false
        }
    }

    pub fn paste_active_pattern(&mut self, track_idx: usize) -> bool {
        let Some(clip) = self.pattern_clipboard.clone() else {
            return false;
        };
        if let Some(tr) = self.tracks.get_mut(track_idx) {
            let p = tr.active_pattern.min(NUM_PATTERNS - 1);
            tr.patterns[p] = clip;
            tr.early_fired_step = None;
            true
        } else {
            false
        }
    }

    pub fn clear_track_active_pattern(&mut self, track_idx: usize) {
        if let Some(tr) = self.tracks.get_mut(track_idx) {
            let pat = tr.active_pattern_data_mut();
            for st in &mut pat.steps {
                st.active = false;
                st.plocks.clear();
                st.ratchets = 1;
                st.micro_timing = 0;
            }
            tr.early_fired_step = None;
        }
    }

    /// Launches pattern `pat_idx` (0..6) on ALL 16 tracks: immediately if stopped,
    /// or quantized to the next bar boundary (`step % 16 == 0`) while playing.
    pub fn queue_global_pattern(&mut self, pat_idx: usize) -> bool {
        let p = pat_idx.min(NUM_PATTERNS - 1);
        if !self.playing {
            self.launch_global_pattern_now(p);
            false
        } else {
            self.pending_global_pattern = Some(p);
            true
        }
    }

    pub fn launch_global_pattern_now(&mut self, pat_idx: usize) {
        let p = pat_idx.min(NUM_PATTERNS - 1);
        for tr in &mut self.tracks {
            tr.active_pattern = p;
            tr.early_fired_step = None;
        }
        self.pending_global_pattern = None;
    }

    /// Rewinds the playhead to step 0. Pending scheduled note-offs are kept and emitted at
    /// offset 0 of the next block (so ratcheted/delayed notes never hang); all other scheduled
    /// events are dropped.
    pub fn reset_playhead(&mut self) {
        self.step_index = 0;
        self.sample_accum = 0.0;
        self.clock_started = false;
        self.host_synced_step = None;
        self.last_host_pos_beats = None;
        self.host_pos_stalled_blocks = 0;
        self.scheduled_events.retain(|e| e.is_note_off());
        for e in &mut self.scheduled_events {
            e.delay_samples = 0;
        }
        for t in &mut self.tracks {
            t.current_step = 0;
            t.step_phase = 0.0;
            t.track_step_counter = 0;
            t.early_fired_step = None;
            t.arp_index = 0;
        }
    }

    /// Immediately releases every sustaining note into the internal DSP and DAW MIDI Out
    /// buffers (offset 0): pending scheduled note-offs (ratchets/delayed notes) are flushed
    /// first, then each track's active note. Used on DAW or manual Stop.
    pub fn stop_active_notes_split(
        &mut self,
        midi_internal: &mut Vec<TimedMidi>,
        midi_daw: &mut Vec<TimedMidi>,
    ) {
        let mut out = MidiSinks {
            internal: midi_internal,
            daw: midi_daw,
        };
        for ev in &self.scheduled_events {
            if ev.is_note_off() {
                out.emit(0, ev.bytes, ev.to_internal, ev.to_daw);
            }
        }
        self.scheduled_events.clear();
        let all_daw = self.midi_out_all_tracks;
        for t in &mut self.tracks {
            if let Some((note, _)) = t.active_note.take() {
                let msg = [0x80 | (t.midi_channel & 0x0F), note, 0];
                let ext = is_external_midi_machine(t.active_machine_id());
                out.emit(0, msg, !ext, ext || all_daw);
            }
        }
    }

    fn next_rand_pct(&mut self) -> u8 {
        self.rng_state = self
            .rng_state
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        ((self.rng_state >> 16) % 100) as u8
    }

    /// Advances the sequencer by `num_samples`, appending sample-stamped MIDI for the internal
    /// engine to `midi_internal` and for the host's MIDI output to `midi_daw`.
    ///
    /// Every appended event has `offset < num_samples` (relative to this block's start) and the
    /// newly appended part of each buffer is sorted by offset. Phase-locks to `host_pos_beats`
    /// (quarter notes) when the DAW transport is running, otherwise runs a free clock that fires
    /// every due step at its exact sample offset. Supports per-track polymetric speeds, arp,
    /// ratchets, microtiming, solo, quantized global pattern launch, p-locks with revert, and
    /// DAW MIDI Out. Never allocates as long as the output buffers have spare capacity.
    #[expect(
        clippy::too_many_arguments,
        reason = "flat audio-callback entry point used by the runtime and tests"
    )]
    pub fn advance_with_host_and_daw_out(
        &mut self,
        num_samples: usize,
        sample_rate: f32,
        defs: &SynthDefinitions,
        erase_active_track: Option<usize>,
        erase_all: bool,
        host_pos_beats: Option<f64>,
        midi_internal: &mut Vec<TimedMidi>,
        midi_daw: &mut Vec<TimedMidi>,
    ) {
        let int_start = midi_internal.len();
        let daw_start = midi_daw.len();
        let ns = u32::try_from(num_samples).unwrap_or(u32::MAX);
        let ctx = StepCtx {
            defs,
            erase_active_track,
            erase_all,
            block_len: ns,
        };
        let mut out = MidiSinks {
            internal: midi_internal,
            daw: midi_daw,
        };

        // 1. Decay LED flashes
        let dt = num_samples as f32 / sample_rate.max(1.0);
        for t in &mut self.tracks {
            t.trigger_flash = (t.trigger_flash - dt * 5.5).max(0.0);
        }

        // 2. Events scheduled in earlier blocks that are due now go out before this block's hits
        self.drain_scheduled(ns, &mut out);

        if self.playing {
            self.advance_clock(&ctx, sample_rate, host_pos_beats, &mut out);
        } else {
            self.clock_started = false;
        }

        // 3. Sub-step events scheduled during this block that still fall inside it
        self.drain_scheduled(ns, &mut out);

        // 4. Release expiring note gates at their exact offsets, rebase the rest
        let all_daw = self.midi_out_all_tracks;
        for t in &mut self.tracks {
            if let Some((note, due)) = t.active_note {
                if due < ns {
                    let msg = [0x80 | (t.midi_channel & 0x0F), note, 0];
                    let ext = is_external_midi_machine(t.active_machine_id());
                    out.emit(due, msg, !ext, ext || all_daw);
                    t.active_note = None;
                } else {
                    t.active_note = Some((note, due - ns));
                }
            }
        }

        // 5. Rebase still-pending scheduled events onto the next block
        for ev in &mut self.scheduled_events {
            ev.delay_samples = ev.delay_samples.saturating_sub(ns);
        }

        sort_timed_midi(&mut out.internal[int_start..]);
        sort_timed_midi(&mut out.daw[daw_start..]);
    }

    /// Emits (in due-time order, stable for equal times) every scheduled event due in this block.
    fn drain_scheduled(&mut self, ns: u32, out: &mut MidiSinks) {
        if self.scheduled_events.is_empty() {
            return;
        }
        insertion_sort_by_key(&mut self.scheduled_events, |e| e.delay_samples);
        let due = self
            .scheduled_events
            .iter()
            .take_while(|e| e.delay_samples < ns)
            .count();
        for i in 0..due {
            let ev = self.scheduled_events[i];
            out.emit(ev.delay_samples, ev.bytes, ev.to_internal, ev.to_daw);
            if ev.is_note_on {
                if let Some(t) = self.tracks.get_mut(ev.track_idx) {
                    t.trigger_flash = 1.0;
                }
            }
        }
        self.scheduled_events.drain(..due);
    }

    fn advance_clock(
        &mut self,
        ctx: &StepCtx,
        sample_rate: f32,
        host_pos_beats: Option<f64>,
        out: &mut MidiSinks,
    ) {
        let ns = ctx.block_len;
        let block = ns as f64;
        let bpm = if self.bpm.is_finite() {
            self.bpm.clamp(30.0, 300.0) as f64
        } else {
            120.0
        };
        let sr = if sample_rate.is_finite() {
            sample_rate.max(1.0) as f64
        } else {
            44_100.0
        };
        let base_samples_per_step = (sr * 60.0 / bpm / 4.0).max(1.0);
        let samples_per_step = base_samples_per_step as u32;
        let swing_ratio = (self.shuffle.clamp(0.0, 100.0) as f64 / 100.0) * 0.33;
        let delta_steps = block / base_samples_per_step;
        let to_offset = |samples: f64| -> u32 {
            if ns == 0 {
                0
            } else {
                (samples.max(0.0) as u32).min(ns - 1)
            }
        };

        // Host-synced mode: phase-lock to the DAW's beat position
        if let Some(pos_beats) = host_pos_beats.filter(|b| b.is_finite()) {
            // Count-in / pre-roll: the host is playing but has not reached beat 0 yet. Wait in
            // silence (no free-running fallback) so step 1 lands exactly on the downbeat.
            if (pos_beats * 4.0) + delta_steps <= 0.0 {
                self.host_synced_step = None;
                self.last_host_pos_beats = Some(pos_beats);
                self.host_pos_stalled_blocks = 0;
                return;
            }
            if let Some(prev_b) = self.last_host_pos_beats {
                if (pos_beats - prev_b).abs() < 1e-9 {
                    self.host_pos_stalled_blocks = self.host_pos_stalled_blocks.saturating_add(1);
                } else {
                    self.host_pos_stalled_blocks = 0;
                }
            } else {
                self.host_pos_stalled_blocks = 0;
            }
            self.last_host_pos_beats = Some(pos_beats);

            if self.host_pos_stalled_blocks <= 2 {
                let step_start_f = pos_beats * 4.0;
                let step_end_f = step_start_f + delta_steps;
                let onset = |s: u64| -> f64 {
                    if s.is_multiple_of(2) {
                        s as f64
                    } else {
                        (s as f64) + swing_ratio
                    }
                };

                let needs_resync = match self.host_synced_step {
                    None => true,
                    Some(last_s) => {
                        let last_pos = onset(last_s);
                        step_start_f + 0.05 < last_pos || step_start_f > last_pos + 4.0
                    }
                };

                if needs_resync {
                    let cand = step_start_f.floor().max(0.0) as u64;
                    let cand_onset = onset(cand);
                    // Resync polymetric track counters on DAW loop/seek
                    for t in &mut self.tracks {
                        if t.speed != TrackSpeed::Normal {
                            let mult = t.speed.multiplier();
                            t.step_phase = step_start_f * mult;
                            t.track_step_counter = t.step_phase.floor().max(0.0) as u64;
                        }
                    }
                    if cand_onset >= step_start_f - 0.15 && cand_onset < step_end_f + 1e-6 {
                        self.step_index = cand as usize;
                        let off = to_offset((cand_onset - step_start_f) * base_samples_per_step);
                        self.trigger_global_step(ctx, samples_per_step, off, out);
                        self.host_synced_step = Some(cand);
                    } else if cand > 0 && step_start_f < cand_onset {
                        self.host_synced_step = Some(cand - 1);
                    } else {
                        self.host_synced_step = Some(cand);
                    }
                }

                if let Some(mut last_s) = self.host_synced_step {
                    let mut next_s = last_s.saturating_add(1);
                    let mut guard = 0;
                    while onset(next_s) < step_end_f - 1e-9 && guard < MAX_STEPS_PER_BLOCK {
                        self.step_index = next_s as usize;
                        let off = to_offset((onset(next_s) - step_start_f) * base_samples_per_step);
                        self.trigger_global_step(ctx, samples_per_step, off, out);
                        last_s = next_s;
                        next_s = next_s.saturating_add(1);
                        guard += 1;
                    }
                    self.host_synced_step = Some(last_s);
                }

                self.advance_polymetric_tracks(
                    ctx,
                    base_samples_per_step,
                    delta_steps,
                    Some((step_start_f, step_end_f)),
                    out,
                );
                return;
            }
        }

        // Free-running clock: fire every step whose start falls inside this block, at its offset
        if !self.clock_started {
            self.clock_started = true;
            self.sample_accum = 0.0;
            self.trigger_global_step(ctx, samples_per_step, 0, out);
        }
        let mut consumed = 0.0f64;
        let mut guard = 0;
        loop {
            // Even steps are lengthened and odd steps shortened by shuffle (recomputed per step)
            let step_duration = if self.step_index.is_multiple_of(2) {
                base_samples_per_step * (1.0 + swing_ratio)
            } else {
                base_samples_per_step * (1.0 - swing_ratio)
            };
            let until_next = (step_duration - self.sample_accum).max(0.0);
            if consumed + until_next < block && guard < MAX_STEPS_PER_BLOCK {
                consumed += until_next;
                self.sample_accum = 0.0;
                self.step_index = self.step_index.wrapping_add(1);
                self.trigger_global_step(ctx, samples_per_step, to_offset(consumed), out);
                guard += 1;
            } else {
                self.sample_accum += block - consumed;
                break;
            }
        }

        self.advance_polymetric_tracks(ctx, base_samples_per_step, delta_steps, None, out);
    }

    /// Advances tracks whose speed is not 1x. `host_steps` is the block's `(start, end)` position
    /// in global 16th-note steps when locked to the DAW.
    fn advance_polymetric_tracks(
        &mut self,
        ctx: &StepCtx,
        base_samples_per_step: f64,
        delta_steps: f64,
        host_steps: Option<(f64, f64)>,
        out: &mut MidiSinks,
    ) {
        let ns = ctx.block_len;
        for ti in 0..self.tracks.len() {
            let speed = self.tracks[ti].speed;
            if speed == TrackSpeed::Normal {
                continue;
            }
            let mult = speed.multiplier();
            let track_samples = (base_samples_per_step / mult).max(64.0) as u32;
            let (phase_start, phase_end) = match host_steps {
                Some((hs, he)) => (hs * mult, he * mult),
                None => {
                    let p = self.tracks[ti].step_phase;
                    (p, p + delta_steps * mult)
                }
            };
            self.tracks[ti].step_phase = phase_end;
            let span = (phase_end - phase_start).max(1e-12);
            let mut guard = 0;
            while (self.tracks[ti].track_step_counter as f64) < phase_end
                && guard < MAX_STEPS_PER_BLOCK
            {
                let s = self.tracks[ti].track_step_counter;
                self.tracks[ti].track_step_counter += 1;
                let frac = ((s as f64 - phase_start) / span).clamp(0.0, 1.0);
                let off = if ns == 0 {
                    0
                } else {
                    ((frac * ns as f64) as u32).min(ns - 1)
                };
                self.trigger_track_step(ctx, ti, s as usize, track_samples, off, out);
                guard += 1;
            }
        }
    }

    fn trigger_global_step(
        &mut self,
        ctx: &StepCtx,
        samples_per_step: u32,
        offset: u32,
        out: &mut MidiSinks,
    ) {
        let global_step = self.step_index;
        // Quantized Global Pattern Launch at bar boundary (every 16 steps)
        if let Some(pending_p) = self.pending_global_pattern {
            if global_step.is_multiple_of(16) {
                self.launch_global_pattern_now(pending_p);
            }
        }
        for ti in 0..self.tracks.len() {
            if self.tracks[ti].speed != TrackSpeed::Normal {
                continue;
            }
            self.trigger_track_step(ctx, ti, global_step, samples_per_step, offset, out);
        }
    }

    fn next_arp_note(&mut self, ti: usize, root_note: u8) -> u8 {
        let tr = &mut self.tracks[ti];
        let cfg = tr.arp;
        let mut pool = std::mem::take(&mut tr.arp_pool);
        fill_arp_pool(&mut pool, root_note, &tr.held_arp_notes, cfg);
        let note = if pool.is_empty() {
            root_note
        } else {
            let len = pool.len();
            let idx = tr.arp_index;
            tr.arp_index = idx.wrapping_add(1);
            match cfg.direction {
                ArpDirection::Up => pool[idx % len],
                ArpDirection::Down => pool[len - 1 - (idx % len)],
                ArpDirection::UpDown => {
                    if len <= 1 {
                        pool[0]
                    } else {
                        let cycle = (len - 1) * 2;
                        let pos = idx % cycle;
                        if pos < len {
                            pool[pos]
                        } else {
                            pool[cycle - pos]
                        }
                    }
                }
                ArpDirection::Random => {
                    let r = (self.next_rand_pct() as usize) % len;
                    pool[r]
                }
            }
        };
        self.tracks[ti].arp_pool = pool;
        note
    }

    fn trigger_track_step(
        &mut self,
        ctx: &StepCtx,
        ti: usize,
        track_step: usize,
        samples_per_step: u32,
        offset: u32,
        out: &mut MidiSinks,
    ) {
        let tr = &mut self.tracks[ti];
        if tr.patterns.is_empty() {
            return;
        }
        let pat_idx = tr.active_pattern.min(tr.patterns.len() - 1);
        let pat_len = tr.patterns[pat_idx].steps.len();
        if pat_len == 0 {
            return;
        }
        let len = tr.patterns[pat_idx].length.clamp(1, MAX_STEPS).min(pat_len);
        let local_step = track_step % len;
        tr.current_step = local_step;
        // The lookahead marker only ever applies to the immediately following trigger.
        let early = tr.early_fired_step.take();

        // Real-time FUNC5 erase
        if ctx.erase_all || ctx.erase_active_track == Some(ti) {
            let st = &mut tr.patterns[pat_idx].steps[local_step];
            st.active = false;
            st.plocks.clear();
            return;
        }

        if !self.is_track_audible(ti) {
            return;
        }

        // Lookahead early microtiming: if NEXT step has negative micro_timing, schedule it early now!
        let next_local = (local_step + 1) % len;
        let next = &self.tracks[ti].patterns[pat_idx].steps[next_local];
        if next.active && next.micro_timing < 0 {
            let hit = HitSpec::from_step(next, (pat_idx, next_local));
            let early_frac = (1.0 + (next.micro_timing as f64 / 100.0)).clamp(0.50, 0.99);
            let delay = (samples_per_step as f64 * early_frac).round() as u32;
            self.tracks[ti].early_fired_step = Some((pat_idx, next_local));
            self.emit_step_hits(
                ctx,
                ti,
                track_step.wrapping_add(1),
                hit,
                delay,
                samples_per_step,
                offset,
                out,
            );
        }

        // If current step was already fired early by previous step's lookahead, skip duplicate!
        if early == Some((pat_idx, local_step)) {
            return;
        }

        let tr = &self.tracks[ti];
        let st = &tr.patterns[pat_idx].steps[local_step];
        let has_held_arp = tr.mode == TrackPlayMode::Arp && !tr.held_arp_notes.is_empty();
        if !st.active && !has_held_arp {
            return;
        }

        let (hit, micro) = if st.active {
            (
                HitSpec::from_step(st, (pat_idx, local_step)),
                st.micro_timing,
            )
        } else {
            (
                HitSpec {
                    note: tr.held_arp_notes[0],
                    velocity: 110,
                    gate_steps: 1,
                    probability: 100,
                    ratchets: 1,
                    plock_src: None,
                },
                0,
            )
        };

        let delay = if micro > 0 {
            let frac = (micro as f64 / 100.0).clamp(0.0, 0.48);
            (samples_per_step as f64 * frac).round() as u32
        } else {
            0
        };

        self.emit_step_hits(
            ctx,
            ti,
            track_step,
            hit,
            delay,
            samples_per_step,
            offset,
            out,
        );
    }

    /// Sends `msg` at `at` samples from the block start: emitted now when inside this block,
    /// otherwise queued in `scheduled_events`.
    fn send_at(
        &mut self,
        ctx: &StepCtx,
        at: u32,
        msg: [u8; 3],
        route: Route,
        is_note_on: bool,
        out: &mut MidiSinks,
    ) {
        if at < ctx.block_len {
            out.emit(at, msg, route.to_int, route.to_daw);
            if is_note_on {
                self.tracks[route.track].trigger_flash = 1.0;
            }
        } else {
            self.scheduled_events.push(ScheduledMidiEvent {
                delay_samples: at,
                bytes: msg,
                len: 3,
                to_internal: route.to_int,
                to_daw: route.to_daw,
                track_idx: route.track,
                is_note_on,
            });
        }
    }

    /// Drum hits are one-shots inside the engine, as on the hardware, so they get no note-off
    /// there. MIDI sent to the host still needs one, or recorded clips and downstream instruments
    /// are left with hanging notes: send it to the DAW output only.
    fn release_drum_on_daw(
        &mut self,
        ctx: &StepCtx,
        at: u32,
        note: u8,
        route: Route,
        out: &mut MidiSinks,
    ) {
        if route.to_daw {
            let daw_only = Route {
                to_int: false,
                ..route
            };
            self.send_at(ctx, at, [0x80 | route.ch, note, 0], daw_only, false, out);
        }
    }

    /// Releases the track's sustaining note no later than `at` (its own gate end if earlier).
    fn release_active_note(&mut self, ctx: &StepCtx, at: u32, route: Route, out: &mut MidiSinks) {
        if let Some((prev_note, due)) = self.tracks[route.track].active_note.take() {
            self.send_at(
                ctx,
                due.min(at),
                [0x80 | route.ch, prev_note, 0],
                route,
                false,
                out,
            );
        }
    }

    /// Sends parameter-lock / automation CCs for a hit at `at`, and reverts parameters that were
    /// locked or modulated on the previous hit but are not on this one back to the base value.
    fn apply_param_locks(
        &mut self,
        ctx: &StepCtx,
        track_step: usize,
        plock_src: Option<(usize, usize)>,
        at: u32,
        route: Route,
        out: &mut MidiSinks,
    ) {
        let ti = route.track;
        let Some(mdef) = ctx.defs.machine_by_id(self.tracks[ti].active_machine_id()) else {
            return;
        };
        let is_active_auto = |a: &ParamAutomation| a.mode != ParamAutoMode::Fixed && a.amount != 0;
        let tr = &self.tracks[ti];
        let lock_src = plock_src.filter(|&(p, s)| {
            tr.patterns
                .get(p)
                .and_then(|pt| pt.steps.get(s))
                .is_some_and(|st| !st.plocks.is_empty())
        });
        let has_auto = tr.param_auto.values().any(is_active_auto);
        if lock_src.is_none() && !has_auto && tr.plock_dirty == 0 {
            return;
        }
        let base_cc = tr.base_cc;
        let mut dirty = tr.plock_dirty;
        for (pidx, pdef) in mdef.parameters.iter().enumerate() {
            let tr = &self.tracks[ti];
            let plock =
                lock_src.and_then(|(p, s)| tr.patterns[p].steps[s].plocks.get(&pidx).copied());
            let auto = tr.param_auto.get(&pidx).copied().filter(is_active_auto);
            let bit = if pidx < 64 { 1u64 << pidx } else { 0 };
            if plock.is_none() && auto.is_none() && dirty & bit == 0 {
                continue;
            }
            let max_v = pdef.max_value();
            let base_val = tr.param_values.get(pidx).copied().unwrap_or(pdef.def);
            let value = plock.unwrap_or(base_val);
            let delta = match auto {
                Some(a) => {
                    let scale = (max_v as f32 / 127.0).max(1.0);
                    match a.mode {
                        ParamAutoMode::Fixed => 0,
                        ParamAutoMode::Lfo => {
                            let period = a.period_steps.max(1) as f32;
                            let phase = ((track_step as f32) * (a.speed.max(1) as f32) / period)
                                * std::f32::consts::TAU;
                            (phase.sin() * (a.amount as f32) * scale).round() as i32
                        }
                        ParamAutoMode::Random => {
                            let r = (self.next_rand_pct() as f32 / 50.0) - 1.0;
                            (r * (a.amount as f32) * scale).round() as i32
                        }
                    }
                }
                None => 0,
            };
            let final_val = value.saturating_add(delta).clamp(0, max_v);
            if plock.is_some() || auto.is_some() {
                dirty |= bit;
            } else {
                dirty &= !bit;
            }
            let msg = [
                0xB0 | route.ch,
                param_cc(base_cc, pdef.ctrl),
                pdef.to_midi_cc7(final_val),
            ];
            self.send_at(ctx, at, msg, route, false, out);
        }
        self.tracks[ti].plock_dirty = dirty;
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "internal hot-path helper; bundling would only add indirection"
    )]
    fn emit_step_hits(
        &mut self,
        ctx: &StepCtx,
        ti: usize,
        track_step: usize,
        hit: HitSpec,
        initial_delay: u32,
        samples_per_step: u32,
        offset: u32,
        out: &mut MidiSinks,
    ) {
        if hit.probability < 100 && self.next_rand_pct() >= hit.probability {
            return;
        }

        let tr = &self.tracks[ti];
        let is_ext = is_external_midi_machine(tr.active_machine_id());
        let route = Route {
            track: ti,
            ch: tr.midi_channel & 0x0F,
            to_int: !is_ext,
            to_daw: is_ext || self.midi_out_all_tracks,
        };
        let is_drum = tr.is_drum;
        let is_arp = tr.mode == TrackPlayMode::Arp;
        let drum_note = tr.drum_note;
        let arp_gate = tr.arp.gate_pct;
        let start = offset.saturating_add(initial_delay);

        // Apply parameter locks + live LFO/Random parameter automation (and revert old locks)
        self.apply_param_locks(ctx, track_step, hit.plock_src, start, route, out);

        let note = if is_drum {
            drum_note
        } else if is_arp {
            self.next_arp_note(ti, hit.note)
        } else {
            hit.note
        }
        .min(127);

        let vel = hit.velocity.clamp(1, 127);
        let ratchets = hit.ratchets.clamp(1, 8);
        let gate_pct: u64 = if is_arp {
            arp_gate.clamp(15, 100) as u64
        } else {
            75
        };
        let gate_samples = ((samples_per_step as u64 * hit.gate_steps.max(1) as u64 * gate_pct)
            / 100)
            .clamp(256, u32::MAX as u64) as u32;
        let ch = route.ch;

        if ratchets == 1 {
            if initial_delay == 0 && !is_drum {
                self.release_active_note(ctx, start, route, out);
            }
            self.send_at(ctx, start, [0x90 | ch, note, vel], route, true, out);
            if is_drum {
                self.release_drum_on_daw(ctx, start.saturating_add(gate_samples), note, route, out);
            } else {
                if initial_delay == 0 {
                    self.tracks[ti].active_note = Some((note, start.saturating_add(gate_samples)));
                } else {
                    // Delayed hit (positive microtiming or early lookahead): note-off is scheduled
                    self.send_at(
                        ctx,
                        start.saturating_add(gate_samples),
                        [0x80 | ch, note, 0],
                        route,
                        false,
                        out,
                    );
                }
            }
        } else {
            // Multi-hit Ratchets (2..=8 evenly spaced retriggers across the step)
            let sub_step = (samples_per_step / ratchets as u32).max(128);
            let sub_gate = ((sub_step * 70) / 100).max(96);
            for r in 0..ratchets {
                let r_note = if !is_drum && is_arp && r > 0 {
                    self.next_arp_note(ti, hit.note).min(127)
                } else {
                    note
                };
                let onset_rel = initial_delay.saturating_add(sub_step.saturating_mul(r as u32));
                let at = offset.saturating_add(onset_rel);
                if onset_rel == 0 && !is_drum {
                    self.release_active_note(ctx, at, route, out);
                }
                self.send_at(ctx, at, [0x90 | ch, r_note, vel], route, true, out);
                if is_drum {
                    self.release_drum_on_daw(ctx, at.saturating_add(sub_gate), r_note, route, out);
                } else {
                    self.send_at(
                        ctx,
                        at.saturating_add(sub_gate),
                        [0x80 | ch, r_note, 0],
                        route,
                        false,
                        out,
                    );
                }
            }
        }
    }
}

/// MIDI routing of one track's hit.
#[derive(Clone, Copy)]
struct Route {
    track: usize,
    ch: u8,
    to_int: bool,
    to_daw: bool,
}

/// CC number for a machine parameter: the track's base CC plus the parameter's controller
/// offset, clamped to the valid 0..=127 range.
pub fn param_cc(base_cc: u8, ctrl: u8) -> u8 {
    (base_cc as u16 + ctrl as u16).min(127) as u8
}

/// Fills `pool` (cleared first, never reallocated when it has capacity) with the arp note pool.
fn fill_arp_pool(pool: &mut Vec<u8>, root_note: u8, held: &[u8], cfg: ArpConfig) {
    pool.clear();
    if !held.is_empty() {
        pool.extend_from_slice(held);
        pool.sort_unstable();
        pool.dedup();
    } else {
        let count = cfg.steps.clamp(1, 8) as i32;
        let dist = cfg.interval.clamp(-12, 12) as i32;
        for i in 0..count {
            pool.push((root_note as i32 + i * dist).clamp(0, 127) as u8);
        }
    }
    let octs = cfg.octaves.clamp(1, 4);
    let orig_len = pool.len();
    for o in 1..octs {
        for i in 0..orig_len {
            let shifted = (pool[i] as i32 + (o as i32) * 12).clamp(0, 127) as u8;
            pool.push(shifted);
        }
    }
}

/// Stable in-place insertion sort (allocation-free).
fn insertion_sort_by_key<T: Copy, K: Ord>(v: &mut [T], key: impl Fn(&T) -> K) {
    for i in 1..v.len() {
        let cur = v[i];
        let k = key(&cur);
        let mut j = i;
        while j > 0 && key(&v[j - 1]) > k {
            v[j] = v[j - 1];
            j -= 1;
        }
        v[j] = cur;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defs() -> SynthDefinitions {
        SynthDefinitions::load_embedded()
    }

    /// A stopped sequencer with every pattern cleared, no automation, no shuffle.
    fn blank(defs: &SynthDefinitions) -> Sequencer {
        let mut seq = Sequencer::new(defs);
        seq.clear_all_patterns();
        seq.shuffle = 0.0;
        seq.midi_out_all_tracks = false;
        for t in &mut seq.tracks {
            t.param_auto.clear();
            t.speed = TrackSpeed::Normal;
            t.mode = TrackPlayMode::Normal;
            t.muted = false;
            t.soloed = false;
            t.active_pattern = 0;
            for p in &mut t.patterns {
                p.length = 16;
                for st in &mut p.steps {
                    st.probability = 100;
                    st.gate_steps = 1;
                }
            }
        }
        seq
    }

    fn activate_all_steps(seq: &mut Sequencer, ti: usize) {
        for st in &mut seq.tracks[ti].patterns[0].steps {
            st.active = true;
        }
    }

    fn first_melodic_track(seq: &Sequencer) -> usize {
        seq.tracks
            .iter()
            .position(|t| !t.is_drum && !is_external_midi_machine(t.active_machine_id()))
            .expect("a melodic track")
    }

    /// Runs the sequencer for `blocks` blocks of `bs` samples and returns every internal event
    /// with its absolute sample time, checking per-block offset bounds and ordering on the way.
    fn run_blocks(
        seq: &mut Sequencer,
        defs: &SynthDefinitions,
        sr: f32,
        bs: usize,
        blocks: usize,
    ) -> Vec<(u64, TimedMidi)> {
        let mut all = Vec::new();
        let mut int_m = Vec::with_capacity(8192);
        let mut daw_m = Vec::with_capacity(8192);
        for b in 0..blocks {
            int_m.clear();
            daw_m.clear();
            seq.advance_with_host_and_daw_out(
                bs, sr, defs, None, false, None, &mut int_m, &mut daw_m,
            );
            for w in int_m.windows(2) {
                assert!(
                    w[0].offset <= w[1].offset,
                    "block {b}: events out of order: {int_m:?}"
                );
            }
            for ev in &int_m {
                assert!(
                    (ev.offset as usize) < bs,
                    "block {b}: offset {} >= block {bs}",
                    ev.offset
                );
                all.push(((b * bs) as u64 + ev.offset as u64, *ev));
            }
        }
        all
    }

    fn note_on_times(events: &[(u64, TimedMidi)], ch: u8, note: u8) -> Vec<u64> {
        events
            .iter()
            .filter(|(_, e)| e.bytes[0] == 0x90 | ch && e.bytes[1] == note && e.bytes[2] > 0)
            .map(|(t, _)| *t)
            .collect()
    }

    #[test]
    fn free_clock_fires_exact_step_count_for_all_block_sizes() {
        let defs = defs();
        let sr = 48_000.0;
        // 300 BPM sixteenths at 48 kHz = 2400 samples per step
        let step = 2400u64;
        let mut bs = 64usize;
        while bs <= 8192 {
            let mut seq = blank(&defs);
            seq.bpm = 300.0;
            activate_all_steps(&mut seq, 0);
            seq.playing = true;
            seq.reset_playhead();
            let blocks = 96_000usize.div_ceil(bs);
            let total = (blocks * bs) as u64;
            let ev = run_blocks(&mut seq, &defs, sr, bs, blocks);
            let tr = &seq.tracks[0];
            let times = note_on_times(&ev, tr.midi_channel & 0x0F, tr.drum_note);
            let expected = total.div_ceil(step) as usize;
            assert_eq!(
                times.len(),
                expected,
                "block size {bs}: wrong number of steps"
            );
            for (k, t) in times.iter().enumerate() {
                assert_eq!(
                    *t,
                    k as u64 * step,
                    "block size {bs}: step {k} fired at wrong sample"
                );
            }
            bs *= 2;
        }
    }

    #[test]
    fn free_clock_never_double_fires_at_120_bpm_with_480_sample_blocks() {
        let defs = defs();
        let mut seq = blank(&defs);
        seq.bpm = 120.0;
        activate_all_steps(&mut seq, 0);
        seq.playing = true;
        seq.reset_playhead();
        // 10 s; one step = 6000 samples
        let ev = run_blocks(&mut seq, &defs, 48_000.0, 480, 1000);
        let tr = &seq.tracks[0];
        let times = note_on_times(&ev, tr.midi_channel & 0x0F, tr.drum_note);
        assert_eq!(times.len(), 80);
        for w in times.windows(2) {
            assert_eq!(
                w[1] - w[0],
                6000,
                "steps must be exactly one step apart: {times:?}"
            );
        }
    }

    #[test]
    fn swing_is_applied_per_step_parity() {
        let defs = defs();
        let mut seq = blank(&defs);
        seq.bpm = 120.0;
        seq.shuffle = 100.0;
        activate_all_steps(&mut seq, 0);
        seq.playing = true;
        seq.reset_playhead();
        let ev = run_blocks(&mut seq, &defs, 48_000.0, 512, 200);
        let tr = &seq.tracks[0];
        let times = note_on_times(&ev, tr.midi_channel & 0x0F, tr.drum_note);
        assert!(times.len() > 8);
        for (k, w) in times.windows(2).enumerate() {
            let d = (w[1] - w[0]) as f64;
            let expected = if k % 2 == 0 {
                6000.0 * 1.33
            } else {
                6000.0 * 0.67
            };
            assert!(
                (d - expected).abs() <= 2.0,
                "interval {k} = {d}, expected {expected}"
            );
        }
    }

    /// Checks that, for `ch`, no note is switched on while it is already sounding (so a note-off
    /// at the same sample as the retrigger must be ordered first). Returns the note-on count.
    fn assert_no_overlapping_retriggers(ev: &[(u64, TimedMidi)], ch: u8) -> usize {
        let mut sounding = [false; 128];
        let mut ons = 0;
        for (t, e) in ev {
            if e.bytes[0] & 0x0F != ch {
                continue;
            }
            match e.bytes[0] & 0xF0 {
                0x90 if e.bytes[2] > 0 => {
                    let n = e.bytes[1] as usize;
                    assert!(!sounding[n], "note {n} retriggered while sounding at {t}");
                    sounding[n] = true;
                    ons += 1;
                }
                0x80 => sounding[e.bytes[1] as usize] = false,
                _ => {}
            }
        }
        ons
    }

    #[test]
    fn scheduled_ratchets_and_microtiming_come_out_in_time_order() {
        let defs = defs();
        let mut seq = blank(&defs);
        seq.bpm = 137.0;
        let mel = first_melodic_track(&seq);
        for (s, st) in seq.tracks[mel].patterns[0].steps.iter_mut().enumerate() {
            st.active = true;
            st.note = 36 + s as u8; // distinct per step: overlaps between steps are legal
            st.ratchets = [1, 3, 2, 4][s % 4];
            st.micro_timing = [0, 20, -30, 45][s % 4];
            st.gate_steps = 2;
        }
        for (s, st) in seq.tracks[0].patterns[0].steps.iter_mut().enumerate() {
            st.active = s % 2 == 0;
            st.ratchets = 3;
            st.micro_timing = 15;
        }
        seq.playing = true;
        seq.reset_playhead();
        // Odd block size so scheduled events straddle block boundaries
        let ev = run_blocks(&mut seq, &defs, 44_100.0, 97, 3000);
        for w in ev.windows(2) {
            assert!(
                w[0].0 <= w[1].0,
                "absolute times went backwards: {:?} then {:?}",
                w[0],
                w[1]
            );
        }
        let ons = assert_no_overlapping_retriggers(&ev, seq.tracks[mel].midi_channel & 0x0F);
        assert!(ons > 100, "expected many melodic hits, got {ons}");
    }

    #[test]
    fn legato_retrigger_of_same_note_sends_note_off_first() {
        let defs = defs();
        let mut seq = blank(&defs);
        let mel = first_melodic_track(&seq);
        for st in &mut seq.tracks[mel].patterns[0].steps {
            st.active = true;
            st.note = 60;
            st.gate_steps = 4; // gate longer than a step: release happens exactly at the next hit
        }
        seq.playing = true;
        seq.reset_playhead();
        let ev = run_blocks(&mut seq, &defs, 48_000.0, 333, 600);
        let ons = assert_no_overlapping_retriggers(&ev, seq.tracks[mel].midi_channel & 0x0F);
        assert!(ons >= 30, "expected a hit per step, got {ons}");
    }

    #[test]
    fn param_locks_revert_to_base_value_on_next_unlocked_hit() {
        let defs = defs();
        let mut seq = blank(&defs);
        seq.bpm = 120.0;
        let ti = 0;
        let mdef = defs
            .machine_by_id(seq.tracks[ti].active_machine_id())
            .expect("machine")
            .clone();
        let pdef = &mdef.parameters[0];
        let base = seq.tracks[ti].param_values[0];
        let locked = if base > pdef.max_value() / 2 {
            0
        } else {
            pdef.max_value()
        };
        assert_ne!(pdef.to_midi_cc7(base), pdef.to_midi_cc7(locked));
        let steps = &mut seq.tracks[ti].patterns[0].steps;
        steps[0].active = true;
        steps[0].plocks.insert(0, locked);
        steps[1].active = true;
        steps[2].active = true;
        seq.playing = true;
        seq.reset_playhead();
        // 3 steps of 6000 samples
        let ev = run_blocks(&mut seq, &defs, 48_000.0, 500, 36);
        let ch = seq.tracks[ti].midi_channel & 0x0F;
        let cc = param_cc(seq.tracks[ti].base_cc, pdef.ctrl);
        let ccs: Vec<(u64, u8)> = ev
            .iter()
            .filter(|(_, e)| e.bytes[0] == 0xB0 | ch && e.bytes[1] == cc)
            .map(|(t, e)| (*t, e.bytes[2]))
            .collect();
        assert_eq!(
            ccs,
            vec![
                (0, pdef.to_midi_cc7(locked)),
                (6000, pdef.to_midi_cc7(base))
            ],
            "locked value on step 1, revert on step 2, nothing on step 3"
        );
        assert_eq!(seq.tracks[ti].plock_dirty, 0);
    }

    #[test]
    fn clearing_locks_on_machine_change_drops_plocks_automation_and_dirty_bits() {
        let defs = defs();
        let mut seq = blank(&defs);
        let tr = &mut seq.tracks[0];
        tr.patterns[1].steps[3].plocks.insert(2, 100);
        tr.param_auto.insert(
            1,
            ParamAutomation {
                mode: ParamAutoMode::Lfo,
                amount: 10,
                ..Default::default()
            },
        );
        tr.plock_dirty = 0b101;
        tr.clear_param_locks_and_automation();
        assert!(tr
            .patterns
            .iter()
            .all(|p| p.steps.iter().all(|s| s.plocks.is_empty())));
        assert!(tr.param_auto.is_empty());
        assert_eq!(tr.plock_dirty, 0);
    }

    #[test]
    fn stop_flushes_scheduled_and_sustaining_note_offs() {
        let defs = defs();
        let mut seq = blank(&defs);
        seq.midi_out_all_tracks = true;
        let mel = first_melodic_track(&seq);
        let st = &mut seq.tracks[mel].patterns[0].steps[0];
        st.active = true;
        st.note = 60;
        st.gate_steps = 16;
        let st1 = &mut seq.tracks[mel].patterns[0].steps[1];
        st1.active = true;
        st1.note = 62;
        st1.micro_timing = 40; // delayed hit: its note-off is scheduled, not sustained
        seq.playing = true;
        seq.reset_playhead();
        // Step 2 starts at 6000, its hit lands at 8400, its note-off at 12900: stop at 9216
        let _ = run_blocks(&mut seq, &defs, 48_000.0, 512, 18);
        assert!(seq.tracks[mel].active_note.is_some());
        assert!(seq.scheduled_events.iter().any(|e| e.is_note_off()));
        let mut int_m = Vec::with_capacity(64);
        let mut daw_m = Vec::with_capacity(64);
        seq.playing = false;
        seq.stop_active_notes_split(&mut int_m, &mut daw_m);
        let ch = seq.tracks[mel].midi_channel & 0x0F;
        for buf in [&int_m, &daw_m] {
            assert!(buf.iter().any(|e| e.bytes == [0x80 | ch, 60, 0]), "{buf:?}");
            assert!(buf.iter().any(|e| e.bytes == [0x80 | ch, 62, 0]), "{buf:?}");
            assert!(buf.iter().all(|e| e.offset == 0));
        }
        assert!(seq.scheduled_events.is_empty());
        assert!(seq.tracks.iter().all(|t| t.active_note.is_none()));
    }

    #[test]
    fn sanitize_clamps_hostile_values() {
        let defs = defs();
        let mut seq = Sequencer::new(&defs);
        seq.bpm = f32::NAN;
        seq.shuffle = 1e9;
        seq.tracks[0].active_pattern = 999;
        seq.tracks[0].machine_idx = 999;
        seq.tracks[0].midi_channel = 200;
        seq.tracks[0].patterns[0].length = 10_000;
        seq.tracks[0].patterns[0].steps[0].ratchets = 0;
        seq.tracks[0].patterns[0].steps[0].note = 255;
        seq.tracks[0].patterns[0].steps[0]
            .plocks
            .insert(10_000, 99_999);
        seq.tracks.truncate(3);
        seq.sanitize();
        assert_eq!(seq.tracks.len(), NUM_TRACKS);
        assert!(seq.bpm.is_finite() && (30.0..=300.0).contains(&seq.bpm));
        assert!((0.0..=100.0).contains(&seq.shuffle));
        let t = &seq.tracks[0];
        assert!(t.active_pattern < t.patterns.len());
        assert!(t.machine_idx < t.available_machines.len());
        assert!(t.midi_channel <= 15);
        assert!(t.patterns[0].length <= MAX_STEPS);
        let st = &t.patterns[0].steps[0];
        assert_eq!(st.ratchets, 1);
        assert_eq!(st.note, 127);
        assert!(st.plocks.is_empty());
    }
}

#[cfg(test)]
mod feature_tests;
