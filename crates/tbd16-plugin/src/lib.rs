//! nih-plug wrapper: VST3, CLAP, AUv2 (macOS, via clap-wrapper) and the standalone app.
//!
//! Threading model: one `Tbd16Runtime` behind a mutex, shared by the audio thread, the editor
//! and nih-plug's background task thread. The editor holds the lock only for in-memory work
//! (see `editor_common`). `process()` waits for it at most a quarter of a block and outputs
//! silence if it can't get it, so a long editor operation drops a block instead of stalling the
//! host. Host state save/restore goes through `RuntimeState`, off the audio thread.

mod editor_common;
#[cfg(not(target_os = "macos"))]
mod egui_editor;
#[cfg(target_os = "macos")]
mod macos_editor;

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use nih_plug::params::persist::PersistentField;
use nih_plug::prelude::*;
use parking_lot::Mutex;

use tbd16_core::ui_state::GlobalFxState;
use tbd16_core::{HostSync, HostTransport, PendingRecording, Tbd16Runtime, TimedMidi};
use tbd16_dsp::{CTAG_BLOCK_FRAMES, CTAG_NATIVE_SAMPLE_RATE};

/// Incoming MIDI events held for one block (and carried into the next if a block is skipped).
const MIDI_QUEUE_CAPACITY: usize = 1024;

pub struct Tbd16Plugin {
    params: Arc<Tbd16Params>,
    runtime: Arc<Mutex<Tbd16Runtime>>,
    sample_rate: f32,
    has_audio_input: bool,
    midi_in: Vec<TimedMidi>,
    /// Set by `reset()` when the editor held the lock; applied at the start of the next block.
    pending_reset: bool,
    host_sync: HostSync,
    last_master_gain: f32,
    last_delay_wet: f32,
    last_reverb_wet: f32,
    last_drive: f32,
    last_midi_out_all: bool,
}

#[derive(Params)]
pub struct Tbd16Params {
    #[persist = "tbd16-snapshot-json"]
    state: RuntimeState,

    #[id = "master_gain"]
    pub master_gain: FloatParam,

    #[id = "delay_wet"]
    pub delay_wet: FloatParam,

    #[id = "reverb_wet"]
    pub reverb_wet: FloatParam,

    #[id = "master_drive"]
    pub master_drive: FloatParam,

    #[id = "host_sync"]
    pub host_sync: BoolParam,

    #[id = "midi_out_all"]
    pub midi_out_all: BoolParam,

    /// Channel (1-16) of the extended NRPN map and the sequencer controls.
    #[id = "midi_ctrl_ch"]
    pub midi_control_channel: IntParam,
}

/// The whole runtime (patterns, kit, mixer, screen) as one persisted JSON string. Saving takes a
/// fresh snapshot, so the host always stores the current state whether or not the editor was
/// ever opened; loading restores it. nih-plug calls both from the host's main thread.
struct RuntimeState(Arc<Mutex<Tbd16Runtime>>);

impl<'a> PersistentField<'a, String> for RuntimeState {
    fn set(&self, json: String) {
        if let Err(err) = self.0.lock().restore_snapshot_json(&json) {
            nih_warn!("Ignoring saved state: {err}");
        }
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&String) -> R,
    {
        let json = self.0.lock().snapshot_json();
        f(&json)
    }
}

fn percent_param(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: 0.0, max: 1.0 })
        .with_unit("%")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
}

/// Host value (0..1) of an engine 0..4095 control.
fn unit(v: i32) -> f32 {
    v as f32 / 4095.0
}

/// Host defaults of the four global FX parameters: the runtime's own starting values, so a new
/// instance shows what it plays. Order: master level, FX1 delay, FX2 reverb, master drive.
fn fx_defaults() -> [f32; 4] {
    let fx = GlobalFxState::default();
    [
        unit(fx.master_level),
        unit(fx.delay_level),
        unit(fx.reverb_level),
        unit(fx.master_drive),
    ]
}

impl Tbd16Params {
    fn new(runtime: Arc<Mutex<Tbd16Runtime>>) -> Self {
        let [gain, delay, reverb, drive] = fx_defaults();
        Self {
            state: RuntimeState(runtime),
            master_gain: percent_param("Master Level", gain),
            delay_wet: percent_param("FX1 Delay", delay),
            reverb_wet: percent_param("FX2 Reverb", reverb),
            master_drive: percent_param("Master Drive", drive),
            host_sync: BoolParam::new("DAW Transport Sync", true),
            midi_out_all: BoolParam::new("MIDI Out All Tracks", false),
            midi_control_channel: IntParam::new(
                "MIDI Control Channel",
                16,
                IntRange::Linear { min: 1, max: 16 },
            )
            .non_automatable(),
        }
    }
}

