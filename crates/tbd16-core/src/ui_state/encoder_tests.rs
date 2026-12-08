//! The four push encoders on every screen: turning, pushing and long-pushing, parameter locks,
//! the step / parameter / MIDI-map editors, and that each change reaches the DSP engine.

use super::test_rig::*;
use super::*;

/// Asserts the engine holds `want` for `id` (where the engine can report it).
#[track_caller]
fn assert_engine(rt: &Tbd16Runtime, id: &str, want: i32) {
    if let Some(v) = engine_param(rt, id) {
        assert_eq!(v, want, "engine value of {id}");
    }
}
use crate::sequencer::{ArpDirection, ParamAutoMode, TrackPlayMode, TrackSpeed};

/// Index of the first parameter of the active track's machine with the given type.
fn param_of_type(rt: &Tbd16Runtime, ty: &str) -> Option<usize> {
    let mid = rt.sequencer.tracks[rt.active_track].active_machine_id();
    rt.defs
        .machine_by_id(mid)?
        .parameters
        .iter()
        .position(|p| p.param_type == ty)
}

/// Puts the active track's parameter `pidx` under knob `col` of the Sound screen.
fn show_param(rt: &mut Tbd16Runtime, pidx: usize) -> EncoderId {
    rt.screen = Screen::Sound;
    rt.param_page = pidx / 4;
    KNOBS[pidx % 4]
}

/// Picks a track with a 7-bit and a 12-bit parameter on its default machine.
fn track_with_both_param_types(rt: &mut Tbd16Runtime) {
    for ti in 0..15 {
        rt.active_track = ti;
        if param_of_type(rt, "cc").is_some() && param_of_type(rt, "nrpm").is_some() {
            return;
        }
    }
    panic!("no track has both 7-bit and 12-bit parameters");
}

#[test]
fn turning_a_sound_parameter_sends_it_at_its_resolution() {
    let mut rt = rt();
    track_with_both_param_types(&mut rt);
    let ti = rt.active_track;
    let tr = rt.sequencer.tracks[ti].clone();
    let ch = tr.midi_channel & 0x0F;
    let mdef = rt
        .defs
        .machine_by_id(tr.active_machine_id())
        .unwrap()
        .clone();

    // 7-bit: one detent is +1 (+2 with the quadratic acceleration at speed) and sends a CC
    let p7 = param_of_type(&rt, "cc").unwrap();
    rt.sequencer.tracks[ti].param_values[p7] = 60;
    let knob = show_param(&mut rt, p7);
    let m = mark(&rt);
    rt.turn_encoder(knob, 1);
    let v = rt.sequencer.tracks[ti].param_values[p7];
    assert_eq!(v, 62, "fast-ish single detent on a 0..127 parameter");
    let cc = param_cc(tr.base_cc, mdef.parameters[p7].ctrl);
    assert_eq!(midi_since(&rt, m), vec![vec![0xB0 | ch, cc, 62]]);

    // HYPER is always a single step
    rt.press_button(ButtonId::Hyper);
    rt.turn_encoder(knob, 5);
    assert_eq!(rt.sequencer.tracks[ti].param_values[p7], 63);
    rt.turn_encoder(knob, -9);
    assert_eq!(rt.sequencer.tracks[ti].param_values[p7], 62);
    rt.release_button(ButtonId::Hyper);

    // Ends clamp
    rt.turn_encoder(knob, 64);
    assert_eq!(rt.sequencer.tracks[ti].param_values[p7], 127);
    rt.turn_encoder(knob, -64);
    assert_eq!(rt.sequencer.tracks[ti].param_values[p7], 0);

    // 12-bit: coarse steps, sent as the private 14-bit message the rack takes
    let p12 = param_of_type(&rt, "nrpm").unwrap();
    rt.sequencer.tracks[ti].param_values[p12] = 2000;
    let knob = show_param(&mut rt, p12);
    let m = mark(&rt);
    rt.turn_encoder(knob, 1);
    assert_eq!(rt.sequencer.tracks[ti].param_values[p12], 2048);
    let cc = param_cc(tr.base_cc, mdef.parameters[p12].ctrl);
    let v14 = 2048u16 << 2;
    assert_eq!(
        midi_since(&rt, m),
        vec![vec![0xF4, ch, cc, (v14 >> 7) as u8, (v14 & 0x7F) as u8]]
    );
    rt.press_button(ButtonId::Hyper);
    rt.turn_encoder(knob, 1);
    rt.release_button(ButtonId::Hyper);
    assert_eq!(rt.sequencer.tracks[ti].param_values[p12], 2049);
    rt.turn_encoder(knob, 64);
    assert_eq!(rt.sequencer.tracks[ti].param_values[p12], 4095);

    // Zero and absurd deltas are harmless
    let before = rt.state_rev;
    rt.turn_encoder(knob, 0);
    assert_eq!(rt.state_rev, before);
    rt.turn_encoder(knob, i32::MIN);
    rt.turn_encoder(knob, i32::MAX);
    assert_eq!(rt.sequencer.tracks[ti].param_values[p12], 4095);
}

