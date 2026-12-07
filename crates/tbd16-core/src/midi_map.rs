//! What incoming MIDI controllers change.
//!
//! Three maps share one path (see `Tbd16Runtime::handle_incoming_midi`), which updates the
//! panel's state first and then the engine, so the screen always shows what you hear:
//!
//! - **Hardware map**: the CC numbers of the TBD-16 firmware, on each track's own channel
//!   (`synthdefinitions.json`: track channel, base CC + parameter controller). Parameters with
//!   12-bit resolution ("nrpm") also take NRPN 0/`cc` with a 14-bit value on that channel.
//! - **Extended map**: every panel parameter as an NRPN on the control channel (16 by default):
//!   parameter MSB picks the group, LSB the parameter, data entry (CC 6 + CC 38) the value.
//!   The control channel also takes sequencer controls as plain CCs and Program Change.
//! - **Learned map**: CCs the user assigned on the panel (per track, saved with the project).
//!
//! `docs/midi-implementation.md` is generated from this module; a test keeps it current.

use serde::{Deserialize, Serialize};

use crate::sequencer::{NUM_PATTERNS, NUM_TRACKS};
use crate::synthdefs::SynthDefinitions;
use crate::ui_state::GlobalFxState;

/// MIDI channel index (0-based) of the control channel: channel 16.
pub const DEFAULT_CONTROL_CHANNEL: u8 = 15;

/// Per-track mixer and state parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MixParam {
    Level,
    Pan,
    Send1,
    Send2,
    Mute,
    Solo,
}

impl MixParam {
    pub const ALL: [MixParam; 6] = [
        MixParam::Level,
        MixParam::Pan,
        MixParam::Send1,
        MixParam::Send2,
        MixParam::Mute,
        MixParam::Solo,
    ];

    pub fn range(self) -> (i32, i32) {
        match self {
            MixParam::Pan => (-4095, 4095),
            MixParam::Mute | MixParam::Solo => (0, 1),
            _ => (0, 4095),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            MixParam::Level => "Level",
            MixParam::Pan => "Pan",
            MixParam::Send1 => "Delay send",
            MixParam::Send2 => "Reverb send",
            MixParam::Mute => "Mute",
            MixParam::Solo => "Solo",
        }
    }

    /// Engine parameter id for `track` (0-based), for the parameters the engine stores by id.
    pub fn engine_id(self, track: usize) -> Option<&'static str> {
        let t = track.min(NUM_TRACKS - 1);
        match self {
            MixParam::Level => Some(LEVEL_IDS[t]),
            MixParam::Pan => Some(PAN_IDS[t]),
            MixParam::Send1 => Some(SEND1_IDS[t]),
            MixParam::Send2 => Some(SEND2_IDS[t]),
            MixParam::Mute | MixParam::Solo => None,
        }
    }
}

macro_rules! per_track_ids {
    ($suffix:literal) => {
        [
            concat!("ch1_", $suffix),
            concat!("ch2_", $suffix),
            concat!("ch3_", $suffix),
            concat!("ch4_", $suffix),
            concat!("ch5_", $suffix),
            concat!("ch6_", $suffix),
            concat!("ch7_", $suffix),
            concat!("ch8_", $suffix),
            concat!("ch9_", $suffix),
            concat!("ch10_", $suffix),
            concat!("ch11_", $suffix),
            concat!("ch12_", $suffix),
            concat!("ch13_", $suffix),
            concat!("ch14_", $suffix),
            concat!("ch15_", $suffix),
            concat!("ch16_", $suffix),
        ]
    };
}

const LEVEL_IDS: [&str; NUM_TRACKS] = per_track_ids!("lev");
const PAN_IDS: [&str; NUM_TRACKS] = per_track_ids!("pan");
const SEND1_IDS: [&str; NUM_TRACKS] = per_track_ids!("fx1");
const SEND2_IDS: [&str; NUM_TRACKS] = per_track_ids!("fx2");