/// Work the audio thread hands to nih-plug's background thread.
pub enum Task {
    /// The input-sampling buffer filled up; resample it and write the WAV.
    FinalizeRecording(PendingRecording),
}

impl Default for Tbd16Plugin {
    fn default() -> Self {
        // `Tbd16Runtime::new` fails only when the DSP engine itself can't be created (its memory
        // arena couldn't be allocated). Missing sample assets are reported on the OLED instead.
        // nih-plug constructs plugins through `Default`, so there is no error path to the host.
        let runtime = Tbd16Runtime::new().expect("create the DSP engine");
        let runtime = Arc::new(Mutex::new(runtime));
        let [gain, delay, reverb, drive] = fx_defaults();
        Self {
            params: Arc::new(Tbd16Params::new(runtime.clone())),
            runtime,
            sample_rate: 44_100.0,
            has_audio_input: false,
            midi_in: Vec::with_capacity(MIDI_QUEUE_CAPACITY),
            pending_reset: false,
            host_sync: HostSync::default(),
            last_master_gain: gain,
            last_delay_wet: delay,
            last_reverb_wet: reverb,
            last_drive: drive,
            last_midi_out_all: false,
        }
    }
}

impl Plugin for Tbd16Plugin {
    const NAME: &'static str = "ZS-16";
    const VENDOR: &'static str = "zerosize-audio";
    const URL: &'static str = "https://github.com/zerosize-audio/zs-16";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    // Stereo in/out plus an output-only layout for instrument tracks. Input audio only reaches
    // the engine when track 16 (audio input) is unmuted, or a CTAG effect plugin is loaded.
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: None,
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
    ];

    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const MIDI_OUTPUT: MidiConfig = MidiConfig::MidiCCs;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = ();
    type BackgroundTask = Task;

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn task_executor(&mut self) -> TaskExecutor<Self> {
        let runtime = self.runtime.clone();
        Box::new(move |task| match task {
            Task::FinalizeRecording(rec) => editor_common::finalize_recording(&runtime, rec),
        })
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        #[cfg(target_os = "macos")]
        {
            Some(Box::new(macos_editor::MacosTbd16Editor::new(
                self.runtime.clone(),
            )))
        }
        #[cfg(not(target_os = "macos"))]
        {
            egui_editor::create_cross_platform_editor(self.runtime.clone())
        }
    }

    fn initialize(
        &mut self,
        audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl InitContext<Self>,
    ) -> bool {
        // Saved state is restored by `RuntimeState::set`, not here: hosts call `initialize` again
        // on sample-rate or buffer-size changes, and restoring then would roll back live edits.
        self.sample_rate = buffer_config.sample_rate;
        self.has_audio_input = audio_io_layout.main_input_channels.is_some();
        self.runtime.lock().engine.set_sample_rate(self.sample_rate);
        // The engine runs in fixed 32-frame blocks at 44.1 kHz, which delays the output by one
        // block. Reporting it lets the host's delay compensation line the plugin up.
        let latency = CTAG_BLOCK_FRAMES as f32 * self.sample_rate / CTAG_NATIVE_SAMPLE_RATE;
        context.set_latency_samples(latency.round() as u32);
        true
    }

    fn reset(&mut self) {
        // CLAP calls `reset` on the audio thread, so never wait for the lock here.
        match self.runtime.try_lock() {
            Some(mut rt) => rt.sequencer.reset_playhead(),
            None => self.pending_reset = true,
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let num_samples = buffer.samples();
        if num_samples == 0 {
            return ProcessStatus::Normal;
        }

        while let Some(ev) = context.next_event() {
            let bytes = match ev {
                NoteEvent::NoteOn {
                    channel,
                    note,
                    velocity,
                    ..
                } => {
                    let vel = (velocity * 127.0).round().clamp(1.0, 127.0) as u8;
                    [0x90 | (channel & 0x0F), note & 0x7F, vel]
                }
                NoteEvent::NoteOff { channel, note, .. } => {
                    [0x80 | (channel & 0x0F), note & 0x7F, 0]
                }
                NoteEvent::MidiCC {
                    channel, cc, value, ..
                } => {
                    let v = (value * 127.0).round().clamp(0.0, 127.0) as u8;
                    [0xB0 | (channel & 0x0F), cc & 0x7F, v]
                }
                _ => continue,
            };
            push_midi(
                &mut self.midi_in,
                TimedMidi {
                    offset: ev.timing(),
                    bytes,
                },
            );
        }

        let budget =
            Duration::from_secs_f64(num_samples as f64 / self.sample_rate.max(1.0) as f64 / 4.0);
        let Some(mut rt) = self.runtime.try_lock_for(budget) else {
            // The editor is busy (switching CTAG plugin, restoring state). Drop this block rather
            // than stall the host, and keep its MIDI for the next block.
            for channel in buffer.as_slice() {
                channel.fill(0.0);
            }
            for ev in &mut self.midi_in {
                ev.offset = 0;
            }
            return ProcessStatus::KeepAlive;
        };

        if std::mem::take(&mut self.pending_reset) {
            rt.sequencer.reset_playhead();
        }

        let midi_out_all = self.params.midi_out_all.value();
        if midi_out_all != self.last_midi_out_all {
            self.last_midi_out_all = midi_out_all;
            rt.sequencer.midi_out_all_tracks = midi_out_all;
        }

        rt.midi_control_channel = (self.params.midi_control_channel.value() - 1).clamp(0, 15) as u8;

        // The standalone app's audio backend reports a transport that is always playing at a
        // fixed tempo, so there the panel's own PLAY button and tempo are in charge.
        let follow_host =
            self.params.host_sync.value() && context.plugin_api() != PluginApi::Standalone;
        let transport = context.transport();
        let (host_bpm, host_pos_beats) = self.host_sync.update(
            &mut rt,
            follow_host.then(|| HostTransport {
                playing: transport.playing,
                tempo_bpm: transport.tempo,
                pos_beats: transport.pos_beats(),
            }),
        );

        // Host parameters map onto the engine's 0..4095 global FX controls.
        let fx = [
            (
                self.params.master_gain.value(),
                &mut self.last_master_gain,
                "sum_lev",
            ),
            (
                self.params.delay_wet.value(),
                &mut self.last_delay_wet,
                "fx1_amount",
            ),
            (
                self.params.reverb_wet.value(),
                &mut self.last_reverb_wet,
                "fx2_amount",
            ),
            (
                self.params.master_drive.value(),
                &mut self.last_drive,
                "sum_drive",
            ),
        ];
        for (value, last, engine_id) in fx {
            if (value - *last).abs() > 1e-4 {
                *last = value;
                let v = (value * 4095.0).round() as i32;
                match engine_id {
                    "sum_lev" => rt.global_fx.master_level = v,
                    "fx1_amount" => rt.global_fx.delay_level = v,
                    "fx2_amount" => rt.global_fx.reverb_level = v,
                    _ => rt.global_fx.master_drive = v,
                }
                let _ = rt.engine.set_param(engine_id, v);
            }
        }

        let accept_in =
            self.has_audio_input && (!rt.engine.is_groovebox() || !rt.sequencer.tracks[15].muted);

        // Both layouts have exactly two output channels.
        if let [left, right] = buffer.as_slice() {
            rt.process_audio_synced(
                left,
                right,
                self.sample_rate,
                &self.midi_in,
                host_bpm,
                host_pos_beats,
                accept_in,
            );
        }
        self.midi_in.clear();

        let last_sample = num_samples as u32 - 1;
        for ev in rt.daw_midi_out.drain(..) {
            let timing = ev.offset.min(last_sample);
            let [status, d1, d2] = ev.bytes;
            let (channel, d1, d2) = (status & 0x0F, d1 & 0x7F, d2 & 0x7F);
            let event = match status & 0xF0 {
                0x90 if d2 > 0 => NoteEvent::NoteOn {
                    timing,
                    voice_id: None,
                    channel,
                    note: d1,
                    velocity: d2 as f32 / 127.0,
                },
                0x80 | 0x90 => NoteEvent::NoteOff {
                    timing,
                    voice_id: None,
                    channel,
                    note: d1,
                    velocity: 0.0,
                },
                0xB0 => NoteEvent::MidiCC {
                    timing,
                    channel,
                    cc: d1,
                    value: d2 as f32 / 127.0,
                },
                _ => continue,
            };
            context.send_event(event);
        }

        if let Some(rec) = rt.take_pending_recording() {
            context.execute_background(Task::FinalizeRecording(rec));
        }

        ProcessStatus::KeepAlive
    }
}