#[test]
fn holding_a_step_and_turning_locks_the_parameter_on_that_step_only() {
    let mut rt = rt();
    track_with_both_param_types(&mut rt);
    let ti = rt.active_track;
    rt.sequencer.clear_all_patterns();
    rt.sequencer.tracks[ti].patterns[0].steps[5].active = true;
    let p12 = param_of_type(&rt, "nrpm").unwrap();
    let base = rt.sequencer.tracks[ti].param_values[p12];
    let knob = show_param(&mut rt, p12);

    let m = mark(&rt);
    rt.press_button(step(5));
    rt.turn_encoder(knob, 2);
    rt.release_button(step(5));

    let st = &rt.sequencer.tracks[ti].patterns[0].steps[5];
    assert_eq!(st.plocks.get(&p12), Some(&(base + 64).min(4095)));
    assert_eq!(
        rt.sequencer.tracks[ti].param_values[p12], base,
        "base value untouched"
    );
    assert!(
        st.active,
        "locking a parameter on a step keeps the step playing"
    );
    assert!(
        midi_since(&rt, m)
            .iter()
            .all(|b| b[0] & 0xF0 != 0xB0 && b[0] != 0xF4),
        "a lock is not sent until the step plays"
    );

    // Locking an empty step adds it, as on the hardware
    rt.press_button(step(9));
    rt.turn_encoder(knob, 1);
    rt.release_button(step(9));
    let st = &rt.sequencer.tracks[ti].patterns[0].steps[9];
    assert!(st.active && st.plocks.contains_key(&p12));

    // A plain tap still removes a step
    tap(&mut rt, step(5));
    assert!(!rt.sequencer.tracks[ti].patterns[0].steps[5].active);

    // Hold the step and push the knob to clear that lock
    rt.press_button(step(9));
    rt.click_encoder(knob);
    rt.release_button(step(9));
    let st = &rt.sequencer.tracks[ti].patterns[0].steps[9];
    assert!(st.active, "clearing a lock keeps the step");
    assert!(st.plocks.is_empty());
    assert_eq!(toast(&rt), "P-LOCK CLEARED");
}

#[test]
fn locks_on_the_visible_step_page_land_on_that_page() {
    let mut rt = rt();
    rt.sequencer.clear_all_patterns();
    rt.step_page = 3;
    rt.active_track = 0;
    let knob = show_param(&mut rt, 0);
    rt.press_button(step(1));
    rt.turn_encoder(knob, 1);
    rt.release_button(step(1));
    assert!(!rt.sequencer.tracks[0].patterns[0].steps[49]
        .plocks
        .is_empty());
    assert!(rt.sequencer.tracks[0].patterns[0].steps[1]
        .plocks
        .is_empty());
}

#[test]
fn live_record_writes_knob_moves_as_locks_while_playing() {
    let mut rt = rt();
    rt.sequencer.clear_all_patterns();
    let ti = rt.active_track;
    rt.record_mode = RecordMode::Live;
    let knob = show_param(&mut rt, 1);

    // Not playing: just a knob move
    rt.turn_encoder(knob, 1);
    assert!(rt.sequencer.tracks[ti].patterns[0]
        .steps
        .iter()
        .all(|s| s.plocks.is_empty()));

    rt.sequencer.playing = true;
    rt.sequencer.tracks[ti].current_step = 11;
    rt.turn_encoder(knob, 1);
    let v = rt.sequencer.tracks[ti].param_values[1];
    assert_eq!(
        rt.sequencer.tracks[ti].patterns[0].steps[11].plocks.get(&1),
        Some(&v)
    );
}

#[test]
fn parameter_editor_sets_lfo_and_random_automation() {
    let mut rt = rt();
    rt.sequencer.clear_all_patterns();
    let knob = show_param(&mut rt, 5);
    let col = knob.index();
    rt.click_encoder(knob);
    assert_eq!(rt.overlay, Overlay::ParamEditor { param_idx: 5, col });

    // K1 mode, K2 amount, K3 speed, K4 period
    rt.turn_encoder(EncoderId::Knob1, 1);
    rt.turn_encoder(EncoderId::Knob2, 64);
    rt.turn_encoder(EncoderId::Knob3, 100);
    rt.turn_encoder(EncoderId::Knob4, -100);
    let a = rt.sequencer.tracks[0].param_auto[&5];
    assert_eq!(a.mode, ParamAutoMode::Lfo);
    assert_eq!(a.amount, 127);
    assert_eq!(a.speed, 2, "speed moves one per detent");
    assert_eq!(a.period_steps, 15);
    for _ in 0..80 {
        rt.turn_encoder(EncoderId::Knob3, 1);
        rt.turn_encoder(EncoderId::Knob4, -1);
    }
    let a = rt.sequencer.tracks[0].param_auto[&5];
    assert_eq!((a.speed, a.period_steps), (64, 1));
    rt.turn_encoder(EncoderId::Knob2, -64);
    rt.turn_encoder(EncoderId::Knob2, -64);
    assert_eq!(rt.sequencer.tracks[0].param_auto[&5].amount, -127);
    rt.turn_encoder(EncoderId::Knob1, -1);
    rt.turn_encoder(EncoderId::Knob1, -1);
    assert_eq!(
        rt.sequencer.tracks[0].param_auto[&5].mode,
        ParamAutoMode::Random
    );

    // Pushing K1 cycles the mode (unless K1 opened the editor), the opening knob closes it
    if col != 0 {
        rt.click_encoder(EncoderId::Knob1);
        assert_eq!(
            rt.sequencer.tracks[0].param_auto[&5].mode,
            ParamAutoMode::Fixed
        );
        assert!(matches!(rt.overlay, Overlay::ParamEditor { .. }));
    }
    rt.click_encoder(knob);
    assert_eq!(rt.overlay, Overlay::None);

    // Long press clears the parameter's automation and its locks across the pattern
    rt.sequencer.tracks[0].param_auto.get_mut(&5).unwrap().mode = ParamAutoMode::Lfo;
    rt.sequencer.tracks[0].patterns[0].steps[3]
        .plocks
        .insert(5, 10);
    rt.sequencer.tracks[0].patterns[0].steps[3]
        .plocks
        .insert(6, 10);
    rt.long_press_encoder(knob);
    assert!(!rt.sequencer.tracks[0].param_auto.contains_key(&5));
    let locks = &rt.sequencer.tracks[0].patterns[0].steps[3].plocks;
    assert!(!locks.contains_key(&5) && locks.contains_key(&6));
    assert_eq!(toast(&rt), "AUTO+LOCK CLEARED");
}