/// Global effect, master and compressor parameters (the panel's Global Sound pages).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GlobalParam {
    DelayLevel,
    DelayTime,
    DelayFeedback,
    DelayStereoWidth,
    DelayBase,
    DelayFilterWidth,
    DelayInputHighpass,
    DelayToReverb,
    DelaySync,
    DelayFreeze,
    DelayTapeDigital,
    ReverbLevel,
    ReverbTime,
    ReverbLowpass,
    ReverbHighpass,
    ReverbDiffuse,
    ReverbPredelay,
    ReverbInputGain,
    MasterLevel,
    MasterDrive,
    MasterMute,
    InputLevel,
    CompMix,
    CompThreshold,
    CompRatio,
    CompAttack,
    CompRelease,
    CompGain,
    CompLowpass,
}

/// NRPN parameter MSB of each extended-map group.
pub const GROUP_DELAY: u8 = 17;
pub const GROUP_REVERB: u8 = 18;
pub const GROUP_MASTER: u8 = 19;
pub const GROUP_SEQUENCER: u8 = 20;
/// Track groups are MSB 1..=16; machine parameters start at this LSB.
pub const MACHINE_PARAM_LSB: u8 = 16;

/// (parameter, group MSB, engine id, name, is on/off)
const GLOBAL_TABLE: [(GlobalParam, u8, &str, &str, bool); 29] = {
    use GlobalParam::*;
    [
        (DelayLevel, GROUP_DELAY, "fx1_amount", "Delay level", false),
        (DelayTime, GROUP_DELAY, "fx1_time_ms", "Delay time", false),
        (
            DelayFeedback,
            GROUP_DELAY,
            "fx1_feedback",
            "Delay feedback",
            false,
        ),
        (
            DelayStereoWidth,
            GROUP_DELAY,
            "fx1_st_width",
            "Delay stereo width",
            false,
        ),
        (
            DelayBase,
            GROUP_DELAY,
            "fx1_base",
            "Delay filter base",
            false,
        ),
        (
            DelayFilterWidth,
            GROUP_DELAY,
            "fx1_width",
            "Delay filter width",
            false,
        ),
        (
            DelayInputHighpass,
            GROUP_DELAY,
            "fx1_input_hp",
            "Delay input high-pass",
            false,
        ),
        (
            DelayToReverb,
            GROUP_DELAY,
            "fx1_fx_send",
            "Delay to reverb",
            false,
        ),
        (DelaySync, GROUP_DELAY, "fx1_sync", "Delay tempo sync", true),
        (DelayFreeze, GROUP_DELAY, "fx1_freeze", "Delay freeze", true),
        (
            DelayTapeDigital,
            GROUP_DELAY,
            "fx1_tape_digital",
            "Delay tape/digital",
            true,
        ),
        (
            ReverbLevel,
            GROUP_REVERB,
            "fx2_amount",
            "Reverb level",
            false,
        ),
        (ReverbTime, GROUP_REVERB, "fx2_time", "Reverb time", false),
        (
            ReverbLowpass,
            GROUP_REVERB,
            "fx2_lp",
            "Reverb low-pass",
            false,
        ),
        (
            ReverbHighpass,
            GROUP_REVERB,
            "fx2_hp",
            "Reverb high-pass",
            false,
        ),
        (
            ReverbDiffuse,
            GROUP_REVERB,
            "fx2_diffuse",
            "Reverb diffusion",
            false,
        ),
        (
            ReverbPredelay,
            GROUP_REVERB,
            "fx2_predelay",
            "Reverb pre-delay",
            false,
        ),
        (
            ReverbInputGain,
            GROUP_REVERB,
            "fx2_input_gain",
            "Reverb input gain",
            false,
        ),
        (MasterLevel, GROUP_MASTER, "sum_lev", "Master level", false),
        (
            MasterDrive,
            GROUP_MASTER,
            "sum_drive",
            "Master drive",
            false,
        ),
        (MasterMute, GROUP_MASTER, "sum_mute", "Master mute", true),
        (
            InputLevel,
            GROUP_MASTER,
            "ch16_lev",
            "Audio input level",
            false,
        ),
        (CompMix, GROUP_MASTER, "c_mix", "Compressor mix", false),
        (
            CompThreshold,
            GROUP_MASTER,
            "c_thres",
            "Compressor threshold",
            false,
        ),
        (
            CompRatio,
            GROUP_MASTER,
            "c_ratio",
            "Compressor ratio",
            false,
        ),
        (
            CompAttack,
            GROUP_MASTER,
            "c_atk",
            "Compressor attack",
            false,
        ),
        (
            CompRelease,
            GROUP_MASTER,
            "c_rel",
            "Compressor release",
            false,
        ),
        (
            CompGain,
            GROUP_MASTER,
            "c_gain",
            "Compressor make-up gain",
            false,
        ),
        (
            CompLowpass,
            GROUP_MASTER,
            "c_lpf",
            "Compressor side-chain low-pass",
            true,
        ),
    ]
};

