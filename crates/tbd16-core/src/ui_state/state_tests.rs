//! Project state: what is saved comes back, in the panel and in the sound.

use super::test_rig::*;
use super::*;

/// Renders a hit on track `ti` after the engine has settled and returns the left channel.
fn render_hit(rt: &mut Tbd16Runtime, ti: usize) -> Vec<f32> {
    for _ in 0..100 {
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        rt.process_audio(&mut l, &mut r, 48_000.0, &[], None, false);
    }
    let tr = &rt.sequencer.tracks[ti];
    let note = if tr.is_drum { tr.drum_note } else { 48 };
    let midi = [TimedMidi::new(
        0,
        [0x90 | (tr.midi_channel & 0x0F), note, 110],
    )];
    let mut out = Vec::new();
    for b in 0..24 {
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        let m: &[TimedMidi] = if b == 0 { &midi } else { &[] };
        rt.process_audio(&mut l, &mut r, 48_000.0, m, None, false);
        out.extend_from_slice(&l);
    }
    out
}

fn diff(a: &[f32], b: &[f32]) -> f32 {
    let num: f64 = a.iter().zip(b).map(|(x, y)| ((x - y) as f64).powi(2)).sum();
    let den: f64 = a
        .iter()
        .map(|x| (*x as f64).powi(2))
        .sum::<f64>()
        .max(1e-12);
    (num / den).sqrt() as f32
}

#[test]
fn a_reloaded_project_sounds_like_the_saved_one() {
    let _rom = crate::test_util::lock_sample_rom();
    // Find a sound parameter on track 1 whose change is clearly audible
    let mut reference = rt();
    reference.sequencer.clear_all_patterns();
    let default_hit = render_hit(&mut reference, 0);
    let n = reference.active_track_param_count();
    let mut edited = None;
    for pidx in 0..n {
        let mut rt = rt();
        rt.sequencer.clear_all_patterns();
        rt.active_track = 0;
        rt.screen = Screen::Sound;
        rt.param_page = pidx / 4;
        for _ in 0..40 {
            rt.turn_encoder(KNOBS[pidx % 4], -64);
        }
        let hit = render_hit(&mut rt, 0);
        if diff(&default_hit, &hit) > 0.5 {
            edited = Some((rt, hit, pidx));
            break;
        }
    }
    let (saved, saved_hit, pidx) = edited.expect("an audible parameter on track 1");

    // Save and load into a fresh instance, as a DAW does on reopening a project
    let json = saved.snapshot_json();
    let mut loaded = rt();
    loaded.restore_snapshot_json(&json).expect("load");
    assert_eq!(
        loaded.sequencer.tracks[0].param_values[pidx], saved.sequencer.tracks[0].param_values[pidx],
        "the panel shows the saved value"
    );
    let loaded_hit = render_hit(&mut loaded, 0);
    assert!(
        diff(&saved_hit, &loaded_hit) < 0.05,
        "parameter {pidx} sounds as saved after reloading (difference {:.3}, default differs by {:.3})",
        diff(&saved_hit, &loaded_hit),
        diff(&saved_hit, &default_hit)
    );
}

#[test]
fn every_saved_setting_survives_a_round_trip() {
    let mut rt = rt();
    rt.sequencer.bpm = 133.5;
    rt.sequencer.shuffle = 22.0;
    rt.sequencer.midi_out_all_tracks = true;
    rt.global_fx.fx2_predelay = 1234;
    rt.global_fx.comp_lpf = true;
    rt.active_track = 9;
    rt.record_mode = RecordMode::Live;
    rt.screen = Screen::Mixer;
    let t = &mut rt.sequencer.tracks[9];
    t.level = 1111;
    t.pan = -2222;
    t.send_fx1 = 333;
    t.send_fx2 = 444;
    t.muted = true;
    t.mode = crate::sequencer::TrackPlayMode::Arp;
    t.speed = crate::sequencer::TrackSpeed::ThreeHalves;
    t.arp.octaves = 3;
    t.eucl_k = 5;
    t.active_pattern = 4;
    t.midi_cc_map.insert(2, 74);
    t.param_auto.insert(
        1,
        crate::sequencer::ParamAutomation {
            mode: crate::sequencer::ParamAutoMode::Random,
            amount: -40,
            speed: 3,
            period_steps: 7,
        },
    );
    let st = &mut t.patterns[4].steps[33];
    st.active = true;
    st.note = 71;
    st.velocity = 99;
    st.gate_steps = 3;
    st.probability = 42;
    st.ratchets = 5;
    st.micro_timing = -17;
    st.plocks.insert(3, 77);
    t.patterns[4].length = 48;

    let json = rt.snapshot_json();
    let mut back = super::test_rig::rt();
    back.restore_snapshot_json(&json).unwrap();
    assert_eq!(
        serde_json::to_value(back.snapshot()).unwrap(),
        serde_json::to_value(rt.snapshot()).unwrap()
    );
    assert!(!back.sequencer.playing, "a loaded project is stopped");
    assert_eq!(back.screen, Screen::Mixer);
    assert!(!back.sequencer.is_track_audible(9));
}

#[test]
fn a_new_machine_starts_from_its_own_defaults() {
    let _rom = crate::test_util::lock_sample_rom();
    // The rack keeps a track's controller values across machine changes: settings made on the
    // old machine must not leak into the new one
    let ti = 0;
    let ro = |rt: &Tbd16Runtime| {
        rt.sequencer.tracks[ti]
            .available_machines
            .iter()
            .position(|m| m == "ro")
            .expect("track 1 offers the Rompler")
    };

    let mut fresh = rt();
    let idx = ro(&fresh);
    flush(&mut fresh);
    fresh.select_track_machine(ti, idx);
    let want = render_hit(&mut fresh, ti);

    let mut tweaked = rt();
    for pidx in 0..tweaked.sequencer.tracks[ti].param_values.len() {
        tweaked.sequencer.tracks[ti].param_values[pidx] = 0;
        tweaked.send_machine_param(ti, pidx);
    }
    flush(&mut tweaked);
    let idx = ro(&tweaked);
    tweaked.select_track_machine(ti, idx);
    assert_eq!(
        tweaked.sequencer.tracks[ti].param_values,
        crate::sequencer::machine_default_params(&tweaked.defs, "ro")
    );
    let got = render_hit(&mut tweaked, ti);
    let peak = want.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    assert!(peak > 0.01, "the Rompler is silent (peak {peak})");
    let d = diff(&want, &got);
    assert!(
        d < 0.05,
        "the Rompler kept the old machine's settings (diff {d:.3})"
    );
}

#[test]
fn the_input_track_starts_at_unity_gain() {
    let rt = rt();
    let input = &rt.sequencer.tracks[15];
    assert_eq!(input.active_machine_id(), "inp");
    // -60..+24 dB over 0..4095: 2925 is 0 dB, as in the firmware's default input preset
    assert_eq!(input.param_values[0], 2925);
}