#[test]
fn shift_push_opens_the_midi_map_and_turning_picks_the_cc() {
    let mut rt = rt();
    let knob = show_param(&mut rt, 2);
    rt.press_button(ButtonId::Shift);
    rt.click_encoder(knob);
    rt.release_button(ButtonId::Shift);
    assert!(matches!(
        rt.overlay,
        Overlay::MidiCcMap { param_idx: 2, .. }
    ));

    rt.turn_encoder(knob, 1);
    assert_eq!(rt.sequencer.tracks[0].midi_cc_map.get(&2), Some(&0));
    rt.turn_encoder(knob, 1);
    assert_eq!(rt.sequencer.tracks[0].midi_cc_map.get(&2), Some(&1));
    rt.turn_encoder(knob, -1);
    rt.turn_encoder(knob, -1);
    assert!(
        !rt.sequencer.tracks[0].midi_cc_map.contains_key(&2),
        "below 0 is unmapped"
    );
    for _ in 0..140 {
        rt.turn_encoder(knob, 1);
    }
    assert_eq!(rt.sequencer.tracks[0].midi_cc_map.get(&2), Some(&127));
    rt.click_encoder(EncoderId::Knob1);
    assert_eq!(rt.overlay, Overlay::None);
}

#[test]
fn step_editor_knobs_edit_every_step_field() {
    let mut rt = rt();
    rt.sequencer.clear_all_patterns();
    rt.overlay = Overlay::StepEditor(4);
    rt.step_editor_page = 0;
    let st = |rt: &Tbd16Runtime| rt.sequencer.tracks[0].patterns[0].steps[4].clone();
    let note = st(&rt).note;

    rt.turn_encoder(EncoderId::Knob1, 3);
    assert_eq!(st(&rt).note, note + 1, "note moves a semitone per detent");
    rt.turn_encoder(EncoderId::Knob2, 64);
    assert_eq!(st(&rt).velocity, 127);
    rt.turn_encoder(EncoderId::Knob2, -64);
    assert_eq!(st(&rt).velocity, 1);
    rt.turn_encoder(EncoderId::Knob3, 1);
    assert_eq!(st(&rt).gate_steps, 2);
    for _ in 0..20 {
        rt.turn_encoder(EncoderId::Knob3, 1);
    }
    assert_eq!(st(&rt).gate_steps, 16);
    rt.turn_encoder(EncoderId::Knob4, -1);
    assert_eq!(st(&rt).probability, 95);
    rt.press_button(ButtonId::Hyper);
    rt.turn_encoder(EncoderId::Knob4, -1);
    rt.release_button(ButtonId::Hyper);
    assert_eq!(st(&rt).probability, 94);

    // Page 2: ratchets, microtiming, clear locks, on/off
    rt.step_editor_page = 1;
    for _ in 0..10 {
        rt.turn_encoder(EncoderId::Knob1, 1);
    }
    assert_eq!(st(&rt).ratchets, 8);
    for _ in 0..20 {
        rt.turn_encoder(EncoderId::Knob2, -1);
    }
    assert_eq!(st(&rt).micro_timing, -50);
    rt.turn_encoder(EncoderId::Knob4, 1);
    assert!(st(&rt).active);
    rt.turn_encoder(EncoderId::Knob4, -1);
    assert!(!st(&rt).active);
    rt.click_encoder(EncoderId::Knob4);
    assert!(st(&rt).active);
    rt.sequencer.tracks[0].patterns[0].steps[4]
        .plocks
        .insert(1, 99);
    rt.click_encoder(EncoderId::Knob3);
    assert!(st(&rt).plocks.is_empty());
    assert_eq!(toast(&rt), "STEP PLKS CLEARED");
    assert_eq!(rt.overlay, Overlay::StepEditor(4));

    // Any other push closes it
    rt.click_encoder(EncoderId::Knob1);
    assert_eq!(rt.overlay, Overlay::None);
}

#[test]
fn track_mixer_knobs_set_level_pan_and_sends_in_the_engine() {
    let mut rt = rt();
    rt.active_track = 2;
    rt.screen = Screen::TrackMixer;
    let lev0 = rt.sequencer.tracks[2].level;
    rt.turn_encoder(EncoderId::Knob1, 1);
    rt.turn_encoder(EncoderId::Knob2, -1);
    rt.turn_encoder(EncoderId::Knob3, 1);
    rt.turn_encoder(EncoderId::Knob4, 1);
    let tr = rt.sequencer.tracks[2].clone();
    assert_eq!(tr.level, lev0 + 64);
    assert_eq!(tr.pan, -128);
    assert!(tr.send_fx1 > 0 && tr.send_fx2 > 0);
    assert_engine(&rt, "ch3_lev", tr.level);
    assert_engine(&rt, "ch3_pan", tr.pan);
    assert_engine(&rt, "ch3_fx1", tr.send_fx1);
    assert_engine(&rt, "ch3_fx2", tr.send_fx2);

    // Pushes: mute, centre pan, sends off
    rt.click_encoder(EncoderId::Knob1);
    assert!(rt.sequencer.tracks[2].muted);
    rt.click_encoder(EncoderId::Knob1);
    assert!(!rt.sequencer.tracks[2].muted);
    for k in [EncoderId::Knob2, EncoderId::Knob3, EncoderId::Knob4] {
        rt.click_encoder(k);
    }
    assert_engine(&rt, "ch3_pan", 0);
    assert_engine(&rt, "ch3_fx1", 0);
    assert_engine(&rt, "ch3_fx2", 0);
    let tr = &rt.sequencer.tracks[2];
    assert_eq!((tr.pan, tr.send_fx1, tr.send_fx2), (0, 0, 0));
}

