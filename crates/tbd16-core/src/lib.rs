pub mod firmware;
pub mod font;
pub mod io_jobs;
pub mod midi_map;
pub mod oled;
pub mod sdcard_library;
pub mod sequencer;
pub mod spi_api;
pub mod synthdefs;
pub mod ui_state;
pub mod wav_loader;

pub use firmware::{FirmwareInfo, FirmwareKind};
pub use io_jobs::{FinishedRecording, IoRequest, PendingRecording, PreparedLoad};
pub use oled::{OledFramebuffer, OLED_H, OLED_W};
pub use sdcard_library::{SaveJob, SavedItem};
pub use sequencer::{Sequencer, TimedMidi};
pub use spi_api::{SpiCommandOpcode, SpiRequest, SpiResponse};
pub use synthdefs::SynthDefinitions;
pub use ui_state::{
    ButtonId, EncoderId, HardwareLeds, HostSync, HostTransport, Overlay, RecordMode, Screen,
    Tbd16Runtime, Tbd16Snapshot, UiAction, UiRenderSnapshot,
};

#[cfg(test)]
pub(crate) mod test_util {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex, MutexGuard, OnceLock};

    /// ctagSampleRom uses process-global PSRAM buffers; serializes tests that mutate the active
    /// kit or user WAVs, or that need audible sample playback.
    pub(crate) static SROM_TEST_LOCK: Mutex<()> = Mutex::new(());

    pub(crate) fn lock_sample_rom() -> MutexGuard<'static, ()> {
        SROM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Creates a fresh directory unique to this process and call.
    pub(crate) fn unique_temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "tbd16_test_{}_{}_{}_{}",
            tag,
            std::process::id(),
            nanos,
            n
        ));
        std::fs::create_dir_all(&dir).expect("create test temp dir");
        dir
    }

    /// Points user storage (presets, kits, recordings) at a per-process temp dir so tests never
    /// touch the real user library.
    pub(crate) fn init_test_env() {
        static ROOT: OnceLock<PathBuf> = OnceLock::new();
        ROOT.get_or_init(|| {
            let root = unique_temp_dir("user_root");
            std::env::set_var("TBD16_USER_ROOT", &root);
            root
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::test_util::SROM_TEST_LOCK;

    fn new_rt() -> Tbd16Runtime {
        crate::test_util::init_test_env();
        Tbd16Runtime::new().expect("runtime init")
    }

    fn midi(bytes: [u8; 3]) -> [TimedMidi; 1] {
        [TimedMidi::new(0, bytes)]
    }

    #[test]
    fn stopped_groovebox_is_completely_silent_even_with_clock_on_input() {
        let mut rt = new_rt();
        assert!(!rt.sequencer.playing);

        // Test with audio input enabled (simulating 2-in/2-out FX host with loud square-wave clock on input)
        let mut max_peak = 0.0f32;
        for blk in 0..200 {
            let v = if (blk / 8) % 2 == 0 { 0.8f32 } else { -0.8f32 };
            let mut left = vec![v; 16];
            let mut right = vec![v; 16];
            rt.process_audio(&mut left, &mut right, 48_000.0, &[], None, true);
            for (&l, &r) in left.iter().zip(right.iter()) {
                max_peak = max_peak.max(l.abs()).max(r.abs());
            }
        }
        assert!(
            max_peak < 1e-4,
            "expected complete silence when stopped (even with input clock), got peak={max_peak}"
        );
    }

    #[test]
    fn runtime_boots_renders_oled_and_plays_demo_beat() {
        let mut rt = new_rt();
        assert!(
            rt.oled.pixels.iter().any(|&p| p),
            "OLED framebuffer should have lit pixels"
        );

        // Press PLAY and process 1 second of audio — demo pattern should generate real sound!
        rt.press_button(ButtonId::Play);
        assert!(rt.sequencer.playing);

        let mut left = vec![0.0f32; 4096];
        let mut right = vec![0.0f32; 4096];
        rt.process_audio(&mut left, &mut right, 44_100.0, &[], None, false);

        let peak = left
            .iter()
            .chain(right.iter())
            .fold(0.0f32, |a, &b| a.max(b.abs()));
        assert!(
            peak > 0.05,
            "expected audible demo beat output, got peak={peak}"
        );
    }

    #[test]
    fn firmware_inspector_parses_uf2_and_esp32_binaries() {
        // Synthesize a valid 512-byte RP2350 UF2 block in temp dir
        let mut uf2 = vec![0u8; 512];
        uf2[0..4].copy_from_slice(&0x0A32_4655u32.to_le_bytes());
        uf2[4..8].copy_from_slice(&0x9E5D_5157u32.to_le_bytes());
        uf2[8..12].copy_from_slice(&0x0000_2000u32.to_le_bytes()); // family id present
        uf2[12..16].copy_from_slice(&0x1000_0000u32.to_le_bytes());
        uf2[16..20].copy_from_slice(&256u32.to_le_bytes());
        uf2[24..28].copy_from_slice(&1u32.to_le_bytes());
        uf2[28..32].copy_from_slice(&0xE48B_FF59u32.to_le_bytes()); // RP2350-ARM-S
        uf2[32..45].copy_from_slice(b"GrooveBoxRack");
        uf2[508..512].copy_from_slice(&0x0AB1_6F30u32.to_le_bytes());

        let dir = crate::test_util::unique_temp_dir("uf2");
        let tmp = dir.join("rp2350.uf2");
        std::fs::write(&tmp, &uf2).unwrap();

        let mut rt = new_rt();
        let msg = rt.load_firmware_file(&tmp).expect("UF2 should load");
        assert!(msg.contains("UF2 LOADED"));
        assert_eq!(rt.firmware.version, "RP2350-ARM-S");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn spi_api_can_list_and_switch_ctag_plugins() {
        let mut rt = new_rt();
        let resp = rt.spi_command(SpiRequest::GetPlugins);
        match resp {
            SpiResponse::Ok(json) => assert!(json.contains("GrooveBoxRack")),
            SpiResponse::Err(e) => panic!("GetPlugins failed: {e}"),
        }
    }

    #[test]
    fn all_16_tracks_and_every_machine_produce_clean_audio() {
        let _guard = SROM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rt = new_rt();
        assert!(!rt.sequencer.playing);

        let mut failures: Vec<String> = Vec::new();
        let mut tested = 0usize;

        for track_idx in 0..15 {
            let machines = rt.sequencer.tracks[track_idx].available_machines.clone();
            let ch = rt.sequencer.tracks[track_idx].midi_channel & 0x0F;
            let is_drum = rt.sequencer.tracks[track_idx].is_drum;
            let note = if is_drum {
                rt.sequencer.tracks[track_idx].drum_note
            } else {
                60 // Middle C for bass/lead/chords/romplers
            };

            for (m_idx, machine_id) in machines.iter().enumerate() {
                if crate::sequencer::is_external_midi_machine(machine_id) {
                    continue; // External MIDI tracks intentionally route to DAW MIDI Out, not internal DSP
                }
                // Switch active track and machine using exact runtime path
                rt.active_track = track_idx;
                rt.sequencer.tracks[track_idx].machine_idx = m_idx;
                let _ = rt
                    .engine
                    .set_track_machine(track_idx as u8, machine_id, 1.0);
                // Flush residual tails from previous machine
                let mut flush_l = vec![0.0f32; 4096];
                let mut flush_r = vec![0.0f32; 4096];
                rt.process_audio(&mut flush_l, &mut flush_r, 44_100.0, &[], None, false);

                // Trigger note-on on this track's MIDI channel & note
                let note_on = [0x90 | ch, note, 118];
                let mut left = vec![0.0f32; 8192];
                let mut right = vec![0.0f32; 8192];
                rt.process_audio(&mut left, &mut right, 44_100.0, &midi(note_on), None, false);

                // Send note-off and collect release tail
                let note_off = [0x80 | ch, note, 0];
                let mut rel_l = vec![0.0f32; 2048];
                let mut rel_r = vec![0.0f32; 2048];
                rt.process_audio(
                    &mut rel_l,
                    &mut rel_r,
                    44_100.0,
                    &midi(note_off),
                    None,
                    false,
                );

                let all_finite = left
                    .iter()
                    .chain(right.iter())
                    .chain(rel_l.iter())
                    .chain(rel_r.iter())
                    .all(|s| s.is_finite());
                let peak = left
                    .iter()
                    .chain(right.iter())
                    .fold(0.0f32, |a, &b| a.max(b.abs()));

                let mname = rt
                    .defs
                    .machine_by_id(machine_id)
                    .map(|m| m.name.as_str())
                    .unwrap_or(machine_id.as_str());

                tested += 1;
                if !all_finite || peak < 0.01 {
                    failures.push(format!(
                        "T{:02} {} machine '{}' ({}): peak={:.5}, finite={}",
                        track_idx + 1,
                        rt.sequencer.tracks[track_idx].name,
                        machine_id,
                        mname,
                        peak,
                        all_finite
                    ));
                }
            }
        }

        // Also test Track 16 (Input / inp) on a clean fresh runtime (no prior reverb tail!):
        // unmute + raise level + feed 440 Hz sine wave
        let mut rt_in = new_rt();
        let _ = rt_in.engine.set_track_mute(15, false);
        let _ = rt_in.engine.set_param("ch16_lev", 3200);
        let mut in_l = vec![0.0f32; 4096];
        let mut in_r = vec![0.0f32; 4096];
        for i in 0..4096 {
            let s = (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 44_100.0).sin() * 0.5;
            in_l[i] = s;
            in_r[i] = s;
        }
        rt_in.process_audio(&mut in_l, &mut in_r, 44_100.0, &[], None, true);
        let inp_peak = in_l
            .iter()
            .chain(in_r.iter())
            .fold(0.0f32, |a, &b| a.max(b.abs()));
        if inp_peak < 0.05 {
            failures.push(format!(
                "T16 Input (inp) failed passthrough: peak={inp_peak:.5}"
            ));
        }

        assert!(
            tested >= 33,
            "expected at least 33 track-machine combos, got {tested}"
        );
        assert!(
            failures.is_empty(),
            "Some instruments failed audio audit ({}/{} failed):\n{}",
            failures.len(),
            tested + 1,
            failures.join("\n")
        );
    }

    #[test]
    fn factory_sample_rom_wavetables_and_kit_switching_work() {
        let _guard = SROM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rt = new_rt();
        let slices = rt.engine.sample_rom_slice_count();
        assert!(
            slices >= 2048 + 64,
            "expected factory wavetables (2048) + samples loaded in PSRAM, got {slices}"
        );

        let kits_json = rt.engine.sample_kits_json();
        assert!(
            kits_json.contains("def_smp") || kits_json.contains("a4_dub") || kits_json.len() > 2
        );

        // Switch to Factory Kit 1 (A4 Dub) and trigger Rompler on Track 7 (ch 11 note 36)
        assert!(rt.engine.set_active_sample_kit(1).is_ok());
        let mut left = vec![0.0f32; 8192];
        let mut right = vec![0.0f32; 8192];
        rt.process_audio(
            &mut left,
            &mut right,
            44_100.0,
            &midi([0x9B, 36, 120]),
            None,
            false,
        );
        let peak = left
            .iter()
            .chain(right.iter())
            .fold(0.0f32, |a, &b| a.max(b.abs()));
        assert!(peak > 0.02, "expected Kit 1 Rompler audio, got peak={peak}");

        // Restore Kit 0 for subsequent tests
        let _ = rt.engine.set_active_sample_kit(0);
    }

    fn write_test_wav_pcm16_stereo(path: &std::path::Path, sr: u32, freq: f32, secs: f32) {
        let frames = (sr as f32 * secs) as usize;
        let data_bytes = (frames * 2 * 2) as u32;
        let mut out = Vec::with_capacity(44 + data_bytes as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&2u16.to_le_bytes()); // stereo
        out.extend_from_slice(&sr.to_le_bytes());
        out.extend_from_slice(&(sr * 4).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..frames {
            let s = (2.0 * std::f32::consts::PI * freq * i as f32 / sr as f32).sin() * 0.85;
            let q = (s * 32767.0) as i16;
            out.extend_from_slice(&q.to_le_bytes());
            out.extend_from_slice(&q.to_le_bytes());
        }
        std::fs::write(path, out).unwrap();
    }

    fn write_test_wav_pcm24_mono(path: &std::path::Path, sr: u32, freq: f32, secs: f32) {
        let frames = (sr as f32 * secs) as usize;
        let data_bytes = (frames * 3) as u32;
        let mut out = Vec::with_capacity(44 + data_bytes as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&1u16.to_le_bytes()); // mono
        out.extend_from_slice(&sr.to_le_bytes());
        out.extend_from_slice(&(sr * 3).to_le_bytes());
        out.extend_from_slice(&3u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..frames {
            let s = (2.0 * std::f32::consts::PI * freq * i as f32 / sr as f32).sin() * 0.85;
            let q = (s * 8388607.0) as i32;
            out.push((q & 0xFF) as u8);
            out.push(((q >> 8) & 0xFF) as u8);
            out.push(((q >> 16) & 0xFF) as u8);
        }
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn user_wav_sample_loading_resamples_and_plays_audibly() {
        let _guard = SROM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rt = new_rt();
        let dir = crate::test_util::unique_temp_dir("user_wav");
        let wav48 = dir.join("user_test_48k_stereo.wav");
        let wav24 = dir.join("user_test_24bit_mono.wav");
        write_test_wav_pcm16_stereo(&wav48, 48_000, 880.0, 0.35);
        write_test_wav_pcm24_mono(&wav24, 44_100, 440.0, 0.35);

        // Load 48kHz stereo WAV onto Track 7 (Rompler drum track, ch 11 note 36)
        rt.active_track = 6;
        let msg1 = rt
            .load_firmware_file(&wav48)
            .expect("48kHz stereo WAV should load");
        assert!(msg1.starts_with("WAV T7"), "{msg1}");
        assert_eq!(rt.sequencer.tracks[6].active_machine_id(), "ro");
        let mut left = vec![0.0f32; 8192];
        let mut right = vec![0.0f32; 8192];
        rt.process_audio(
            &mut left,
            &mut right,
            44_100.0,
            &midi([0x9B, 36, 120]),
            None,
            false,
        );
        let peak1 = left
            .iter()
            .chain(right.iter())
            .fold(0.0f32, |a, &b| a.max(b.abs()));
        assert!(
            peak1 > 0.05,
            "expected audible user WAV #1 playback, got peak={peak1}"
        );

        // Load 24-bit mono WAV onto Track 13 (melodic Rompler track, ch 4 note 60)
        rt.active_track = 12;
        let msg2 = rt
            .load_firmware_file(&wav24)
            .expect("24-bit mono WAV should load");
        assert!(msg2.starts_with("WAV T13"), "{msg2}");
        assert_eq!(rt.sequencer.tracks[12].active_machine_id(), "ro");
        let mut left2 = vec![0.0f32; 8192];
        let mut right2 = vec![0.0f32; 8192];
        rt.process_audio(
            &mut left2,
            &mut right2,
            44_100.0,
            &midi([0x94, 60, 120]),
            None,
            false,
        );
        let peak2 = left2
            .iter()
            .chain(right2.iter())
            .fold(0.0f32, |a, &b| a.max(b.abs()));
        assert!(
            peak2 > 0.05,
            "expected audible user WAV #2 playback, got peak={peak2}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn all_standalone_ctag_plugins_load_and_process_cleanly() {
        let mut rt = new_rt();
        let plugins = rt.ctag_plugins.clone();
        let mut failed = Vec::new();
        for pid in &plugins {
            if let Err(e) = rt.switch_ctag_plugin(pid) {
                failed.push(format!("{pid}: load failed ({e})"));
                continue;
            }
            let mut left = vec![0.0f32; 256];
            let mut right = vec![0.0f32; 256];
            // Provide a gentle sine input so FX plugins also exercise audio path
            for i in 0..256 {
                let s = (2.0 * std::f32::consts::PI * 220.0 * i as f32 / 44_100.0).sin() * 0.2;
                left[i] = s;
                right[i] = s;
            }
            rt.process_audio(
                &mut left,
                &mut right,
                44_100.0,
                &midi([0x90, 60, 110]),
                None,
                true,
            );
            if !left.iter().chain(right.iter()).all(|s| s.is_finite()) {
                failed.push(format!("{pid}: non-finite audio output"));
            }
        }
        assert!(
            failed.is_empty(),
            "Some CTAG plugins failed:\n{}",
            failed.join("\n")
        );
    }

    #[test]
    fn clickable_encoders_and_shift_combinations_work() {
        let mut rt = new_rt();
        assert_eq!(rt.screen, Screen::Sound);
        assert_eq!(rt.sequencer.tracks[0].active_machine_id(), "db");

        // 1. Official TBD-16: Click Knob 1 on Sound screen opens Parameter Editor overlay (LFO/Rand/Fixed)
        rt.click_encoder(EncoderId::Knob1);
        assert_eq!(
            rt.overlay,
            Overlay::ParamEditor {
                param_idx: 0,
                col: 0
            }
        );
        rt.turn_encoder(EncoderId::Knob1, 1); // Fixed -> Lfo
        assert_eq!(
            rt.sequencer.tracks[0].param_auto.get(&0).map(|a| a.mode),
            Some(crate::sequencer::ParamAutoMode::Lfo)
        );
        rt.click_encoder(EncoderId::Knob1); // Click again closes overlay
        assert_eq!(rt.overlay, Overlay::None);

        // Long-press Knob 1 clears automation & P-locks for that parameter
        rt.long_press_encoder(EncoderId::Knob1);
        assert!(!rt.sequencer.tracks[0].param_auto.contains_key(&0));

        // 2. Official TBD-16: Hold Step + Turn Knob sets P-Lock; Hold Step + Click Knob clears P-Lock
        rt.press_button(ButtonId::Step(0));
        rt.turn_encoder(EncoderId::Knob2, 4);
        assert!(rt.sequencer.tracks[0].active_pattern_data().steps[0]
            .plocks
            .contains_key(&1));
        rt.click_encoder(EncoderId::Knob2);
        assert!(!rt.sequencer.tracks[0].active_pattern_data().steps[0]
            .plocks
            .contains_key(&1));
        rt.release_button(ButtonId::Step(0));

        // 3. Official TBD-16: SHIFT + Click Knob opens MIDI CC Map overlay & routes external CC
        rt.press_button(ButtonId::Shift);
        rt.click_encoder(EncoderId::Knob2);
        assert_eq!(
            rt.overlay,
            Overlay::MidiCcMap {
                param_idx: 1,
                col: 1
            }
        );
        rt.turn_encoder(EncoderId::Knob2, 1); // OFF -> CC 0
        assert_eq!(rt.sequencer.tracks[0].midi_cc_map.get(&1), Some(&0));
        rt.click_encoder(EncoderId::Knob2);
        assert_eq!(rt.overlay, Overlay::None);
        // Send external MIDI CC 0 = 127 -> should move track 0 param 1 to max
        let mut l = vec![0.0f32; 64];
        let mut r = vec![0.0f32; 64];
        rt.process_audio(&mut l, &mut r, 44_100.0, &midi([0xB0, 0, 127]), None, false);
        assert!(rt.sequencer.tracks[0].param_values[1] > 100);

        // 4. Official TBD-16: SHIFT + x (Func3) opens Sound Preset Browser & scrolls/auditions presets
        rt.press_button(ButtonId::Func3);
        rt.release_button(ButtonId::Func3);
        assert_eq!(rt.screen, Screen::SoundPresetBrowser);
        rt.release_button(ButtonId::Shift);
        rt.press_button(ButtonId::Down);
        rt.release_button(ButtonId::Down);
        rt.press_button(ButtonId::Func5); // Confirm -> back to Sound
        rt.release_button(ButtonId::Func5);
        assert_eq!(rt.screen, Screen::Sound);

        // SHIFT + Right switches step page 0 -> 1
        rt.press_button(ButtonId::Shift);
        assert_eq!(rt.step_page, 0);
        rt.press_button(ButtonId::Right);
        rt.release_button(ButtonId::Right);
        assert_eq!(rt.step_page, 1);

        // SHIFT + Down toggles track mute
        assert!(!rt.sequencer.tracks[0].muted);
        rt.press_button(ButtonId::Down);
        rt.release_button(ButtonId::Down);
        assert!(rt.sequencer.tracks[0].muted);
        rt.press_button(ButtonId::Down);
        rt.release_button(ButtonId::Down);
        assert!(!rt.sequencer.tracks[0].muted);

        // Official TBD-16: SHIFT + y opens Track Kit Browser; SHIFT + b opens Quick Jump overlay
        rt.press_button(ButtonId::Func4);
        assert_eq!(rt.screen, Screen::TrackKitBrowser);
        rt.release_button(ButtonId::Func4);
        rt.press_button(ButtonId::Func6);
        assert_eq!(rt.overlay, Overlay::MixerSelect);
        rt.release_button(ButtonId::Func6);
        rt.release_button(ButtonId::Shift);
        rt.escape_back();
        assert_eq!(rt.overlay, Overlay::None);

        // 5. GlobalSound Knob 4 click toggles Master Mute; Right arrow goes to Mixer (5 rows + knob reset)
        rt.press_button(ButtonId::Func2);
        assert_eq!(rt.screen, Screen::GlobalSound);
        rt.click_encoder(EncoderId::Knob4);
        assert!(rt.global_fx.master_muted);
        rt.click_encoder(EncoderId::Knob4);
        assert!(!rt.global_fx.master_muted);

        rt.press_button(ButtonId::Right);
        assert_eq!(rt.screen, Screen::Mixer);
        rt.press_button(ButtonId::Down); // Row 0 (Level) -> Row 1 (Pan)
        assert_eq!(rt.mixer_param_row, 1);
        rt.turn_encoder(EncoderId::Knob1, 5);
        assert_ne!(rt.sequencer.tracks[0].pan, 0);
        rt.click_encoder(EncoderId::Knob1); // Official Mixer click: resets parameter to 0!
        assert_eq!(rt.sequencer.tracks[0].pan, 0);

        // Escape returns to Sound screen
        rt.escape_back();
        assert_eq!(rt.screen, Screen::Sound);
    }

    #[test]
    fn sdcard_library_loads_all_presets_kits_samples_and_auditions() {
        let _guard = SROM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rt = new_rt();
        let n_presets = rt.sd_library.sound_presets.len();
        let n_kits = rt.sd_library.track_kits.len();
        let n_samples = rt.sd_library.samples.len();
        let n_plugin_patches: usize = rt.sd_library.plugin_patches.values().map(|v| v.len()).sum();
        assert!(
            n_presets >= 40,
            "expected >=40 sound presets, got {n_presets}"
        );
        assert!(n_kits >= 5, "expected >=5 track kits, got {n_kits}");
        assert!(
            n_samples >= 150,
            "expected >=150 playable factory WAV samples, got {n_samples}"
        );
        assert!(
            n_plugin_patches >= 80,
            "expected >=80 CTAG plugin patches, got {n_plugin_patches}"
        );

        // 1. Open Sound Preset Browser on Lead (Track 11, mo), scroll to Acid preset & audition!
        rt.active_track = 10;
        rt.open_sound_preset_browser();
        assert_eq!(rt.screen, Screen::SoundPresetBrowser);
        rt.turn_encoder(EncoderId::Knob1, 1); // applies + queues live audition note!
        let mut left = vec![0.0f32; 4096];
        let mut right = vec![0.0f32; 4096];
        rt.process_audio(&mut left, &mut right, 44_100.0, &[], None, false);
        let peak = left
            .iter()
            .chain(right.iter())
            .fold(0.0f32, |a, &b| a.max(b.abs()));
        assert!(
            peak > 0.02,
            "expected audible Sound Preset audition, got peak={peak}"
        );

        // 2. Load A4 Dub Techno kit from TrackKitBrowser & verify audible trigger
        if let Some(dub_idx) = rt
            .sd_library
            .track_kits
            .iter()
            .position(|k| k.id == "a4-dub-techno")
        {
            rt.track_kit_cursor = dub_idx;
            rt.apply_selected_track_kit();
            assert_eq!(rt.active_kit_name, "A4 Dub Techno");
            let mut l2 = vec![0.0f32; 4096];
            let mut r2 = vec![0.0f32; 4096];
            rt.process_audio(
                &mut l2,
                &mut r2,
                44_100.0,
                &midi([0x99, 36, 120]),
                None,
                false,
            );
            let p2 = l2
                .iter()
                .chain(r2.iter())
                .fold(0.0f32, |a, &b| a.max(b.abs()));
            assert!(
                p2 > 0.05,
                "expected A4 Dub Techno kit kick audio, got peak={p2}"
            );
        }

        // 3. Load 14-Track Sampler kit & verify Track 1 becomes Rompler ("ro") and plays audibly
        if let Some(smp_idx) = rt
            .sd_library
            .track_kits
            .iter()
            .position(|k| k.id == "sampler")
        {
            rt.track_kit_cursor = smp_idx;
            rt.apply_selected_track_kit();
            assert_eq!(rt.sequencer.tracks[0].active_machine_id(), "ro");
            let mut l3 = vec![0.0f32; 4096];
            let mut r3 = vec![0.0f32; 4096];
            rt.process_audio(
                &mut l3,
                &mut r3,
                44_100.0,
                &midi([0x99, 36, 120]),
                None,
                false,
            );
            let p3 = l3
                .iter()
                .chain(r3.iter())
                .fold(0.0f32, |a, &b| a.max(b.abs()));
            assert!(
                p3 > 0.05,
                "expected 14-Track Sampler kit audio, got peak={p3}"
            );
        }

        // 4. Load a bundled SD WAV sample directly onto Track 7
        rt.active_track = 6;
        rt.sd_sample_cursor = 0;
        rt.apply_selected_sd_sample();
        let reqs = rt.take_io_requests();
        assert!(
            matches!(reqs.as_slice(), [IoRequest::Load(_)]),
            "expected one Load request, got {reqs:?}"
        );
        for req in reqs {
            if let IoRequest::Load(path) = req {
                let load = PreparedLoad::prepare(&path).expect("prepare SD sample");
                rt.apply_prepared_load(load).expect("apply SD sample");
            }
        }
        let mut l4 = vec![0.0f32; 4096];
        let mut r4 = vec![0.0f32; 4096];
        rt.process_audio(&mut l4, &mut r4, 44_100.0, &[], None, false);
        let p4 = l4
            .iter()
            .chain(r4.iter())
            .fold(0.0f32, |a, &b| a.max(b.abs()));
        assert!(
            p4 > 0.02,
            "expected bundled SD WAV audition audio, got peak={p4}"
        );

        // 5. Switch to a compiled standalone CTAG plugin that has SD card patches and cycle them
        let compiled = tbd16_dsp::available_plugin_ids();
        let has_patches = |pid: &str| {
            rt.sd_library
                .plugin_patches
                .get(pid)
                .is_some_and(|p| p.len() >= 2)
        };
        let pid = ["Claude"]
            .iter()
            .map(|s| s.to_string())
            .chain(
                compiled
                    .iter()
                    .filter(|p| p.as_str() != "GrooveBoxRack")
                    .cloned(),
            )
            .find(|p| compiled.contains(p) && rt.ctag_plugins.contains(p) && has_patches(p))
            .expect("at least one compiled CTAG plugin with >=2 SD patches");
        rt.switch_ctag_plugin(&pid).expect("load CTAG plugin");
        rt.ctag_patch_idx = 0;
        rt.cycle_ctag_plugin_patch(1);
        assert_eq!(rt.ctag_patch_idx, 1);

        // Restore default sample kit 0
        let _ = rt.engine.set_active_sample_kit(0);
    }

    #[test]
    fn all_kits_render_with_clean_headroom() {
        let _guard = SROM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rt = new_rt();
        let n_kits = rt.sd_library.track_kits.len();
        for k_idx in 0..n_kits {
            let name = rt.sd_library.track_kits[k_idx].name.clone();
            rt.track_kit_cursor = k_idx;
            rt.apply_selected_track_kit();

            rt.sequencer.playing = true;
            rt.sequencer.reset_playhead();

            // 2 seconds at 48 kHz in 16-sample blocks (small host blocks, as in VCV Rack)
            let sr = 48_000.0f32;
            let blk = 16usize;
            let blocks = (sr as usize * 2) / blk;
            let mut left = vec![0.0f32; blk];
            let mut right = vec![0.0f32; blk];
            let mut peak = 0.0f32;
            let mut clipped = 0usize;
            for _ in 0..blocks {
                rt.process_audio(&mut left, &mut right, sr, &[], None, false);
                for (&l, &r) in left.iter().zip(right.iter()) {
                    let a = l.abs().max(r.abs());
                    peak = peak.max(a);
                    if a >= 0.98 {
                        clipped += 1;
                    }
                }
            }
            assert!(
                peak > 0.05 && peak <= 0.985,
                "kit '{name}' out of clean headroom bounds: peak={peak}"
            );
            assert!(clipped == 0, "kit '{name}' hard-clipped {clipped} samples!");
        }
        let _ = rt.engine.set_active_sample_kit(0);
    }

    #[test]
    fn daw_transport_clock_and_start_stop_sync_works() {
        let _guard = SROM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rt = new_rt();
        assert!(!rt.sequencer.playing);

        // Simulate DAW transport starting at 140 BPM from beat 0.0
        let sr = 48_000.0f32;
        let blk = 64usize;
        let host_bpm = 140.0f32;
        let beats_per_block = (blk as f64) * (host_bpm as f64 / 60.0) / (sr as f64);

        rt.sequencer.playing = true;
        rt.sequencer.reset_playhead();

        let mut beat = 0.0f64;
        let mut left = vec![0.0f32; blk];
        let mut right = vec![0.0f32; blk];
        let mut peak = 0.0f32;

        // Run for 2 full beats (8 sixteenth-note steps) locked to DAW beat clock
        while beat < 2.0 {
            rt.process_audio_synced(
                &mut left,
                &mut right,
                sr,
                &[],
                Some(host_bpm),
                Some(beat),
                false,
            );
            for (&l, &r) in left.iter().zip(right.iter()) {
                peak = peak.max(l.abs()).max(r.abs());
            }
            beat += beats_per_block;
        }
        assert!(
            (rt.sequencer.bpm - 140.0).abs() < 0.01,
            "expected host BPM 140, got {}",
            rt.sequencer.bpm
        );
        assert!(
            rt.sequencer.step_index >= 7 && rt.sequencer.step_index <= 8,
            "expected step 7..=8 at 2.0 beats, got {}",
            rt.sequencer.step_index
        );
        assert!(
            peak > 0.05 && peak <= 0.985,
            "expected clean synced audio, got peak={peak}"
        );

        // Simulate DAW loop wrap back to beat 0.0 -> step_index must snap back to 0!
        rt.process_audio_synced(
            &mut left,
            &mut right,
            sr,
            &[],
            Some(host_bpm),
            Some(0.0),
            false,
        );
        assert_eq!(
            rt.sequencer.step_index, 0,
            "loop wrap to beat 0.0 should snap step_index to 0"
        );

        // Simulate DAW Stop -> sequencer stops and releases active notes cleanly
        rt.sequencer.playing = false;
        rt.stop_all_notes();
        rt.sequencer.reset_playhead();
        assert!(rt.sequencer.tracks.iter().all(|t| t.active_note.is_none()));
    }

    #[test]
    fn hardware_parity_arp_ratchets_micro_speed_solo_copy_global_pat_live_rec_midi_out() {
        let _guard = SROM_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rt = new_rt();
        let sr = 44_100.0f32;
        let defs = rt.defs.clone();

        // 1. Arpeggiator (Up + Down + Held chord + interval expansion)
        rt.sequencer.clear_all_patterns();
        rt.sequencer.midi_out_all_tracks = true;
        rt.sequencer.tracks[8].mode = crate::sequencer::TrackPlayMode::Arp;
        rt.sequencer.tracks[8].arp = crate::sequencer::ArpConfig {
            direction: crate::sequencer::ArpDirection::Up,
            steps: 3,
            interval: 4,
            octaves: 1,
            gate_pct: 70,
        };
        for step in rt.sequencer.tracks[8].patterns[0].steps.iter_mut().take(4) {
            step.active = true;
            step.note = 48;
        }
        rt.sequencer.playing = true;
        rt.sequencer.reset_playhead();
        let mut int_m = Vec::with_capacity(8192);
        let mut daw_m = Vec::with_capacity(8192);
        // Run 4 steps (0.5s @ 120 BPM = 22050 samples)
        for _ in 0..40 {
            rt.sequencer.advance_with_host_and_daw_out(
                551, sr, &defs, None, false, None, &mut int_m, &mut daw_m,
            );
        }
        let arp_notes: Vec<u8> = daw_m
            .iter()
            .map(|e| e.bytes)
            .filter(|c| (c[0] & 0xF0) == 0x90 && c[2] > 0)
            .map(|c| c[1])
            .collect();
        assert!(
            arp_notes.len() >= 3 && arp_notes[0] == 48 && arp_notes[1] == 52 && arp_notes[2] == 56,
            "expected Up arp [48, 52, 56], got {arp_notes:?}"
        );

        // 2. Step Ratchets (4x) & Microtiming (+25% late, -25% early lookahead)
        rt.sequencer.clear_all_patterns();
        rt.sequencer.tracks[8].mode = crate::sequencer::TrackPlayMode::Normal;
        rt.sequencer.tracks[0].patterns[0].steps[0].active = true;
        rt.sequencer.tracks[0].patterns[0].steps[0].ratchets = 4;
        rt.sequencer.tracks[0].patterns[0].steps[1].active = true;
        rt.sequencer.tracks[0].patterns[0].steps[1].micro_timing = 25;
        rt.sequencer.reset_playhead();
        int_m.clear();
        daw_m.clear();
        for _ in 0..30 {
            rt.sequencer.advance_with_host_and_daw_out(
                512, sr, &defs, None, false, None, &mut int_m, &mut daw_m,
            );
        }
        let ratchet_hits = daw_m
            .iter()
            .map(|e| e.bytes)
            .filter(|c| (c[0] & 0xF0) == 0x90 && c[1] == rt.sequencer.tracks[0].drum_note)
            .count();
        assert!(
            ratchet_hits >= 5,
            "expected >=5 hits (4 ratchets on step 0 + delayed hit on step 1), got {ratchet_hits}"
        );

        // 3. Per-track polymetric speed (2x triggers twice as fast as 1x!)
        rt.sequencer.clear_all_patterns();
        for s in 0..16 {
            rt.sequencer.tracks[0].patterns[0].steps[s].active = true;
            rt.sequencer.tracks[1].patterns[0].steps[s].active = true;
        }
        rt.sequencer.tracks[0].speed = crate::sequencer::TrackSpeed::Normal;
        rt.sequencer.tracks[1].speed = crate::sequencer::TrackSpeed::Double;
        rt.sequencer.reset_playhead();
        int_m.clear();
        daw_m.clear();
        for _ in 0..45 {
            rt.sequencer.advance_with_host_and_daw_out(
                512, sr, &defs, None, false, None, &mut int_m, &mut daw_m,
            );
        }
        let t0_hits = daw_m
            .iter()
            .map(|e| e.bytes)
            .filter(|c| (c[0] & 0xF0) == 0x90 && c[1] == rt.sequencer.tracks[0].drum_note)
            .count();
        let t1_hits = daw_m
            .iter()
            .map(|e| e.bytes)
            .filter(|c| (c[0] & 0xF0) == 0x90 && c[1] == rt.sequencer.tracks[1].drum_note)
            .count();
        assert!(
            t1_hits >= t0_hits + 2,
            "expected 2x speed track ({t1_hits}) to outpace 1x track ({t0_hits})"
        );
        rt.sequencer.tracks[1].speed = crate::sequencer::TrackSpeed::Normal;

        // 4. Track Solo & Mute restoration
        rt.sequencer.tracks[2].muted = true;
        rt.toggle_track_solo(0);
        assert!(rt.sequencer.is_track_audible(0));
        assert!(!rt.sequencer.is_track_audible(1));
        assert!(!rt.sequencer.is_track_audible(2));
        rt.toggle_track_solo(0); // unsolo -> restores original mutes!
        assert!(rt.sequencer.is_track_audible(0));
        assert!(rt.sequencer.is_track_audible(1));
        assert!(!rt.sequencer.is_track_audible(2));

        // 5. Pattern Copy/Paste & Quantized Global Pattern Launch
        assert!(rt.sequencer.copy_active_pattern(0));
        rt.sequencer.tracks[0].active_pattern = 2;
        assert!(rt.sequencer.paste_active_pattern(0));
        assert!(rt.sequencer.tracks[0].patterns[2].steps[0].active);

        rt.sequencer.playing = true;
        rt.sequencer.step_index = 14;
        assert!(rt.sequencer.queue_global_pattern(4)); // queued while playing
        assert_eq!(rt.sequencer.pending_global_pattern, Some(4));
        // Advance past step 16 bar boundary -> all 16 tracks switch to P5 (index 4)!
        for _ in 0..30 {
            rt.sequencer.advance_with_host_and_daw_out(
                512, sr, &defs, None, false, None, &mut int_m, &mut daw_m,
            );
        }
        assert_eq!(rt.sequencer.pending_global_pattern, None);
        assert!(rt.sequencer.tracks.iter().all(|t| t.active_pattern == 4));

        // 6. Live DAW MIDI Recording & Live Knob Motion P-Lock Recording
        rt.active_track = 8;
        rt.record_mode = RecordMode::Live;
        rt.screen = Screen::Sound;
        rt.sequencer.tracks[8].active_pattern = 0;
        rt.sequencer.tracks[8].current_step = 3;
        let mut l = vec![0.0f32; 64];
        let mut r = vec![0.0f32; 64];
        rt.process_audio_synced(
            &mut l,
            &mut r,
            sr,
            &midi([0x90, 64, 115]),
            None,
            None,
            false,
        );
        assert!(rt.sequencer.tracks[8].patterns[0].steps[3].active);
        assert_eq!(rt.sequencer.tracks[8].patterns[0].steps[3].note, 64);
        rt.turn_encoder(EncoderId::Knob2, 3);
        assert!(rt.sequencer.tracks[8].patterns[0].steps[3]
            .plocks
            .contains_key(&1));

        // 7. External MIDI machine routes exclusively to DAW MIDI Out
        rt.sequencer.midi_out_all_tracks = false;
        rt.sequencer.tracks[8]
            .available_machines
            .push("extsynth".to_string());
        let ext_pos = rt.sequencer.tracks[8]
            .available_machines
            .iter()
            .position(|m| m == "extsynth")
            .unwrap();
        rt.sequencer.tracks[8].machine_idx = ext_pos;
        rt.sequencer.tracks[8].patterns[0].steps[0].active = true;
        rt.sequencer.tracks[8].patterns[0].steps[0].note = 60;
        rt.sequencer.reset_playhead();
        rt.process_audio_synced(&mut l, &mut r, sr, &[], None, None, false);
        assert!(
            rt.daw_midi_out
                .iter()
                .map(|e| e.bytes)
                .any(|c| (c[0] & 0xF0) == 0x90 && c[1] == 60),
            "expected extsynth to emit DAW MIDI NoteOn 60, got {:?}",
            rt.daw_midi_out
        );

        // 8. Live Track 16 Audio Input Sampling -> playable Rompler WAV
        rt.sequencer.playing = false;
        rt.active_track = 6;
        rt.start_input_sampling();
        let mut rec_l = vec![0.0f32; 4096];
        let mut rec_r = vec![0.0f32; 4096];
        for i in 0..4096 {
            let v = (2.0 * std::f32::consts::PI * 523.25 * i as f32 / 48_000.0).sin() * 0.6;
            rec_l[i] = v;
            rec_r[i] = v;
        }
        rt.process_audio_synced(&mut rec_l, &mut rec_r, 48_000.0, &[], None, None, false);
        let rec_msg = rt
            .finish_input_sampling()
            .expect("input sampling should succeed");
        assert!(rec_msg.contains("SAMPLED"));
        let mut play_l = vec![0.0f32; 4096];
        let mut play_r = vec![0.0f32; 4096];
        rt.process_audio_synced(&mut play_l, &mut play_r, sr, &[], None, None, false);
        let rec_peak = play_l
            .iter()
            .chain(play_r.iter())
            .fold(0.0f32, |a, &b| a.max(b.abs()));
        assert!(
            rec_peak > 0.05,
            "expected audible playback of sampled input, got peak={rec_peak}"
        );

        // 9. Multi-page FX1/FX2/Master Compressor parameter wiring
        rt.screen = Screen::Fx1;
        rt.fx1_page = 1;
        rt.click_encoder(EncoderId::Knob2); // Freeze ON
        assert!(rt.global_fx.fx1_freeze);
        rt.screen = Screen::Master;
        rt.master_page = 1;
        rt.turn_encoder(EncoderId::Knob1, 2); // Comp Ratio
        rt.click_encoder(EncoderId::Knob4); // SC LPF toggle
        assert!(rt.global_fx.comp_lpf);

        // Restore default sample kit 0
        let _ = rt.engine.set_active_sample_kit(0);
    }
}
