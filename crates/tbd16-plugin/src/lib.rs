#[cfg(target_os = "macos")]
mod macos_editor;
#[cfg(not(target_os = "macos"))]
mod egui_editor;

use std::num::NonZeroU32;
use std::sync::Arc;

use nih_plug::prelude::*;
use parking_lot::Mutex;

use tbd16_core::{Tbd16Runtime, Tbd16Snapshot};

pub struct Tbd16Plugin {
    params: Arc<Tbd16Params>,
    runtime: Arc<Mutex<Tbd16Runtime>>,
    sample_rate: f32,
    has_audio_input: bool,
    midi_in_buf: Vec<u8>,
    last_host_playing: bool,
    last_master_gain: f32,
    last_delay_wet: f32,
    last_reverb_wet: f32,
    last_drive: f32,
    last_midi_out_all: bool,
}

#[derive(Params)]
pub struct Tbd16Params {
    #[persist = "tbd16-snapshot-json"]
    saved_state: Arc<Mutex<String>>,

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
}

impl Default for Tbd16Params {
    fn default() -> Self {
        Self {
            saved_state: Arc::new(Mutex::new(String::new())),
            master_gain: FloatParam::new(
                "Master Level",
                0.5,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_unit("%")
            .with_value_to_string(formatters::v2s_f32_percentage(0)),
            delay_wet: FloatParam::new(
                "FX1 Delay",
                0.37,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_unit("%")
            .with_value_to_string(formatters::v2s_f32_percentage(0)),
            reverb_wet: FloatParam::new(
                "FX2 Reverb",
                0.49,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_unit("%")
            .with_value_to_string(formatters::v2s_f32_percentage(0)),
            master_drive: FloatParam::new(
                "Master Drive",
                0.0,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_unit("%")
            .with_value_to_string(formatters::v2s_f32_percentage(0)),
            host_sync: BoolParam::new("DAW Transport Sync", true),
            midi_out_all: BoolParam::new("MIDI Out All Tracks", false),
        }
    }
}

impl Default for Tbd16Plugin {
    fn default() -> Self {
        let rt = Tbd16Runtime::new().expect("Failed to initialize the ctag-tbd runtime");
        Self {
            params: Arc::new(Tbd16Params::default()),
            runtime: Arc::new(Mutex::new(rt)),
            sample_rate: 44_100.0,
            has_audio_input: false,
            midi_in_buf: Vec::with_capacity(256),
            last_host_playing: false,
            last_master_gain: 0.5,
            last_delay_wet: 0.37,
            last_reverb_wet: 0.49,
            last_drive: 0.0,
            last_midi_out_all: false,
        }
    }
}

impl Plugin for Tbd16Plugin {
    const NAME: &'static str = "ZS-16";
    const VENDOR: &'static str = "zerosize-audio";
    const URL: &'static str = "https://github.com/zerosize-audio/tbd-16";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    // Clean 2-in / 2-out stereo layout so every VST3 host (VCV Rack HOST & HOST-FX, Ableton,
    // Logic, Reaper) succeeds on setBusArrangements(kResultOk). Input buffers are automatically
    // zeroed whenever Track 16 (Input) is muted in GrooveBoxRack so host clock/noise never leaks!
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
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        #[cfg(target_os = "macos")]
        {
            Some(Box::new(macos_editor::MacosTbd16Editor::new(
                self.runtime.clone(),
                self.params.saved_state.clone(),
            )))
        }
        #[cfg(not(target_os = "macos"))]
        {
            egui_editor::create_cross_platform_editor(
                self.runtime.clone(),
                self.params.saved_state.clone(),
            )
        }
    }

    fn initialize(
        &mut self,
        audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        self.sample_rate = buffer_config.sample_rate;
        self.has_audio_input = audio_io_layout.main_input_channels.is_some();
        let saved = self.params.saved_state.lock().clone();
        let mut rt = self.runtime.lock();
        rt.engine.set_sample_rate(self.sample_rate);
        if !saved.is_empty() {
            if let Ok(snap) = serde_json::from_str::<Tbd16Snapshot>(&saved) {
                rt.restore_snapshot(snap);
            }
        }
        true
    }

    fn reset(&mut self) {
        if let Some(mut rt) = self.runtime.try_lock() {
            rt.sequencer.reset_playhead();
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

        self.midi_in_buf.clear();
        while let Some(ev) = context.next_event() {
            match ev {
                NoteEvent::NoteOn {
                    channel,
                    note,
                    velocity,
                    ..
                } => {
                    let vel = (velocity * 127.0).round().clamp(1.0, 127.0) as u8;
                    self.midi_in_buf
                        .extend_from_slice(&[0x90 | (channel & 0x0F), note & 0x7F, vel]);
                }
                NoteEvent::NoteOff { channel, note, .. } => {
                    self.midi_in_buf
                        .extend_from_slice(&[0x80 | (channel & 0x0F), note & 0x7F, 0]);
                }
                NoteEvent::MidiCC {
                    channel,
                    cc,
                    value,
                    ..
                } => {
                    let v = (value * 127.0).round().clamp(0.0, 127.0) as u8;
                    self.midi_in_buf
                        .extend_from_slice(&[0xB0 | (channel & 0x0F), cc & 0x7F, v]);
                }
                _ => {}
            }
        }

        let transport = context.transport();
        let host_sync = self.params.host_sync.value();
        let host_bpm = if host_sync {
            transport.tempo.map(|t| t as f32)
        } else {
            None
        };

        let mg = self.params.master_gain.value();
        let dw = self.params.delay_wet.value();
        let rw = self.params.reverb_wet.value();
        let dr = self.params.master_drive.value();
        let midi_out_all = self.params.midi_out_all.value();

        let mut rt = self.runtime.lock();

        if midi_out_all != self.last_midi_out_all {
            self.last_midi_out_all = midi_out_all;
            rt.sequencer.midi_out_all_tracks = midi_out_all;
        }

        let mut host_pos_beats = None;
        if host_sync {
            if transport.playing && !self.last_host_playing {
                rt.sequencer.playing = true;
                rt.sequencer.reset_playhead();
                rt.state_rev = rt.state_rev.wrapping_add(1);
            } else if !transport.playing && self.last_host_playing {
                rt.sequencer.playing = false;
                rt.stop_all_notes();
                rt.sequencer.reset_playhead();
                rt.state_rev = rt.state_rev.wrapping_add(1);
            }
            self.last_host_playing = transport.playing;
            if transport.playing {
                host_pos_beats = transport.pos_beats();
            }
        }

        if (mg - self.last_master_gain).abs() > 1e-4 {
            self.last_master_gain = mg;
            let v = (mg * 4095.0).round() as i32;
            rt.global_fx.master_level = v;
            let _ = rt.engine.set_param("sum_lev", v);
        }
        if (dw - self.last_delay_wet).abs() > 1e-4 {
            self.last_delay_wet = dw;
            let v = (dw * 4095.0).round() as i32;
            rt.global_fx.delay_level = v;
            let _ = rt.engine.set_param("fx1_amount", v);
        }
        if (rw - self.last_reverb_wet).abs() > 1e-4 {
            self.last_reverb_wet = rw;
            let v = (rw * 4095.0).round() as i32;
            rt.global_fx.reverb_level = v;
            let _ = rt.engine.set_param("fx2_amount", v);
        }
        if (dr - self.last_drive).abs() > 1e-4 {
            self.last_drive = dr;
            let v = (dr * 4095.0).round() as i32;
            rt.global_fx.master_drive = v;
            let _ = rt.engine.set_param("sum_drive", v);
        }

        // Only accept external host audio when Track 16 (Audio Input) is explicitly unmuted,
        // or when a standalone CTAG audio-effect plugin is loaded.
        let accept_in = self.has_audio_input
            && (!rt.engine.is_groovebox() || !rt.sequencer.tracks[15].muted);

        let channels = buffer.as_slice();
        if channels.len() >= 2 {
            let (left_slice, rest) = channels.split_at_mut(1);
            let left = &mut left_slice[0][..num_samples];
            let right = &mut rest[0][..num_samples];
            rt.process_audio_synced(
                left,
                right,
                self.sample_rate,
                &self.midi_in_buf,
                host_bpm,
                host_pos_beats,
                accept_in,
            );
        } else if channels.len() == 1 {
            let mut dummy_r = vec![0.0f32; num_samples];
            let left = &mut channels[0][..num_samples];
            rt.process_audio_synced(
                left,
                &mut dummy_r,
                self.sample_rate,
                &self.midi_in_buf,
                host_bpm,
                host_pos_beats,
                accept_in,
            );
        }

        // Emit sequencer MIDI Out events back to the host DAW (extdrum/extsynth tracks, or all tracks when enabled)
        if !rt.daw_midi_out.is_empty() {
            let mut i = 0;
            while i + 2 < rt.daw_midi_out.len() {
                let st = rt.daw_midi_out[i];
                let d1 = rt.daw_midi_out[i + 1] & 0x7F;
                let d2 = rt.daw_midi_out[i + 2] & 0x7F;
                let ch = st & 0x0F;
                match st & 0xF0 {
                    0x90 if d2 > 0 => {
                        context.send_event(NoteEvent::NoteOn {
                            timing: 0,
                            voice_id: None,
                            channel: ch,
                            note: d1,
                            velocity: d2 as f32 / 127.0,
                        });
                        i += 3;
                    }
                    0x80 | 0x90 => {
                        context.send_event(NoteEvent::NoteOff {
                            timing: 0,
                            voice_id: None,
                            channel: ch,
                            note: d1,
                            velocity: 0.0,
                        });
                        i += 3;
                    }
                    0xB0 => {
                        context.send_event(NoteEvent::MidiCC {
                            timing: 0,
                            channel: ch,
                            cc: d1,
                            value: d2 as f32 / 127.0,
                        });
                        i += 3;
                    }
                    _ => i += 1,
                }
            }
            rt.daw_midi_out.clear();
        }

        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Tbd16Plugin {
    const CLAP_ID: &'static str = "com.zerosize-audio.zs16";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("16-track groovebox on the CTAG TBD DSP engine (TBD-compatible)");
    const CLAP_MANUAL_URL: Option<&'static str> = Some("https://github.com/zerosize-audio/tbd-16#readme");
    const CLAP_SUPPORT_URL: Option<&'static str> = Some("https://github.com/zerosize-audio/tbd-16/issues");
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
nih_export_vst3!(Tbd16Plugin);

#[cfg(target_os = "macos")]
clap_wrapper::export_auv2!();