impl GlobalParam {
    pub fn all() -> impl Iterator<Item = GlobalParam> {
        GLOBAL_TABLE.iter().map(|e| e.0)
    }

    fn entry(self) -> &'static (GlobalParam, u8, &'static str, &'static str, bool) {
        GLOBAL_TABLE
            .iter()
            .find(|e| e.0 == self)
            .expect("every GlobalParam is in GLOBAL_TABLE")
    }

    pub fn group(self) -> u8 {
        self.entry().1
    }

    pub fn engine_id(self) -> &'static str {
        self.entry().2
    }

    pub fn name(self) -> &'static str {
        self.entry().3
    }

    pub fn is_switch(self) -> bool {
        self.entry().4
    }

    pub fn range(self) -> (i32, i32) {
        if self.is_switch() {
            (0, 1)
        } else {
            (0, 4095)
        }
    }

    /// Position inside its group: the NRPN LSB.
    pub fn index(self) -> u8 {
        GLOBAL_TABLE
            .iter()
            .filter(|e| e.1 == self.group())
            .position(|e| e.0 == self)
            .unwrap_or(0) as u8
    }

    pub fn get(self, fx: &GlobalFxState) -> i32 {
        use GlobalParam::*;
        match self {
            DelayLevel => fx.delay_level,
            DelayTime => fx.fx1_time,
            DelayFeedback => fx.fx1_feedback,
            DelayStereoWidth => fx.fx1_width,
            DelayBase => fx.fx1_base,
            DelayFilterWidth => fx.fx1_filter_width,
            DelayInputHighpass => fx.fx1_input_hp,
            DelayToReverb => fx.fx1_fx_send,
            DelaySync => fx.fx1_sync as i32,
            DelayFreeze => fx.fx1_freeze as i32,
            DelayTapeDigital => fx.fx1_tape_digital as i32,
            ReverbLevel => fx.reverb_level,
            ReverbTime => fx.fx2_time,
            ReverbLowpass => fx.fx2_lp,
            ReverbHighpass => fx.fx2_hp,
            ReverbDiffuse => fx.fx2_diffuse,
            ReverbPredelay => fx.fx2_predelay,
            ReverbInputGain => fx.fx2_input_gain,
            MasterLevel => fx.master_level,
            MasterDrive => fx.master_drive,
            MasterMute => fx.master_muted as i32,
            InputLevel => fx.input_level,
            CompMix => fx.comp_mix,
            CompThreshold => fx.comp_thresh,
            CompRatio => fx.comp_ratio,
            CompAttack => fx.comp_atk,
            CompRelease => fx.comp_rel,
            CompGain => fx.comp_gain,
            CompLowpass => fx.comp_lpf as i32,
        }
    }

    /// Stores `v`, clamped to the parameter's range, and returns the stored value.
    pub fn set(self, fx: &mut GlobalFxState, v: i32) -> i32 {
        use GlobalParam::*;
        let (lo, hi) = self.range();
        let v = v.clamp(lo, hi);
        let on = v != 0;
        match self {
            DelayLevel => fx.delay_level = v,
            DelayTime => fx.fx1_time = v,
            DelayFeedback => fx.fx1_feedback = v,
            DelayStereoWidth => fx.fx1_width = v,
            DelayBase => fx.fx1_base = v,
            DelayFilterWidth => fx.fx1_filter_width = v,
            DelayInputHighpass => fx.fx1_input_hp = v,
            DelayToReverb => fx.fx1_fx_send = v,
            DelaySync => fx.fx1_sync = on,
            DelayFreeze => fx.fx1_freeze = on,
            DelayTapeDigital => fx.fx1_tape_digital = on,
            ReverbLevel => fx.reverb_level = v,
            ReverbTime => fx.fx2_time = v,
            ReverbLowpass => fx.fx2_lp = v,
            ReverbHighpass => fx.fx2_hp = v,
            ReverbDiffuse => fx.fx2_diffuse = v,
            ReverbPredelay => fx.fx2_predelay = v,
            ReverbInputGain => fx.fx2_input_gain = v,
            MasterLevel => fx.master_level = v,
            MasterDrive => fx.master_drive = v,
            MasterMute => fx.master_muted = on,
            InputLevel => fx.input_level = v,
            CompMix => fx.comp_mix = v,
            CompThreshold => fx.comp_thresh = v,
            CompRatio => fx.comp_ratio = v,
            CompAttack => fx.comp_atk = v,
            CompRelease => fx.comp_rel = v,
            CompGain => fx.comp_gain = v,
            CompLowpass => fx.comp_lpf = on,
        }
        v
    }

    /// The global parameter a firmware FX-track controller (`synthdefinitions.json` id of a
    /// `fxdelay`, `fxreverb` or `fxmaster` parameter) stands for, where the panel has one.
    pub fn from_hardware_fx(machine: &str, param: &str) -> Option<GlobalParam> {
        use GlobalParam::*;
        Some(match (machine, param) {
            ("fxdelay", "time") => DelayTime,
            ("fxdelay", "sync") => DelaySync,
            ("fxdelay", "freeze") => DelayFreeze,
            ("fxdelay", "tapedig") => DelayTapeDigital,
            ("fxdelay", "stwid") => DelayStereoWidth,
            ("fxdelay", "fx2send") => DelayToReverb,
            ("fxdelay", "feedback") => DelayFeedback,
            ("fxdelay", "base") => DelayBase,
            ("fxdelay", "width2") => DelayFilterWidth,
            ("fxdelay", "level") => DelayLevel,
            ("fxdelay", "inputhp") => DelayInputHighpass,
            ("fxreverb", "time") => ReverbTime,
            ("fxreverb", "lowpass") => ReverbLowpass,
            ("fxreverb", "level") => ReverbLevel,
            ("fxreverb", "diffuse") => ReverbDiffuse,
            ("fxreverb", "predelay") => ReverbPredelay,
            ("fxreverb", "inputgain") => ReverbInputGain,
            ("fxreverb", "hp") => ReverbHighpass,
            ("fxmaster", "compthres") => CompThreshold,
            ("fxmaster", "compratio") => CompRatio,
            ("fxmaster", "compatk") => CompAttack,
            ("fxmaster", "comprel") => CompRelease,
            ("fxmaster", "complpf") => CompLowpass,
            ("fxmaster", "compgain") => CompGain,
            ("fxmaster", "compmix") => CompMix,
            ("fxmaster", "summute") => MasterMute,
            ("fxmaster", "sumlev") => MasterLevel,
            _ => return None,
        })
    }
}