/// Queues `ev` without growing past `MIDI_QUEUE_CAPACITY` (so the audio thread never
/// allocates). When full, a note-off replaces the oldest queued note-on so no note hangs;
/// anything else is dropped.
fn push_midi(queue: &mut Vec<TimedMidi>, ev: TimedMidi) {
    if queue.len() < MIDI_QUEUE_CAPACITY {
        queue.push(ev);
        return;
    }
    let is_note_on = |e: &TimedMidi| e.bytes[0] & 0xF0 == 0x90 && e.bytes[2] > 0;
    if !is_note_on(&ev) && matches!(ev.bytes[0] & 0xF0, 0x80 | 0x90) {
        if let Some(i) = queue.iter().position(is_note_on) {
            queue.remove(i);
            queue.push(ev);
        }
    }
}

impl ClapPlugin for Tbd16Plugin {
    const CLAP_ID: &'static str = "com.zerosize-audio.zs16";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("16-track groovebox on the CTAG TBD DSP engine (TBD-compatible)");
    const CLAP_MANUAL_URL: Option<&'static str> =
        Some("https://github.com/zerosize-audio/zs-16#readme");
    const CLAP_SUPPORT_URL: Option<&'static str> =
        Some("https://github.com/zerosize-audio/zs-16/issues");
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::Instrument,
        ClapFeature::Synthesizer,
        ClapFeature::DrumMachine,
        ClapFeature::AudioEffect,
        ClapFeature::Stereo,
    ];
}