/// RMS of a short render right after hitting track `ti`'s drum note.
fn hit_rms(rt: &mut Tbd16Runtime, ti: usize) -> f32 {
    let tr = &rt.sequencer.tracks[ti];
    let msg = [0x90 | (tr.midi_channel & 0x0F), tr.drum_note, 120];
    let midi = [TimedMidi::new(0, msg)];
    // Let earlier hits and effect tails die away first
    for _ in 0..200 {
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        rt.process_audio(&mut l, &mut r, 48_000.0, &[], None, false);
    }
    let mut sum = 0.0f64;
    let mut n = 0usize;
    for b in 0..20 {
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        let m: &[TimedMidi] = if b == 0 { &midi } else { &[] };
        rt.process_audio(&mut l, &mut r, 48_000.0, m, None, false);
        for (a, b) in l.iter().zip(&r) {
            sum += (*a as f64).powi(2) + (*b as f64).powi(2);
            n += 2;
        }
    }
    (sum / n as f64).sqrt() as f32
}

#[test]
fn track_mixer_mute_respects_another_tracks_solo() {
    let _rom = crate::test_util::lock_sample_rom();
    let mut rt = rt();
    rt.sequencer.clear_all_patterns();
    let loud = hit_rms(&mut rt, 0);
    assert!(loud > 1e-2, "track 1 is audible to begin with ({loud})");
    let silent = loud / 1000.0;
    rt.toggle_track_solo(5);
    assert!(
        hit_rms(&mut rt, 0) < silent,
        "solo on track 6 silences track 1"
    );

    // Muting and unmuting track 1 from its mixer page must not bring it back past the solo
    rt.active_track = 0;
    rt.screen = Screen::TrackMixer;
    rt.click_encoder(EncoderId::Knob1);
    rt.click_encoder(EncoderId::Knob1);
    assert!(!rt.sequencer.tracks[0].muted);
    assert!(!rt.sequencer.is_track_audible(0));
    assert!(
        hit_rms(&mut rt, 0) < silent,
        "track 1 stays silent while track 6 is soloed"
    );

    rt.toggle_track_solo(5);
    assert!(hit_rms(&mut rt, 0) > loud / 2.0);
}

#[test]
fn track_params_page_one_sets_mode_length_speed_and_pattern() {
    let mut rt = rt();
    rt.screen = Screen::TrackParams;
    rt.active_track = 1;
    let t = |rt: &Tbd16Runtime| rt.sequencer.tracks[1].clone();

    rt.turn_encoder(EncoderId::Knob1, 1);
    assert_eq!(t(&rt).mode, TrackPlayMode::Normal.next());
    rt.turn_encoder(EncoderId::Knob1, -1);
    assert_eq!(t(&rt).mode, TrackPlayMode::Normal);

    for _ in 0..70 {
        rt.turn_encoder(EncoderId::Knob2, 1);
    }
    assert_eq!(t(&rt).active_pattern_data().length, 64);
    for _ in 0..70 {
        rt.turn_encoder(EncoderId::Knob2, -1);
    }
    assert_eq!(t(&rt).active_pattern_data().length, 1);

    rt.turn_encoder(EncoderId::Knob3, 1);
    assert_eq!(t(&rt).speed, TrackSpeed::Normal.next());
    rt.turn_encoder(EncoderId::Knob4, -1);
    assert_eq!(t(&rt).active_pattern, NUM_PATTERNS - 1);

    // Pushes: next mode, length 16, speed 1x, then the second page
    rt.click_encoder(EncoderId::Knob2);
    assert_eq!(t(&rt).active_pattern_data().length, 16);
    rt.click_encoder(EncoderId::Knob3);
    assert_eq!(t(&rt).speed, TrackSpeed::Normal);
    rt.click_encoder(EncoderId::Knob1);
    assert_eq!(t(&rt).mode, TrackPlayMode::Normal.next());
    assert_eq!(toast(&rt), format!("MODE: {}", t(&rt).mode.label()));
    rt.click_encoder(EncoderId::Knob4);
    assert_eq!(rt.track_params_page, 1);
}