/// Sequencer settings reachable through NRPN group 20.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SeqParam {
    /// 30..=300 BPM. Ignored while following the host tempo.
    Tempo,
    /// 0..=100 %.
    Swing,
}

impl SeqParam {
    pub fn range(self) -> (i32, i32) {
        match self {
            SeqParam::Tempo => (30, 300),
            SeqParam::Swing => (0, 100),
        }
    }
}

/// Something a controller can set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Target {
    /// Parameter `param` (index into `synthdefinitions.json`) of the machine on `track`.
    Machine {
        track: u8,
        param: u8,
    },
    Mix {
        track: u8,
        param: MixParam,
    },
    Global(GlobalParam),
    Seq(SeqParam),
}

impl Target {
    /// Extended-map target of NRPN `number` (`MSB << 7 | LSB`).
    pub fn from_nrpn(number: u16) -> Option<Target> {
        let msb = (number >> 7) as u8;
        let lsb = (number & 0x7F) as u8;
        match msb {
            1..=16 => {
                let track = msb - 1;
                if lsb >= MACHINE_PARAM_LSB {
                    Some(Target::Machine {
                        track,
                        param: lsb - MACHINE_PARAM_LSB,
                    })
                } else {
                    MixParam::ALL
                        .get(lsb as usize)
                        .map(|&param| Target::Mix { track, param })
                }
            }
            GROUP_DELAY | GROUP_REVERB | GROUP_MASTER => GlobalParam::all()
                .find(|g| g.group() == msb && g.index() == lsb)
                .map(Target::Global),
            GROUP_SEQUENCER => match lsb {
                0 => Some(Target::Seq(SeqParam::Tempo)),
                1 => Some(Target::Seq(SeqParam::Swing)),
                _ => None,
            },
            _ => None,
        }
    }