impl Vst3Plugin for Tbd16Plugin {
    const VST3_CLASS_ID: [u8; 16] = *b"ZerosizeZS16Grvb";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[
        Vst3SubCategory::Instrument,
        Vst3SubCategory::Synth,
        Vst3SubCategory::Drum,
        Vst3SubCategory::Fx,
    ];
}

nih_export_clap!(Tbd16Plugin);
// The trailing semicolon comes from `vst3_com::vtable` inside nih-plug's macro, not from this crate.
#[allow(semicolon_in_expressions_from_non_local_macros)]
mod vst3_export {
    use super::Tbd16Plugin;
    use nih_plug::prelude::*;
    nih_export_vst3!(Tbd16Plugin);
}

#[cfg(target_os = "macos")]
clap_wrapper::export_auv2!();

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(status: u8, note: u8, vel: u8) -> TimedMidi {
        TimedMidi {
            offset: 0,
            bytes: [status, note, vel],
        }
    }

    #[test]
    fn host_fx_defaults_are_what_the_runtime_starts_with() {
        let plugin = Tbd16Plugin::default();
        let rt = plugin.runtime.lock();
        let fx = &rt.global_fx;
        for (param, last, engine) in [
            (
                &plugin.params.master_gain,
                plugin.last_master_gain,
                fx.master_level,
            ),
            (
                &plugin.params.delay_wet,
                plugin.last_delay_wet,
                fx.delay_level,
            ),
            (
                &plugin.params.reverb_wet,
                plugin.last_reverb_wet,
                fx.reverb_level,
            ),
            (
                &plugin.params.master_drive,
                plugin.last_drive,
                fx.master_drive,
            ),
        ] {
            assert_eq!(param.default_plain_value(), last, "{}", param.name());
            assert_eq!(
                (param.value() * 4095.0).round() as i32,
                engine,
                "{}",
                param.name()
            );
        }
        assert!(plugin.params.host_sync.value());
        assert!(!plugin.params.midi_out_all.value());
        assert_eq!(plugin.params.midi_control_channel.value(), 16);
    }

    #[test]
    fn host_state_saves_and_restores_the_whole_runtime() {
        let plugin = Tbd16Plugin::default();
        plugin.runtime.lock().sequencer.bpm = 141.0;
        plugin.runtime.lock().sequencer.tracks[4].level = 777;
        let saved = plugin.params.state.map(|json| json.clone());

        let other = Tbd16Plugin::default();
        other.params.state.set(saved.clone());
        {
            let rt = other.runtime.lock();
            assert_eq!(rt.sequencer.bpm, 141.0);
            assert_eq!(rt.sequencer.tracks[4].level, 777);
        }
        // A damaged state is ignored rather than half-applied
        other.params.state.set("{not json".to_string());
        assert_eq!(other.runtime.lock().sequencer.bpm, 141.0);
        assert_eq!(other.params.state.map(|j| j.clone()), saved);
    }

    #[test]
    fn full_midi_queue_drops_note_ons_keeps_note_offs_and_never_grows() {
        let mut q = Vec::with_capacity(MIDI_QUEUE_CAPACITY);
        for i in 0..MIDI_QUEUE_CAPACITY {
            push_midi(&mut q, ev(0x90, (i % 128) as u8, 100));
        }
        let cap = q.capacity();

        push_midi(&mut q, ev(0x91, 1, 100));
        assert!(
            !q.iter().any(|e| e.bytes[0] == 0x91),
            "note-on into a full queue is dropped"
        );

        push_midi(&mut q, ev(0x80, 60, 0));
        assert_eq!(q.last().unwrap().bytes, [0x80, 60, 0]);
        assert_eq!(q.len(), MIDI_QUEUE_CAPACITY);
        assert_eq!(q.capacity(), cap);
    }
}