#[test]
fn track_params_page_two_edits_copy_paste_arp_and_euclid() {
    let mut rt = rt();
    rt.sequencer.clear_all_patterns();
    rt.screen = Screen::TrackParams;
    rt.track_params_page = 1;
    rt.active_track = 0;

    // Normal: copy, paste onto another pattern, clear, solo
    rt.click_encoder(EncoderId::Knob2);
    assert_eq!(toast(&rt), "CLIPBOARD EMPTY");
    rt.sequencer.tracks[0].patterns[0].steps[3].active = true;
    rt.click_encoder(EncoderId::Knob1);
    assert_eq!(toast(&rt), "PATTERN COPIED");
    rt.sequencer.tracks[0].active_pattern = 2;
    rt.click_encoder(EncoderId::Knob2);
    assert!(rt.sequencer.tracks[0].patterns[2].steps[3].active);
    rt.click_encoder(EncoderId::Knob3);
    assert!(!rt.sequencer.tracks[0].patterns[2].steps[3].active);
    assert!(
        rt.sequencer.tracks[0].patterns[0].steps[3].active,
        "only the active one"
    );
    rt.click_encoder(EncoderId::Knob4);
    assert!(rt.sequencer.tracks[0].soloed);

    // Arp
    rt.sequencer.tracks[0].mode = TrackPlayMode::Arp;
    let arp = |rt: &Tbd16Runtime| rt.sequencer.tracks[0].arp;
    rt.turn_encoder(EncoderId::Knob1, 1);
    assert_eq!(arp(&rt).direction, ArpDirection::default().next());
    for _ in 0..10 {
        rt.turn_encoder(EncoderId::Knob2, 1);
        rt.turn_encoder(EncoderId::Knob4, 1);
    }
    for _ in 0..30 {
        rt.turn_encoder(EncoderId::Knob3, -1);
    }
    assert_eq!(
        (arp(&rt).steps, arp(&rt).octaves, arp(&rt).interval),
        (8, 4, -12)
    );
    rt.click_encoder(EncoderId::Knob2);
    rt.click_encoder(EncoderId::Knob3);
    assert_eq!((arp(&rt).steps, arp(&rt).interval), (3, 3));
    let mut gates = Vec::new();
    for _ in 0..3 {
        rt.click_encoder(EncoderId::Knob4);
        gates.push(arp(&rt).gate_pct);
    }
    gates.sort_unstable();
    assert_eq!(gates, vec![35, 70, 95]);
    let d = arp(&rt).direction;
    rt.click_encoder(EncoderId::Knob1);
    assert_eq!(arp(&rt).direction, d.next());

    // Euclid: hits, length, rotation rewrite the pattern
    rt.sequencer.tracks[0].mode = TrackPlayMode::Eucl;
    rt.click_encoder(EncoderId::Knob1);
    rt.click_encoder(EncoderId::Knob2);
    rt.click_encoder(EncoderId::Knob3);
    let hits = |rt: &Tbd16Runtime| {
        let p = rt.sequencer.tracks[0].active_pattern_data();
        p.steps[..p.length].iter().filter(|s| s.active).count()
    };
    assert_eq!(hits(&rt), 4);
    assert_eq!(rt.sequencer.tracks[0].active_pattern_data().length, 16);
    rt.turn_encoder(EncoderId::Knob1, 1);
    assert_eq!(hits(&rt), 5);
    rt.turn_encoder(EncoderId::Knob2, -1);
    assert_eq!(rt.sequencer.tracks[0].active_pattern_data().length, 15);
    let before: Vec<bool> = rt.sequencer.tracks[0].active_pattern_data().steps[..15]
        .iter()
        .map(|s| s.active)
        .collect();
    rt.turn_encoder(EncoderId::Knob3, 1);
    let after: Vec<bool> = rt.sequencer.tracks[0].active_pattern_data().steps[..15]
        .iter()
        .map(|s| s.active)
        .collect();
    assert_eq!(
        after[1..],
        before[..14],
        "rotation shifts the hits by one step"
    );
    rt.turn_encoder(EncoderId::Knob3, -1);
    rt.turn_encoder(EncoderId::Knob3, -1);
    assert_eq!(rt.sequencer.tracks[0].eucl_rot, 14, "rotation wraps");
    for _ in 0..20 {
        rt.turn_encoder(EncoderId::Knob1, 1);
    }
    assert_eq!(
        rt.sequencer.tracks[0].eucl_k, 15,
        "hits never exceed the length"
    );
    rt.turn_encoder(EncoderId::Knob4, 1);
    assert_eq!(rt.sequencer.tracks[0].speed, TrackSpeed::Normal.next());
    rt.click_encoder(EncoderId::Knob4);
    assert_eq!(rt.sequencer.tracks[0].speed, TrackSpeed::Normal);

    // Switching to Euclid from page one writes the rhythm right away
    rt.sequencer.clear_all_patterns();
    rt.track_params_page = 0;
    rt.sequencer.tracks[0].mode = TrackPlayMode::Eucl.prev();
    rt.turn_encoder(EncoderId::Knob1, 1);
    assert_eq!(rt.sequencer.tracks[0].mode, TrackPlayMode::Eucl);
    assert!(hits(&rt) > 0);
}

/// (screen, page, knob, engine id, field)
type FxRow = (
    Screen,
    usize,
    usize,
    &'static str,
    fn(&GlobalFxState) -> i32,
);

const LEVEL_ROWS: &[FxRow] = &[
    (Screen::GlobalSound, 0, 0, "ch16_lev", |f| f.input_level),
    (Screen::GlobalSound, 0, 1, "fx1_amount", |f| f.delay_level),
    (Screen::GlobalSound, 0, 2, "fx2_amount", |f| f.reverb_level),
    (Screen::GlobalSound, 0, 3, "sum_lev", |f| f.master_level),
    (Screen::Fx1, 0, 0, "fx1_time_ms", |f| f.fx1_time),
    (Screen::Fx1, 0, 1, "fx1_feedback", |f| f.fx1_feedback),
    (Screen::Fx1, 0, 2, "fx1_st_width", |f| f.fx1_width),
    (Screen::Fx1, 0, 3, "fx1_amount", |f| f.delay_level),
    (Screen::Fx1, 1, 3, "fx1_fx_send", |f| f.fx1_fx_send),
    (Screen::Fx1, 2, 0, "fx1_base", |f| f.fx1_base),
    (Screen::Fx1, 2, 1, "fx1_width", |f| f.fx1_filter_width),
    (Screen::Fx1, 2, 2, "fx1_input_hp", |f| f.fx1_input_hp),
    (Screen::Fx1, 2, 3, "fx1_amount", |f| f.delay_level),
    (Screen::Fx2, 0, 0, "fx2_time", |f| f.fx2_time),
    (Screen::Fx2, 0, 1, "fx2_lp", |f| f.fx2_lp),
    (Screen::Fx2, 0, 2, "fx2_diffuse", |f| f.fx2_diffuse),
    (Screen::Fx2, 0, 3, "fx2_amount", |f| f.reverb_level),
    (Screen::Fx2, 1, 0, "fx2_input_gain", |f| f.fx2_input_gain),
    (Screen::Fx2, 1, 1, "fx2_predelay", |f| f.fx2_predelay),
    (Screen::Fx2, 1, 2, "fx2_hp", |f| f.fx2_hp),
    (Screen::Fx2, 1, 3, "fx2_amount", |f| f.reverb_level),
    (Screen::Master, 0, 0, "sum_lev", |f| f.master_level),
    (Screen::Master, 0, 1, "sum_drive", |f| f.master_drive),
    (Screen::Master, 0, 2, "c_mix", |f| f.comp_mix),
    (Screen::Master, 0, 3, "c_thres", |f| f.comp_thresh),
    (Screen::Master, 1, 0, "c_ratio", |f| f.comp_ratio),
    (Screen::Master, 1, 1, "c_atk", |f| f.comp_atk),
    (Screen::Master, 1, 2, "c_rel", |f| f.comp_rel),
    (Screen::Master, 1, 3, "c_gain", |f| f.comp_gain),
];