    /// The NRPN number of this target in the extended map.
    pub fn nrpn(self) -> u16 {
        let (msb, lsb) = match self {
            Target::Machine { track, param } => (track + 1, MACHINE_PARAM_LSB + param),
            Target::Mix { track, param } => (
                track + 1,
                MixParam::ALL.iter().position(|&p| p == param).unwrap_or(0) as u8,
            ),
            Target::Global(g) => (g.group(), g.index()),
            Target::Seq(SeqParam::Tempo) => (GROUP_SEQUENCER, 0),
            Target::Seq(SeqParam::Swing) => (GROUP_SEQUENCER, 1),
        };
        ((msb as u16) << 7) | lsb as u16
    }
}

/// Maps a 14-bit controller value onto `lo..=hi`.
pub fn scale14(v: u16, lo: i32, hi: i32) -> i32 {
    let v = v.min(16383) as i64;
    (lo as i64 + (v * (hi - lo) as i64 + 8191) / 16383) as i32
}

/// Maps a 7-bit controller value onto `lo..=hi`.
pub fn scale7(v: u8, lo: i32, hi: i32) -> i32 {
    let v = v.min(127) as i64;
    (lo as i64 + (v * (hi - lo) as i64 + 63) / 127) as i32
}

/// Sequencer controls: plain CCs on the control channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeqCc {
    /// Mute track n (0-based): 64..=127 mutes, 0..=63 unmutes.
    Mute(u8),
    /// Solo track n (0-based): 64..=127 solos, 0..=63 unsolos.
    Solo(u8),
    /// 64..=127 starts, 0..=63 stops.
    Transport,
    /// 0..=42 off, 43..=84 live, 85..=127 step.
    Record,
    /// Value 0..=15 selects that track.
    SelectTrack,
}

pub const CC_MUTE_FIRST: u8 = 20;
pub const CC_SOLO_FIRST: u8 = 40;
pub const CC_TRANSPORT: u8 = 102;
pub const CC_RECORD: u8 = 103;
pub const CC_SELECT_TRACK: u8 = 104;

impl SeqCc {
    pub fn from_cc(cc: u8) -> Option<SeqCc> {
        let n = NUM_TRACKS as u8;
        match cc {
            c if (CC_MUTE_FIRST..CC_MUTE_FIRST + n).contains(&c) => {
                Some(SeqCc::Mute(c - CC_MUTE_FIRST))
            }
            c if (CC_SOLO_FIRST..CC_SOLO_FIRST + n).contains(&c) => {
                Some(SeqCc::Solo(c - CC_SOLO_FIRST))
            }
            CC_TRANSPORT => Some(SeqCc::Transport),
            CC_RECORD => Some(SeqCc::Record),
            CC_SELECT_TRACK => Some(SeqCc::SelectTrack),
            _ => None,
        }
    }
}

/// What one controller message amounts to once NRPN sequences are assembled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CcInput {
    /// An ordinary controller.
    Plain { ch: u8, cc: u8, value: u8 },
    /// A complete NRPN value (`number` = `MSB << 7 | LSB`, `value` 14-bit).
    Nrpn { ch: u8, number: u16, value: u16 },
    /// Part of an (N)RPN sequence with nothing to apply yet, or an unsupported RPN.
    Consumed,
}

#[derive(Debug, Default, Clone, Copy)]
struct NrpnChannel {
    msb: Option<u8>,
    lsb: Option<u8>,
    rpn: bool,
    data_msb: u8,
}

/// Assembles NRPN messages (CC 99/98 select, CC 6/38 data entry) per channel. A value is applied
/// on the data MSB and again, refined, on the LSB, so 7-bit and 14-bit senders both work.
#[derive(Debug, Default, Clone)]
pub struct NrpnParser {
    chans: [NrpnChannel; 16],
}

