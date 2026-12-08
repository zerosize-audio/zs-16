//! Loading an SD card folder resets the process-wide sdcard root and reloads the shared sample
//! memory, so this runs in its own test binary instead of alongside tests that play samples.

use tbd16_core::{PreparedLoad, Tbd16Runtime};

#[test]
fn an_sd_card_folder_replaces_the_library() {
    let user_root = std::env::temp_dir().join(format!("tbd16-sd-folder-{}", std::process::id()));
    // SAFETY: set before any other thread of this test binary starts reading the environment.
    unsafe { std::env::set_var("TBD16_USER_ROOT", &user_root) };

    let mut rt = Tbd16Runtime::new().expect("runtime");
    let sd = rt
        .engine
        .sdcard_root()
        .expect("bundled sdcard image")
        .to_path_buf();
    rt.sound_preset_cursor = 3;
    let load = PreparedLoad::prepare(&sd).expect("prepare");
    rt.apply_prepared_load(load).expect("apply");
    assert_eq!(rt.sound_preset_cursor, 0);
    assert!(!rt.sd_library.sound_presets.is_empty());
    let toast = rt
        .toast
        .as_ref()
        .map(|(t, _)| t.clone())
        .unwrap_or_default();
    assert!(toast.starts_with("SD: "), "{toast}");

    // The groovebox still plays afterwards
    let ch = rt.sequencer.tracks[0].midi_channel & 0x0F;
    let note = rt.sequencer.tracks[0].drum_note;
    let midi = [tbd16_core::TimedMidi::new(0, [0x90 | ch, note, 120])];
    let mut peak = 0.0f32;
    for b in 0..20 {
        let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
        let m: &[_] = if b == 0 { &midi } else { &[] };
        rt.process_audio(&mut l, &mut r, 48_000.0, m, None, false);
        peak = l.iter().fold(peak, |a, x| a.max(x.abs()));
    }
    assert!(peak > 0.01, "silent after the SD card load (peak {peak})");
    let _ = std::fs::remove_dir_all(&user_root);
}