fn goto(rt: &mut Tbd16Runtime, screen: Screen, page: usize) {
    rt.screen = screen;
    rt.fx1_page = page;
    rt.fx2_page = page;
    rt.master_page = page;
}

#[test]
fn every_global_level_knob_turns_its_engine_parameter() {
    let mut rt = rt();
    for &(screen, page, col, id, field) in LEVEL_ROWS {
        goto(&mut rt, screen, page);
        let start = 1000;
        // Set a known value through the same knob, then move it
        let cur = field(&rt.global_fx);
        let knob = KNOBS[col];
        rt.press_button(ButtonId::Hyper);
        rt.turn_encoder(knob, 1);
        rt.release_button(ButtonId::Hyper);
        assert_eq!(
            field(&rt.global_fx),
            (cur + 32).min(4095),
            "{screen:?}/{page} K{}",
            col + 1
        );
        let _ = start;
        let before = field(&rt.global_fx);
        rt.turn_encoder(knob, -1);
        assert_eq!(field(&rt.global_fx), (before - 64).max(0), "{id}");
        assert_engine(&rt, id, field(&rt.global_fx));
        for _ in 0..80 {
            rt.turn_encoder(knob, 64);
        }
        assert_eq!(field(&rt.global_fx), 4095, "{id} top");
        for _ in 0..80 {
            rt.turn_encoder(knob, -64);
        }
        assert_eq!(field(&rt.global_fx), 0, "{id} bottom");
        assert_engine(&rt, id, 0);
    }
}

#[test]
fn global_knob_pushes_restore_defaults_and_toggle_switches() {
    let mut rt = rt();
    let def = GlobalFxState::default();
    // Every level row whose push means "default" (or 0 where the hardware says so)
    let resets: &[(Screen, usize, usize, i32)] = &[
        (Screen::GlobalSound, 0, 0, def.input_level),
        (Screen::GlobalSound, 0, 1, def.delay_level),
        (Screen::GlobalSound, 0, 2, def.reverb_level),
        (Screen::Fx1, 0, 0, def.fx1_time),
        (Screen::Fx1, 0, 1, def.fx1_feedback),
        (Screen::Fx1, 0, 2, def.fx1_width),
        (Screen::Fx1, 0, 3, def.delay_level),
        (Screen::Fx1, 1, 3, 0),
        (Screen::Fx1, 2, 0, def.fx1_base),
        (Screen::Fx1, 2, 1, def.fx1_filter_width),
        (Screen::Fx1, 2, 2, 0),
        (Screen::Fx2, 0, 0, def.fx2_time),
        (Screen::Fx2, 0, 1, def.fx2_lp),
        (Screen::Fx2, 0, 2, def.fx2_diffuse),
        (Screen::Fx2, 0, 3, def.reverb_level),
        (Screen::Fx2, 1, 0, def.fx2_input_gain),
        (Screen::Fx2, 1, 1, 0),
        (Screen::Fx2, 1, 2, 0),
        (Screen::Master, 0, 0, def.master_level),
        (Screen::Master, 0, 1, def.master_drive),
        (Screen::Master, 0, 2, def.comp_mix),
        (Screen::Master, 1, 0, def.comp_ratio),
        (Screen::Master, 1, 1, def.comp_atk),
        (Screen::Master, 1, 2, def.comp_rel),
    ];
    for &(screen, page, col, want) in resets {
        let &(_, _, _, id, field) = LEVEL_ROWS
            .iter()
            .find(|r| r.0 == screen && r.1 == page && r.2 == col)
            .unwrap();
        goto(&mut rt, screen, page);
        rt.turn_encoder(KNOBS[col], 9);
        rt.click_encoder(KNOBS[col]);
        assert_eq!(field(&rt.global_fx), want, "{id}");
        assert_engine(&rt, id, want);
        assert_eq!(rt.screen, screen);
    }

    // Switches: turning right sets, left clears; a push toggles
    type Switch = fn(&GlobalFxState) -> bool;
    let switches: &[(usize, &str, Switch)] = &[
        (0, "fx1_sync", |f| f.fx1_sync),
        (1, "fx1_freeze", |f| f.fx1_freeze),
        (2, "fx1_tape_digital", |f| f.fx1_tape_digital),
    ];
    for &(col, id, field) in switches {
        goto(&mut rt, Screen::Fx1, 1);
        rt.turn_encoder(KNOBS[col], 1);
        assert!(field(&rt.global_fx), "{id}");
        assert_engine(&rt, id, 1);
        rt.turn_encoder(KNOBS[col], -1);
        assert!(!field(&rt.global_fx));
        assert_engine(&rt, id, 0);
        rt.click_encoder(KNOBS[col]);
        assert!(field(&rt.global_fx));
        rt.click_encoder(KNOBS[col]);
        assert!(!field(&rt.global_fx));
    }
    goto(&mut rt, Screen::Master, 1);
    let lpf = rt.global_fx.comp_lpf;
    rt.click_encoder(EncoderId::Knob4);
    assert_eq!(rt.global_fx.comp_lpf, !lpf);
    assert_engine(&rt, "c_lpf", i32::from(!lpf));

    // The fourth push on the last delay / reverb page returns to their first page
    goto(&mut rt, Screen::Fx1, 2);
    rt.click_encoder(EncoderId::Knob4);
    assert_eq!(rt.fx1_page, 0);
    goto(&mut rt, Screen::Fx2, 1);
    rt.click_encoder(EncoderId::Knob4);
    assert_eq!(rt.fx2_page, 0);
}