impl NrpnParser {
    pub fn feed(&mut self, ch: u8, cc: u8, value: u8) -> CcInput {
        let ch = ch & 0x0F;
        let st = &mut self.chans[ch as usize];
        match cc {
            99 => {
                st.msb = Some(value);
                st.rpn = false;
                CcInput::Consumed
            }
            98 => {
                st.lsb = Some(value);
                st.rpn = false;
                CcInput::Consumed
            }
            101 | 100 => {
                // RPNs are not used; selecting one (including the null RPN) ends NRPN entry.
                st.msb = None;
                st.lsb = None;
                st.rpn = true;
                CcInput::Consumed
            }
            6 | 38 => {
                if st.rpn {
                    return CcInput::Consumed;
                }
                let (Some(msb), Some(lsb)) = (st.msb, st.lsb) else {
                    return CcInput::Plain { ch, cc, value };
                };
                let v14 = if cc == 6 {
                    st.data_msb = value & 0x7F;
                    (value as u16 & 0x7F) << 7
                } else {
                    ((st.data_msb as u16) << 7) | (value as u16 & 0x7F)
                };
                CcInput::Nrpn {
                    ch,
                    number: ((msb as u16 & 0x7F) << 7) | (lsb as u16 & 0x7F),
                    value: v14,
                }
            }
            _ => CcInput::Plain { ch, cc, value },
        }
    }
}

