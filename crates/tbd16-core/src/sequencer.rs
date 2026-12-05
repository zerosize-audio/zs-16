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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackSpeed {
    Quarter,       // 1/4x
    Half,          // 1/2x
    ThreeQuarters, // 3/4x
    Normal,        // 1x
    ThreeHalves,   // 3/2x
    Double,        // 2x
    Quad,          // 4x
}

impl Default for TrackSpeed {
    fn default() -> Self {
        Self::Normal
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArpDirection {
    Up,
    Down,
    UpDown,
    Random,
}

impl Default for ArpDirection {
    fn default() -> Self {
        Self::Up
    }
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

#[derive(Debug, Clone)]
pub struct ScheduledMidiEvent {
    pub delay_samples: u32,
    pub bytes: [u8; 3],
    pub len: u8,
    pub to_internal: bool,
    pub to_daw: bool,
    pub track_idx: usize,
    pub is_note_on: bool,
}

fn default_one_u8() -> u8 {
    1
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParamAutoMode {
    Fixed,
    Lfo,
    Random,
}

impl Default for ParamAutoMode {
    fn default() -> Self {
        Self::Fixed
    }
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
    pub current_step: usize,
    pub active_note: Option<(u8, u32)>, // (note, remaining_samples)
    pub trigger_flash: f32,             // 0..1 UI flash decay
    #[serde(skip)]
    pub step_phase: f64,
    #[serde(skip)]
    pub track_step_counter: u64,
    #[serde(skip)]
    pub early_fired_step: Option<usize>,
    #[serde(skip)]
    pub arp_index: usize,
    #[serde(skip)]
    pub held_arp_notes: Vec<u8>,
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

    pub fn apply_euclidean(&mut self) {
        let n = self.eucl_n.clamp(1, MAX_STEPS);
        let k = self.eucl_k.min(n);
        let rot = self.eucl_rot % n;
        let pat = self.active_pattern_data_mut();
        pat.length = n;
        for i in 0..n {
            let src = (i + n - rot) % n;
            pat.steps[i].active = if k == 0 {
                false
            } else {
                ((src * k) % n) < k
            };
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sequencer {
    pub tracks: Vec<TrackState>,
    pub playing: bool,
    pub bpm: f32,
    pub shuffle: f32, // 0.0..=100.0
    pub time_sig_top: u8,
    pub time_sig_bottom: u8,
    pub step_index: usize,
    pub sample_accum: f64,
    pub rng_state: u32,
    #[serde(default)]
    pub midi_out_all_tracks: bool,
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

impl Sequencer {
    pub fn new(defs: &SynthDefinitions) -> Self {
        let mut tracks = Vec::with_capacity(NUM_TRACKS);
        for i in 0..NUM_TRACKS {
            let td = defs.track_by_index(i);
            let is_drum = td.map(|t| t.track_type == "drum").unwrap_or(i < 8);
            let name = td
                .map(|t| t.name.clone())
                .unwrap_or_else(|| format!("Track {}", i + 1));
            let midi_channel = td.map(|t| t.midichannel).unwrap_or(if i < 8 { 9 } else { (i - 8) as u8 });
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
            let mut param_values: Vec<i32> = defs
                .machine_by_id(&default_machine)
                .map(|m| m.parameters.iter().map(|p| p.def).collect())
                .unwrap_or_default();
            if default_machine == "ro" && param_values.len() > 10 && param_values[10] == 64 {
                param_values[10] = 96; // +1.0x natural forward speed (64 is 0.0x scrub-stop in RackRompler)
            }

            let default_note = if is_drum { drum_note } else { 48 };
            let patterns = (0..NUM_PATTERNS)
                .map(|_| PatternData::new(default_note))
                .collect();

            let is_input_track = i == 15;
            tracks.push(TrackState {
                index: i,
                name,
                is_drum,
                midi_channel,
                drum_note,
                base_cc,
                available_machines,
                machine_idx: 0,
                param_values,
                param_auto: BTreeMap::new(),
                midi_cc_map: BTreeMap::new(),
                level: if is_input_track { 0 } else { 2400 },
                pan: 0,
                send_fx1: if is_input_track { 0 } else if i >= 8 { 600 } else { 250 },
                send_fx2: if is_input_track { 0 } else if i == 2 || i == 5 || i >= 10 { 700 } else { 150 },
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
            });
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
            rng_state: 0x1234_5678,
            midi_out_all_tracks: false,
            host_synced_step: None,
            last_host_pos_beats: None,
            host_pos_stalled_blocks: 0,
            pending_global_pattern: None,
            pattern_clipboard: None,
            scheduled_events: Vec::with_capacity(64),
        };
        seq.load_demo_pattern();
        seq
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
        for s in 0..16 {
            if s % 2 == 0 || s == 15 {
                self.tracks[3].patterns[0].steps[s].active = true;
                self.tracks[3].patterns[0].steps[s].velocity = if s % 4 == 2 { 112 } else { 78 };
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
        for s in 0..16 {
            self.tracks[3].patterns[2].steps[s].active = true;
            self.tracks[3].patterns[2].steps[s].velocity = if s % 4 == 2 { 118 } else { 70 };
        }
        for &(s, note) in &[(1usize, 36u8), (3, 36), (5, 36), (7, 39), (9, 36), (11, 36), (13, 41), (15, 39)] {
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
        }
        self.pending_global_pattern = None;
    }

    pub fn reset_playhead(&mut self) {
        self.step_index = 0;
        self.sample_accum = 0.0;
        self.host_synced_step = None;
        self.last_host_pos_beats = None;
        self.host_pos_stalled_blocks = 0;
        self.scheduled_events.clear();
        for t in &mut self.tracks {
            t.current_step = 0;
            t.step_phase = 0.0;
            t.track_step_counter = 0;
            t.early_fired_step = None;
            t.arp_index = 0;
        }
    }

    /// Immediately releases any currently sustaining melodic notes (used on DAW or manual Stop).
    pub fn stop_active_notes(&mut self, midi_out: &mut Vec<u8>) {
        self.scheduled_events.clear();
        for t in &mut self.tracks {
            if let Some((note, _)) = t.active_note.take() {
                midi_out.extend_from_slice(&[0x80 | (t.midi_channel & 0x0F), note, 0]);
            }
        }
    }

    /// Immediately releases active notes into both internal DSP and DAW MIDI Out buffers.
    pub fn stop_active_notes_split(
        &mut self,
        midi_internal: &mut Vec<u8>,
        midi_daw: &mut Vec<u8>,
    ) {
        self.scheduled_events.clear();
        let all_daw = self.midi_out_all_tracks;
        for t in &mut self.tracks {
            if let Some((note, _)) = t.active_note.take() {
                let msg = [0x80 | (t.midi_channel & 0x0F), note, 0];
                let ext = is_external_midi_machine(t.active_machine_id());
                if !ext {
                    midi_internal.extend_from_slice(&msg);
                }
                if ext || all_daw {
                    midi_daw.extend_from_slice(&msg);
                }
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

    /// Advances sequencer by `num_samples`, emitting raw MIDI bytes for `GrooveBoxRack`.
    pub fn advance(
        &mut self,
        num_samples: usize,
        sample_rate: f32,
        defs: &SynthDefinitions,
        erase_active_track: Option<usize>,
        erase_all: bool,
        midi_out: &mut Vec<u8>,
    ) {
        let mut dummy_daw = Vec::new();
        self.advance_with_host_and_daw_out(
            num_samples,
            sample_rate,
            defs,
            erase_active_track,
            erase_all,
            None,
            midi_out,
            &mut dummy_daw,
        );
    }

    /// Backward-compatible wrapper (discarding DAW MIDI Out).
    pub fn advance_with_host(
        &mut self,
        num_samples: usize,
        sample_rate: f32,
        defs: &SynthDefinitions,
        erase_active_track: Option<usize>,
        erase_all: bool,
        host_pos_beats: Option<f64>,
        midi_out: &mut Vec<u8>,
    ) {
        let mut dummy_daw = Vec::new();
        self.advance_with_host_and_daw_out(
            num_samples,
            sample_rate,
            defs,
            erase_active_track,
            erase_all,
            host_pos_beats,
            midi_out,
            &mut dummy_daw,
        );
    }

    /// Advances sequencer by `num_samples`, phase-locking to `host_pos_beats` (quarter notes)
    /// when the parent DAW transport is running, supporting per-track polymetric speeds,
    /// Arpeggiator, ratchets, microtiming, Solo, Quantized Global Pattern Launch, and DAW MIDI Out.
    pub fn advance_with_host_and_daw_out(
        &mut self,
        num_samples: usize,
        sample_rate: f32,
        defs: &SynthDefinitions,
        erase_active_track: Option<usize>,
        erase_all: bool,
        host_pos_beats: Option<f64>,
        midi_internal: &mut Vec<u8>,
        midi_daw: &mut Vec<u8>,
    ) {
        let all_daw = self.midi_out_all_tracks;

        // 1. Decay LED flashes & release expiring note gates
        let dt = num_samples as f32 / sample_rate.max(1.0);
        for t in &mut self.tracks {
            t.trigger_flash = (t.trigger_flash - dt * 5.5).max(0.0);
            if let Some((note, rem)) = t.active_note {
                if rem <= num_samples as u32 {
                    let msg = [0x80 | (t.midi_channel & 0x0F), note, 0];
                    let ext = is_external_midi_machine(t.active_machine_id());
                    if !ext {
                        midi_internal.extend_from_slice(&msg);
                    }
                    if ext || all_daw {
                        midi_daw.extend_from_slice(&msg);
                    }
                    t.active_note = None;
                } else {
                    t.active_note = Some((note, rem - num_samples as u32));
                }
            }
        }

        // 2. Drain sub-step scheduled MIDI events (ratchets & microtiming)
        if !self.scheduled_events.is_empty() {
            let ns = num_samples as u32;
            let mut i = 0;
            while i < self.scheduled_events.len() {
                if self.scheduled_events[i].delay_samples <= ns {
                    let ev = self.scheduled_events.swap_remove(i);
                    let slice = &ev.bytes[..ev.len as usize];
                    if ev.to_internal {
                        midi_internal.extend_from_slice(slice);
                    }
                    if ev.to_daw {
                        midi_daw.extend_from_slice(slice);
                    }
                    if ev.is_note_on && ev.track_idx < self.tracks.len() {
                        self.tracks[ev.track_idx].trigger_flash = 1.0;
                    }
                } else {
                    self.scheduled_events[i].delay_samples -= ns;
                    i += 1;
                }
            }
        }

        if !self.playing {
            return;
        }

        let bpm = self.bpm.clamp(30.0, 300.0) as f64;
        let base_samples_per_step = (sample_rate as f64) * 60.0 / bpm / 4.0;
        let swing_ratio = (self.shuffle.clamp(0.0, 100.0) as f64 / 100.0) * 0.33;
        let delta_steps = (num_samples as f64) / base_samples_per_step.max(1.0);

        // 3. Advance polymetric tracks (speed != 1x) independently
        let mut used_host_pos = false;
        if let Some(pos_beats) = host_pos_beats.filter(|b| b.is_finite() && *b >= 0.0) {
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
                used_host_pos = true;
                let step_start_f = pos_beats * 4.0;
                let step_end_f = step_start_f + delta_steps;
                let onset = |s: u64| -> f64 {
                    if s % 2 == 0 {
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
                        self.trigger_global_step(
                            defs,
                            base_samples_per_step as u32,
                            erase_active_track,
                            erase_all,
                            midi_internal,
                            midi_daw,
                        );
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
                    while onset(next_s) < step_end_f - 1e-9 && guard < 8 {
                        self.step_index = next_s as usize;
                        self.trigger_global_step(
                            defs,
                            base_samples_per_step as u32,
                            erase_active_track,
                            erase_all,
                            midi_internal,
                            midi_daw,
                        );
                        last_s = next_s;
                        next_s = next_s.saturating_add(1);
                        guard += 1;
                    }
                    self.host_synced_step = Some(last_s);
                }

                // Polymetric tracks locked to DAW beat position
                self.advance_polymetric_tracks(
                    delta_steps,
                    base_samples_per_step,
                    defs,
                    erase_active_track,
                    erase_all,
                    Some(step_end_f),
                    midi_internal,
                    midi_daw,
                );
            }
        }

        if !used_host_pos {
            let step_duration = if self.step_index % 2 == 0 {
                base_samples_per_step * (1.0 + swing_ratio)
            } else {
                base_samples_per_step * (1.0 - swing_ratio)
            };

            let fire_initial = self.sample_accum == 0.0;
            self.sample_accum += num_samples as f64;

            let mut should_fire = fire_initial;
            while self.sample_accum >= step_duration {
                self.sample_accum -= step_duration;
                self.step_index = self.step_index.wrapping_add(1);
                should_fire = true;
            }

            if should_fire {
                self.trigger_global_step(
                    defs,
                    base_samples_per_step as u32,
                    erase_active_track,
                    erase_all,
                    midi_internal,
                    midi_daw,
                );
            }

            self.advance_polymetric_tracks(
                delta_steps,
                base_samples_per_step,
                defs,
                erase_active_track,
                erase_all,
                None,
                midi_internal,
                midi_daw,
            );
        }
    }

    fn advance_polymetric_tracks(
        &mut self,
        delta_steps: f64,
        base_samples_per_step: f64,
        defs: &SynthDefinitions,
        erase_active_track: Option<usize>,
        erase_all: bool,
        host_step_end: Option<f64>,
        midi_internal: &mut Vec<u8>,
        midi_daw: &mut Vec<u8>,
    ) {
        let num_tracks = self.tracks.len();
        for ti in 0..num_tracks {
            let speed = self.tracks[ti].speed;
            if speed == TrackSpeed::Normal {
                continue;
            }
            let mult = speed.multiplier();
            let track_samples = (base_samples_per_step / mult).max(64.0) as u32;
            let fire_initial = self.tracks[ti].step_phase == 0.0 && self.tracks[ti].track_step_counter == 0;
            if let Some(h_end) = host_step_end {
                self.tracks[ti].step_phase = h_end * mult;
            } else {
                self.tracks[ti].step_phase += delta_steps * mult;
            }
            let target_step = self.tracks[ti].step_phase.floor().max(0.0) as u64;
            if fire_initial {
                self.trigger_track_step(
                    ti,
                    0,
                    track_samples,
                    defs,
                    erase_active_track,
                    erase_all,
                    midi_internal,
                    midi_daw,
                );
                self.tracks[ti].track_step_counter = 1;
            }
            let mut guard = 0;
            while self.tracks[ti].track_step_counter <= target_step && guard < 8 {
                let s = self.tracks[ti].track_step_counter as usize;
                self.tracks[ti].track_step_counter += 1;
                self.trigger_track_step(
                    ti,
                    s,
                    track_samples,
                    defs,
                    erase_active_track,
                    erase_all,
                    midi_internal,
                    midi_daw,
                );
                guard += 1;
            }
        }
    }

    fn trigger_global_step(
        &mut self,
        defs: &SynthDefinitions,
        samples_per_step: u32,
        erase_active_track: Option<usize>,
        erase_all: bool,
        midi_internal: &mut Vec<u8>,
        midi_daw: &mut Vec<u8>,
    ) {
        let global_step = self.step_index;
        // Quantized Global Pattern Launch at bar boundary (every 16 steps)
        if let Some(pending_p) = self.pending_global_pattern {
            if global_step % 16 == 0 {
                self.launch_global_pattern_now(pending_p);
            }
        }
        let n = self.tracks.len();
        for ti in 0..n {
            if self.tracks[ti].speed != TrackSpeed::Normal {
                continue;
            }
            self.trigger_track_step(
                ti,
                global_step,
                samples_per_step,
                defs,
                erase_active_track,
                erase_all,
                midi_internal,
                midi_daw,
            );
        }
    }

    fn build_arp_pool(root_note: u8, held: &[u8], cfg: ArpConfig) -> Vec<u8> {
        let mut base: Vec<u8> = if !held.is_empty() {
            let mut v = held.to_vec();
            v.sort_unstable();
            v.dedup();
            v
        } else {
            let count = cfg.steps.clamp(1, 8) as i32;
            let dist = cfg.interval.clamp(-12, 12) as i32;
            (0..count)
                .map(|i| (root_note as i32 + i * dist).clamp(0, 127) as u8)
                .collect()
        };
        let octs = cfg.octaves.clamp(1, 4);
        if octs > 1 {
            let orig = base.clone();
            for o in 1..octs {
                for &n in &orig {
                    let shifted = (n as i32 + (o as i32) * 12).clamp(0, 127) as u8;
                    base.push(shifted);
                }
            }
        }
        base
    }

    fn next_arp_note(&mut self, ti: usize, root_note: u8) -> u8 {
        let cfg = self.tracks[ti].arp;
        let pool = Self::build_arp_pool(root_note, &self.tracks[ti].held_arp_notes, cfg);
        if pool.is_empty() {
            return root_note;
        }
        let len = pool.len();
        let idx = self.tracks[ti].arp_index;
        self.tracks[ti].arp_index = idx.wrapping_add(1);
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
    }

    fn trigger_track_step(
        &mut self,
        ti: usize,
        track_step: usize,
        samples_per_step: u32,
        defs: &SynthDefinitions,
        erase_active_track: Option<usize>,
        erase_all: bool,
        midi_internal: &mut Vec<u8>,
        midi_daw: &mut Vec<u8>,
    ) {
        let pat_idx = self.tracks[ti].active_pattern.min(NUM_PATTERNS - 1);
        let len = self.tracks[ti].patterns[pat_idx].length.clamp(1, MAX_STEPS);
        let local_step = track_step % len;
        self.tracks[ti].current_step = local_step;

        // Real-time FUNC5 erase
        if erase_all || erase_active_track == Some(ti) {
            self.tracks[ti].patterns[pat_idx].steps[local_step].active = false;
            self.tracks[ti].patterns[pat_idx].steps[local_step].plocks.clear();
            return;
        }

        if !self.is_track_audible(ti) {
            return;
        }

        // Lookahead early microtiming: if NEXT step has negative micro_timing, schedule it early now!
        let next_local = (local_step + 1) % len;
        let next_step = self.tracks[ti].patterns[pat_idx].steps[next_local].clone();
        if next_step.active && next_step.micro_timing < 0 {
            let early_frac = (1.0 + (next_step.micro_timing as f64 / 100.0)).clamp(0.50, 0.99);
            let delay = (samples_per_step as f64 * early_frac).round() as u32;
            self.tracks[ti].early_fired_step = Some(next_local);
            self.emit_step_hits(
                ti,
                track_step.wrapping_add(1),
                &next_step,
                delay,
                samples_per_step,
                defs,
                midi_internal,
                midi_daw,
            );
        }

        // If current step was already fired early by previous step's lookahead, skip duplicate!
        if self.tracks[ti].early_fired_step == Some(local_step) {
            self.tracks[ti].early_fired_step = None;
            return;
        }

        let step = self.tracks[ti].patterns[pat_idx].steps[local_step].clone();
        let has_held_arp = self.tracks[ti].mode == TrackPlayMode::Arp
            && !self.tracks[ti].held_arp_notes.is_empty();
        if !step.active && !has_held_arp {
            return;
        }

        let effective_step = if step.active {
            step
        } else {
            StepData {
                active: true,
                note: self.tracks[ti].held_arp_notes[0],
                velocity: 110,
                gate_steps: 1,
                probability: 100,
                ratchets: 1,
                micro_timing: 0,
                plocks: BTreeMap::new(),
            }
        };

        let delay = if effective_step.micro_timing > 0 {
            let frac = (effective_step.micro_timing as f64 / 100.0).clamp(0.0, 0.48);
            (samples_per_step as f64 * frac).round() as u32
        } else {
            0
        };

        self.emit_step_hits(
            ti,
            track_step,
            &effective_step,
            delay,
            samples_per_step,
            defs,
            midi_internal,
            midi_daw,
        );
    }

    fn emit_step_hits(
        &mut self,
        ti: usize,
        track_step: usize,
        step: &StepData,
        initial_delay: u32,
        samples_per_step: u32,
        defs: &SynthDefinitions,
        midi_internal: &mut Vec<u8>,
        midi_daw: &mut Vec<u8>,
    ) {
        if step.probability < 100 && self.next_rand_pct() >= step.probability {
            return;
        }

        let ch = self.tracks[ti].midi_channel & 0x0F;
        let base_cc = self.tracks[ti].base_cc;
        let machine_id = self.tracks[ti].active_machine_id().to_string();
        let is_ext = is_external_midi_machine(&machine_id);
        let to_int = !is_ext;
        let to_daw = is_ext || self.midi_out_all_tracks;

        // Apply parameter locks + live LFO/Random parameter automation
        let has_auto = self.tracks[ti]
            .param_auto
            .values()
            .any(|a| a.mode != ParamAutoMode::Fixed && a.amount != 0);
        if !step.plocks.is_empty() || has_auto {
            if let Some(mdef) = defs.machine_by_id(&machine_id) {
                for (pidx, pdef) in mdef.parameters.iter().enumerate() {
                    let plock = step.plocks.get(&pidx).copied();
                    let auto = self.tracks[ti].param_auto.get(&pidx).copied();
                    let active_auto =
                        auto.filter(|a| a.mode != ParamAutoMode::Fixed && a.amount != 0);
                    if plock.is_none() && active_auto.is_none() {
                        continue;
                    }
                    let max_v = pdef.max_value();
                    let base = plock
                        .or_else(|| self.tracks[ti].param_values.get(pidx).copied())
                        .unwrap_or(pdef.def);
                    let delta = if let Some(a) = active_auto {
                        let scale = (max_v as f32 / 127.0).max(1.0);
                        match a.mode {
                            ParamAutoMode::Fixed => 0,
                            ParamAutoMode::Lfo => {
                                let period = a.period_steps.max(1) as f32;
                                let phase = ((track_step as f32) * (a.speed.max(1) as f32)
                                    / period)
                                    * std::f32::consts::TAU;
                                (phase.sin() * (a.amount as f32) * scale).round() as i32
                            }
                            ParamAutoMode::Random => {
                                let r = (self.next_rand_pct() as f32 / 50.0) - 1.0;
                                (r * (a.amount as f32) * scale).round() as i32
                            }
                        }
                    } else {
                        0
                    };
                    let final_val = (base + delta).clamp(0, max_v);
                    let cc = base_cc.saturating_add(pdef.ctrl);
                    let cc_val = pdef.to_midi_cc7(final_val);
                    let msg = [0xB0 | ch, cc, cc_val];
                    if initial_delay == 0 {
                        if to_int {
                            midi_internal.extend_from_slice(&msg);
                        }
                        if to_daw {
                            midi_daw.extend_from_slice(&msg);
                        }
                    } else {
                        self.scheduled_events.push(ScheduledMidiEvent {
                            delay_samples: initial_delay,
                            bytes: msg,
                            len: 3,
                            to_internal: to_int,
                            to_daw,
                            track_idx: ti,
                            is_note_on: false,
                        });
                    }
                }
            }
        }

        let is_drum = self.tracks[ti].is_drum;
        let is_arp = self.tracks[ti].mode == TrackPlayMode::Arp;
        let note = if is_drum {
            self.tracks[ti].drum_note
        } else if is_arp {
            self.next_arp_note(ti, step.note)
        } else {
            step.note
        };

        let vel = step.velocity.max(1);
        let ratchets = step.ratchets.clamp(1, 8);
        let gate_pct = if is_arp {
            self.tracks[ti].arp.gate_pct.clamp(15, 100) as u32
        } else {
            75
        };

        if ratchets == 1 {
            if initial_delay == 0 {
                if !is_drum {
                    if let Some((prev_note, _)) = self.tracks[ti].active_note.take() {
                        let off = [0x80 | ch, prev_note, 0];
                        if to_int {
                            midi_internal.extend_from_slice(&off);
                        }
                        if to_daw {
                            midi_daw.extend_from_slice(&off);
                        }
                    }
                }
                let on = [0x90 | ch, note, vel];
                if to_int {
                    midi_internal.extend_from_slice(&on);
                }
                if to_daw {
                    midi_daw.extend_from_slice(&on);
                }
                self.tracks[ti].trigger_flash = 1.0;
                if !is_drum {
                    let gate_samples =
                        (samples_per_step * step.gate_steps.max(1) as u32 * gate_pct) / 100;
                    self.tracks[ti].active_note = Some((note, gate_samples.max(256)));
                }
            } else {
                // Delayed hit (positive microtiming or early lookahead)
                self.scheduled_events.push(ScheduledMidiEvent {
                    delay_samples: initial_delay,
                    bytes: [0x90 | ch, note, vel],
                    len: 3,
                    to_internal: to_int,
                    to_daw,
                    track_idx: ti,
                    is_note_on: true,
                });
                if !is_drum {
                    let gate_samples =
                        ((samples_per_step * step.gate_steps.max(1) as u32 * gate_pct) / 100)
                            .max(256);
                    self.scheduled_events.push(ScheduledMidiEvent {
                        delay_samples: initial_delay.saturating_add(gate_samples),
                        bytes: [0x80 | ch, note, 0],
                        len: 3,
                        to_internal: to_int,
                        to_daw,
                        track_idx: ti,
                        is_note_on: false,
                    });
                }
            }
        } else {
            // Multi-hit Ratchets (2..=8 evenly spaced retriggers across the step)
            let sub_step = (samples_per_step / ratchets as u32).max(128);
            let sub_gate = ((sub_step * 70) / 100).max(96);
            for r in 0..ratchets {
                let r_note = if !is_drum && is_arp && r > 0 {
                    self.next_arp_note(ti, step.note)
                } else {
                    note
                };
                let onset = initial_delay.saturating_add(sub_step * r as u32);
                if onset == 0 {
                    if !is_drum {
                        if let Some((prev_note, _)) = self.tracks[ti].active_note.take() {
                            let off = [0x80 | ch, prev_note, 0];
                            if to_int {
                                midi_internal.extend_from_slice(&off);
                            }
                            if to_daw {
                                midi_daw.extend_from_slice(&off);
                            }
                        }
                    }
                    let on = [0x90 | ch, r_note, vel];
                    if to_int {
                        midi_internal.extend_from_slice(&on);
                    }
                    if to_daw {
                        midi_daw.extend_from_slice(&on);
                    }
                    self.tracks[ti].trigger_flash = 1.0;
                } else {
                    self.scheduled_events.push(ScheduledMidiEvent {
                        delay_samples: onset,
                        bytes: [0x90 | ch, r_note, vel],
                        len: 3,
                        to_internal: to_int,
                        to_daw,
                        track_idx: ti,
                        is_note_on: true,
                    });
                }
                if !is_drum {
                    self.scheduled_events.push(ScheduledMidiEvent {
                        delay_samples: onset.saturating_add(sub_gate),
                        bytes: [0x80 | ch, r_note, 0],
                        len: 3,
                        to_internal: to_int,
                        to_daw,
                        track_idx: ti,
                        is_note_on: false,
                    });
                }
            }
        }
    }
}