#[test]
fn master_mute_locks_the_other_knobs_until_k4_unmutes() {
    for (screen, page) in [(Screen::GlobalSound, 0), (Screen::Master, 0)] {
        let mut rt = rt();
        goto(&mut rt, screen, page);
        rt.click_encoder(EncoderId::Knob4);
        assert!(rt.global_fx.master_muted, "{screen:?}");
        assert_engine(&rt, "sum_mute", 1);
        assert_eq!(toast(&rt), "MASTER MUTED");

        // Other knobs do nothing anywhere while muted
        rt.screen = Screen::Fx2;
        let fx = rt.global_fx.fx2_time;
        rt.turn_encoder(EncoderId::Knob1, 5);
        assert_eq!(rt.global_fx.fx2_time, fx);

        // K4 push on any screen unmutes
        rt.screen = Screen::Tempo;
        let playing = rt.sequencer.playing;
        rt.click_encoder(EncoderId::Knob4);
        assert!(!rt.global_fx.master_muted);
        assert_engine(&rt, "sum_mute", 0);
        assert_eq!(
            rt.sequencer.playing, playing,
            "the unmute push did nothing else"
        );
    }
}

#[test]
fn mixer_knobs_set_four_tracks_per_page_on_the_chosen_row() {
    let mut rt = rt();
    rt.screen = Screen::Mixer;
    rt.mixer_group_page = 2;
    type Row = fn(&crate::sequencer::TrackState) -> i32;
    let rows: [(usize, &str, Row); 4] = [
        (0, "lev", |t| t.level),
        (1, "pan", |t| t.pan),
        (2, "fx1", |t| t.send_fx1),
        (3, "fx2", |t| t.send_fx2),
    ];
    for (row, suffix, field) in rows {
        rt.mixer_param_row = row;
        for (col, knob) in KNOBS.iter().enumerate() {
            let ti = 8 + col;
            let before = field(&rt.sequencer.tracks[ti]);
            rt.turn_encoder(*knob, 1);
            let after = field(&rt.sequencer.tracks[ti]);
            let step = if row == 1 { 128 } else { 64 };
            assert_eq!(after, (before + step).min(4095), "T{} {suffix}", ti + 1);
            assert_engine(&rt, &format!("ch{}_{suffix}", ti + 1), after);
        }
        // Push resets one track, long press the whole group
        rt.click_encoder(EncoderId::Knob2);
        let want = |ti: usize| match row {
            0 if ti == 15 => 0,
            0 => 2400,
            _ => 0,
        };
        assert_eq!(field(&rt.sequencer.tracks[9]), want(9));
        assert_eq!(
            toast(&rt),
            format!("T10 {} RESET", ["LVL", "PAN", "FX1", "FX2"][row])
        );
        rt.long_press_encoder(EncoderId::Knob1);
        for ti in 8..12 {
            assert_eq!(field(&rt.sequencer.tracks[ti]), want(ti), "T{}", ti + 1);
            assert_engine(&rt, &format!("ch{}_{suffix}", ti + 1), want(ti));
        }
        assert_eq!(toast(&rt), "ROW RESET");
    }

    // Row 5 turns each track's filter / tone parameter
    rt.mixer_param_row = 4;
    rt.mixer_group_page = 0;
    let tr = rt.sequencer.tracks[1].clone();
    let mdef = rt
        .defs
        .machine_by_id(tr.active_machine_id())
        .unwrap()
        .clone();
    let pidx = mdef
        .parameters
        .iter()
        .position(|p| {
            let n = p.name.to_ascii_lowercase();
            n.contains("cut") || n.contains("flt") || n.contains("tone")
        })
        .unwrap_or(0);
    let before = tr.param_values[pidx];
    let m = mark(&rt);
    rt.press_button(ButtonId::Hyper);
    rt.turn_encoder(EncoderId::Knob2, -1);
    rt.release_button(ButtonId::Hyper);
    assert_eq!(
        rt.sequencer.tracks[1].param_values[pidx],
        (before - 1).max(0)
    );
    let sent = midi_since(&rt, m);
    let cc = param_cc(tr.base_cc, mdef.parameters[pidx].ctrl);
    assert!(
        sent.iter()
            .any(|b| b[0] & 0x0F == tr.midi_channel & 0x0F && b.contains(&cc)),
        "filter change reaches the engine: {sent:?}"
    );
    rt.click_encoder(EncoderId::Knob2);
    assert_eq!(
        rt.sequencer.tracks[1].param_values[pidx],
        mdef.parameters[pidx].def
    );
}