/// The MIDI implementation chart in Markdown, generated from the tables above and `defs`.
pub fn implementation_chart(defs: &SynthDefinitions) -> String {
    use std::fmt::Write;
    let mut s = String::new();
    let _ = writeln!(
        s,
        "# ZS-16 MIDI implementation\n\n\
         <!-- Generated from crates/tbd16-core/src/midi_map.rs; do not edit by hand. \
         Regenerate with `UPDATE_MIDI_CHART=1 cargo test -p tbd16-core midi_chart`. -->\n\n\
         Incoming MIDI reaches the panel first and the sound engine second, so the screen \
         always shows the value you hear. Channels below are 1-based.\n\n\
         Three maps work side by side:\n\n\
         1. **Hardware map**: the controller numbers the TBD-16 firmware uses, on each \
         track's channel. Existing TBD-16 controller setups keep working.\n\
         2. **Extended map**: every panel parameter as an NRPN on the control channel \
         (channel 16, set by the plugin's *MIDI control channel* parameter), plus sequencer \
         controls.\n\
         3. **Learned map**: controllers you assign on the panel (Shift + push a knob on the \
         Sound screen), saved with the project.\n\n\
         Notes, pitch bend and aftertouch go to the engine unchanged. Program Change is only \
         used on the control channel.\n"
    );

    let _ = writeln!(s, "## Control channel\n");
    let _ = writeln!(s, "| Message | Function |\n|---|---|");
    let _ = writeln!(
        s,
        "| CC {}–{} | Mute track 1–16 (64–127 mute, 0–63 unmute) |",
        CC_MUTE_FIRST,
        CC_MUTE_FIRST + NUM_TRACKS as u8 - 1
    );
    let _ = writeln!(
        s,
        "| CC {}–{} | Solo track 1–16 (64–127 solo, 0–63 unsolo) |",
        CC_SOLO_FIRST,
        CC_SOLO_FIRST + NUM_TRACKS as u8 - 1
    );
    let _ = writeln!(
        s,
        "| CC {CC_TRANSPORT} | Transport: 64–127 play, 0–63 stop (ignored while following the host) |"
    );
    let _ = writeln!(
        s,
        "| CC {CC_RECORD} | Record mode: 0–42 off, 43–84 live, 85–127 step |"
    );
    let _ = writeln!(s, "| CC {CC_SELECT_TRACK} | Select track: value 0–15 |");
    let _ = writeln!(
        s,
        "| Program Change 0–{} | Switch every track to pattern 1–{} |",
        NUM_PATTERNS - 1,
        NUM_PATTERNS
    );
    let _ = writeln!(
        s,
        "| CC 99 / 98, then CC 6 (and CC 38) | NRPN: extended map below |\n"
    );

    let _ = writeln!(
        s,
        "## Extended map (NRPN on the control channel)\n\n\
         Select the parameter with CC 99 (MSB) and CC 98 (LSB), then send the value with \
         CC 6, or CC 6 and CC 38 for 14-bit resolution. The full 0–16383 range is spread over \
         the parameter's range; on/off parameters switch on at 8192.\n"
    );
    let _ = writeln!(s, "### Tracks: MSB 1–16 = track 1–16\n");
    let _ = writeln!(s, "| LSB | Parameter | Range |\n|---|---|---|");
    for p in MixParam::ALL {
        let t = Target::Mix { track: 0, param: p };
        let (lo, hi) = p.range();
        let _ = writeln!(
            s,
            "| {} | {} | {} |",
            t.nrpn() & 0x7F,
            p.name(),
            range_text(lo, hi)
        );
    }
    let _ = writeln!(
        s,
        "| {MACHINE_PARAM_LSB}+ | Machine parameter 1, 2, … of the track's current machine (table below) | |\n"
    );

    for (group, title) in [
        (GROUP_DELAY, "Delay"),
        (GROUP_REVERB, "Reverb"),
        (GROUP_MASTER, "Master, compressor and input"),
    ] {
        let _ = writeln!(s, "### {title}: MSB {group}\n");
        let _ = writeln!(s, "| LSB | Parameter | Range |\n|---|---|---|");
        for g in GlobalParam::all().filter(|g| g.group() == group) {
            let (lo, hi) = g.range();
            let _ = writeln!(
                s,
                "| {} | {} | {} |",
                g.index(),
                g.name(),
                range_text(lo, hi)
            );
        }
        let _ = writeln!(s);
    }
    let _ = writeln!(
        s,
        "### Sequencer: MSB {GROUP_SEQUENCER}\n\n| LSB | Parameter | Range |\n|---|---|---|\n\
         | 0 | Tempo (ignored while following the host) | 30–300 BPM |\n\
         | 1 | Swing | 0–100 % |\n"
    );

    let _ = writeln!(
        s,
        "## Machine parameters\n\n\
         For each machine: the extended-map LSB, and the hardware CC as an offset from the \
         track's base CC (see the track table). *14-bit* parameters also accept NRPN MSB 0, \
         LSB = that CC, on the track's channel.\n"
    );
    for m in &defs.machines {
        if m.parameters.is_empty() || m.machine_type == "fx" {
            continue;
        }
        let _ = writeln!(s, "### {} (`{}`)\n", m.name, m.id);
        let _ = writeln!(
            s,
            "| NRPN LSB | Hardware CC | Parameter | Resolution |\n|---|---|---|---|"
        );
        for (i, p) in m.parameters.iter().enumerate() {
            let _ = writeln!(
                s,
                "| {} | base + {} | {} | {} |",
                MACHINE_PARAM_LSB as usize + i,
                p.ctrl,
                p.name,
                if p.param_type == "nrpm" {
                    "14-bit"
                } else {
                    "7-bit"
                }
            );
        }
        let _ = writeln!(s);
    }

    let _ = writeln!(
        s,
        "## Hardware map: tracks\n\n| Track | Name | Channel | Base CC | Machines |\n|---|---|---|---|---|"
    );
    for t in &defs.tracks {
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} |",
            t.index + 1,
            t.name,
            t.midichannel + 1,
            t.basecc,
            t.machines.join(", ")
        );
    }
    let _ = writeln!(
        s,
        "\nThe FX tracks' controllers set the matching global parameters above; ones the panel \
         has no control for go to the engine directly."
    );
    s
}