#[test]
fn tempo_page_sets_bpm_swing_signature_and_transport() {
    let mut rt = rt();
    rt.screen = Screen::Tempo;
    rt.turn_encoder(EncoderId::Knob1, 1);
    assert_eq!(rt.sequencer.bpm, 121.0);
    rt.press_button(ButtonId::Hyper);
    rt.turn_encoder(EncoderId::Knob1, -3);
    rt.release_button(ButtonId::Hyper);
    assert!((rt.sequencer.bpm - 120.7).abs() < 1e-3);
    rt.turn_encoder(EncoderId::Knob1, 64);
    rt.turn_encoder(EncoderId::Knob1, 64);
    rt.turn_encoder(EncoderId::Knob1, 64);
    assert_eq!(rt.sequencer.bpm, 300.0);
    for _ in 0..6 {
        rt.turn_encoder(EncoderId::Knob1, -64);
    }
    assert_eq!(rt.sequencer.bpm, 30.0);

    rt.turn_encoder(EncoderId::Knob2, 30);
    assert_eq!(rt.sequencer.shuffle, 30.0);
    rt.turn_encoder(EncoderId::Knob2, 64);
    rt.turn_encoder(EncoderId::Knob2, 64);
    assert_eq!(rt.sequencer.shuffle, 100.0);

    rt.turn_encoder(EncoderId::Knob3, 5);
    assert_eq!(rt.sequencer.time_sig_top, 5);
    rt.turn_encoder(EncoderId::Knob4, -1);
    assert_eq!(rt.sequencer.time_sig_bottom, 3);

    rt.click_encoder(EncoderId::Knob1);
    rt.click_encoder(EncoderId::Knob2);
    rt.click_encoder(EncoderId::Knob3);
    assert_eq!(rt.sequencer.bpm, 120.0);
    assert_eq!(rt.sequencer.shuffle, 0.0);
    assert_eq!(rt.sequencer.time_sig_top, 4);

    rt.click_encoder(EncoderId::Knob4);
    assert!(rt.sequencer.playing);
    assert_eq!(toast(&rt), "PLAY");
    rt.click_encoder(EncoderId::Knob4);
    assert!(!rt.sequencer.playing);
    assert_eq!(toast(&rt), "STOP");
}

#[test]
fn ctag_plugin_knobs_turn_and_push_the_plugins_parameters() {
    let mut rt = rt();
    let pid = rt
        .ctag_plugins
        .iter()
        .find(|p| p.as_str() != "GrooveBoxRack")
        .cloned()
        .unwrap();
    rt.switch_ctag_plugin(&pid).unwrap();
    let specs = rt.ctag_active_params.clone();
    let (i, wide) = specs
        .iter()
        .enumerate()
        .find(|(_, s)| s.max - s.min >= 128)
        .map(|(i, s)| (i, s.clone()))
        .expect("a wide-range parameter");
    rt.ctag_param_page = i / 4;
    let knob = KNOBS[i % 4];

    rt.press_button(ButtonId::Hyper);
    rt.turn_encoder(knob, -1);
    rt.release_button(ButtonId::Hyper);
    let v = rt.ctag_active_params[i].current;
    assert_eq!(v, (wide.current - 1).max(wide.min));
    assert_engine(&rt, &wide.id, v);
    for _ in 0..200 {
        rt.turn_encoder(knob, 64);
    }
    assert_eq!(rt.ctag_active_params[i].current, wide.max);
    assert_engine(&rt, &wide.id, wide.max);

    // Push centres a range and flips a switch
    rt.click_encoder(knob);
    assert_eq!(rt.ctag_active_params[i].current, (wide.min + wide.max) / 2);
    if let Some(b) = specs.iter().position(|s| s.max - s.min == 1) {
        rt.ctag_param_page = b / 4;
        let before = rt.ctag_active_params[b].current;
        rt.click_encoder(KNOBS[b % 4]);
        assert_ne!(rt.ctag_active_params[b].current, before);
        assert_engine(&rt, &specs[b].id, rt.ctag_active_params[b].current);
    }
}

#[test]
fn long_press_elsewhere_acts_as_a_push() {
    let mut rt = rt();
    rt.screen = Screen::Tempo;
    rt.sequencer.bpm = 90.0;
    rt.long_press_encoder(EncoderId::Knob1);
    assert_eq!(rt.sequencer.bpm, 120.0);
    rt.screen = Screen::ProjectMenu;
    rt.project_cursor = 13;
    rt.long_press_encoder(EncoderId::Knob2);
    assert_eq!(rt.screen, Screen::FirmwareInfo);
    assert_eq!(rt.last_touched_knob, Some(1));
}

#[test]
fn browsers_follow_the_encoders() {
    let _rom = crate::test_util::lock_sample_rom();
    let mut rt = rt();
    rt.screen = Screen::SoundPresetBrowser;
    rt.turn_encoder(EncoderId::Knob1, 1);
    assert_eq!(rt.sound_preset_cursor, 1);
    rt.click_encoder(EncoderId::Knob1);
    assert_eq!(rt.screen, Screen::Sound);

    rt.screen = Screen::TrackKitBrowser;
    rt.turn_encoder(EncoderId::Knob1, -1);
    assert_eq!(rt.track_kit_cursor, rt.sd_library.track_kits.len() - 1);
    rt.click_encoder(EncoderId::Knob1);
    assert_eq!(rt.screen, Screen::Sound);

    rt.screen = Screen::CtagPluginBrowser;
    let target = rt
        .ctag_plugins
        .iter()
        .position(|p| p != "GrooveBoxRack")
        .unwrap();
    rt.ctag_plugin_cursor = target;
    rt.click_encoder(EncoderId::Knob2);
    assert_eq!(rt.screen, Screen::CtagPluginControl);
    // Kits can switch the process-wide sample kit: leave the default in place
    let _ = rt.engine.set_active_sample_kit(0);
}