fn range_text(lo: i32, hi: i32) -> String {
    if (lo, hi) == (0, 1) {
        "off / on".to_string()
    } else {
        format!("{lo}–{hi}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nrpn_numbers_round_trip() {
        let mut targets = vec![
            Target::Seq(SeqParam::Tempo),
            Target::Seq(SeqParam::Swing),
            Target::Machine {
                track: 15,
                param: 19,
            },
        ];
        for t in 0..16 {
            for p in MixParam::ALL {
                targets.push(Target::Mix { track: t, param: p });
            }
        }
        targets.extend(GlobalParam::all().map(Target::Global));
        let mut numbers = std::collections::HashSet::new();
        for t in targets {
            assert_eq!(Target::from_nrpn(t.nrpn()), Some(t), "{t:?}");
            assert!(numbers.insert(t.nrpn()), "duplicate NRPN for {t:?}");
        }
        assert_eq!(Target::from_nrpn(0), None);
        assert_eq!(Target::from_nrpn((GROUP_DELAY as u16) << 7 | 100), None);
    }

    #[test]
    fn global_params_get_what_they_set() {
        let mut fx = GlobalFxState::default();
        for g in GlobalParam::all() {
            let (_, hi) = g.range();
            assert_eq!(g.set(&mut fx, hi), hi);
            assert_eq!(g.get(&fx), hi, "{g:?}");
            assert_eq!(g.set(&mut fx, -5), 0);
            assert_eq!(g.get(&fx), 0, "{g:?}");
            assert!(g.engine_id().len() < 64);
        }
    }

    #[test]
    fn every_firmware_fx_controller_with_a_panel_control_maps() {
        let defs = SynthDefinitions::load_embedded();
        let mut mapped = 0;
        for m in defs.machines.iter().filter(|m| m.machine_type == "fx") {
            for p in &m.parameters {
                if GlobalParam::from_hardware_fx(&m.id, &p.id).is_some() {
                    mapped += 1;
                }
            }
        }
        assert_eq!(mapped, 27);
    }

    #[test]
    fn scaling_hits_both_ends() {
        assert_eq!(scale14(0, -4095, 4095), -4095);
        assert_eq!(scale14(16383, -4095, 4095), 4095);
        assert_eq!(scale14(8192, 0, 1), 1);
        assert_eq!(scale14(8191, 0, 1), 0);
        assert_eq!(scale7(127, 0, 4095), 4095);
        assert_eq!(scale7(0, 30, 300), 30);
        assert_eq!(scale7(64, 0, 1), 1);
    }

    #[test]
    fn nrpn_parser_assembles_7_and_14_bit_values() {
        let mut p = NrpnParser::default();
        assert_eq!(
            p.feed(15, 6, 10),
            CcInput::Plain {
                ch: 15,
                cc: 6,
                value: 10
            }
        );
        assert_eq!(p.feed(15, 99, 17), CcInput::Consumed);
        assert_eq!(p.feed(15, 98, 1), CcInput::Consumed);
        let number = (17 << 7) | 1;
        assert_eq!(
            p.feed(15, 6, 64),
            CcInput::Nrpn {
                ch: 15,
                number,
                value: 64 << 7
            }
        );
        assert_eq!(
            p.feed(15, 38, 5),
            CcInput::Nrpn {
                ch: 15,
                number,
                value: (64 << 7) | 5
            }
        );
        // Other channels keep their own selection.
        assert_eq!(
            p.feed(0, 6, 1),
            CcInput::Plain {
                ch: 0,
                cc: 6,
                value: 1
            }
        );
        // Null RPN ends NRPN entry.
        p.feed(15, 101, 127);
        p.feed(15, 100, 127);
        assert_eq!(p.feed(15, 6, 3), CcInput::Consumed);
        assert_eq!(
            p.feed(15, 7, 3),
            CcInput::Plain {
                ch: 15,
                cc: 7,
                value: 3
            }
        );
    }

    #[test]
    fn sequencer_ccs() {
        assert_eq!(SeqCc::from_cc(20), Some(SeqCc::Mute(0)));
        assert_eq!(SeqCc::from_cc(35), Some(SeqCc::Mute(15)));
        assert_eq!(SeqCc::from_cc(36), None);
        assert_eq!(SeqCc::from_cc(55), Some(SeqCc::Solo(15)));
        assert_eq!(SeqCc::from_cc(102), Some(SeqCc::Transport));
        assert_eq!(SeqCc::from_cc(6), None);
    }

    /// Keeps docs/midi-implementation.md in step with the code.
    #[test]
    fn midi_chart_is_current() {
        let chart = implementation_chart(&SynthDefinitions::load_embedded());
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/midi-implementation.md");
        if std::env::var_os("UPDATE_MIDI_CHART").is_some() {
            std::fs::write(&path, &chart).expect("write chart");
        }
        // Windows checkouts may convert line endings.
        let on_disk = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(
            on_disk == chart,
            "docs/midi-implementation.md is out of date: run \
             `UPDATE_MIDI_CHART=1 cargo test -p tbd16-core midi_chart`"
        );
    }
}
