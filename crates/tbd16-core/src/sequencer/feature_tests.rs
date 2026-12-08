//! Sequencer features as the panel exposes them: Euclid, arp directions and octaves,
//! probability, gate and pattern length, track speeds, LFO / random automation, mute and solo,
//! DAW MIDI routing, and the pattern clipboard.

use super::*;

const SR: f32 = 48_000.0;
/// One 16th at 120 BPM and 48 kHz.
const STEP: u64 = 6_000;
const BS: usize = 500;

fn defs() -> SynthDefinitions {
    SynthDefinitions::load_embedded()
}

fn blank(defs: &SynthDefinitions) -> Sequencer {
    let mut seq = Sequencer::new(defs);
    seq.clear_all_patterns();
    seq.bpm = 120.0;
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
        }
    }
    seq.playing = true;
    seq.reset_playhead();
    seq
}

/// Runs `steps` sixteenths and returns (time, message) for the internal and DAW outputs.
#[expect(clippy::type_complexity, reason = "test helper")]
fn run(
    seq: &mut Sequencer,
    defs: &SynthDefinitions,
    steps: u64,
) -> (Vec<(u64, [u8; 3])>, Vec<(u64, [u8; 3])>) {
    let blocks = (steps * STEP).div_ceil(BS as u64) as usize;
    let mut int_all = Vec::new();
    let mut daw_all = Vec::new();
    let mut int_m = Vec::with_capacity(8192);
    let mut daw_m = Vec::with_capacity(8192);
    for b in 0..blocks {
        int_m.clear();
        daw_m.clear();
        seq.advance_with_host_and_daw_out(BS, SR, defs, None, false, None, &mut int_m, &mut daw_m);
        let t0 = (b * BS) as u64;
        int_all.extend(int_m.iter().map(|e| (t0 + e.offset as u64, e.bytes)));
        daw_all.extend(daw_m.iter().map(|e| (t0 + e.offset as u64, e.bytes)));
    }
    (int_all, daw_all)
}

fn ons(ev: &[(u64, [u8; 3])], ch: u8) -> Vec<(u64, u8)> {
    ev.iter()
        .filter(|(_, b)| b[0] == 0x90 | ch && b[2] > 0)
        .map(|&(t, b)| (t, b[1]))
        .collect()
}

fn melodic(seq: &Sequencer) -> usize {
    seq.tracks
        .iter()
        .position(|t| !t.is_drum && !is_external_midi_machine(t.active_machine_id()))
        .unwrap()
}

#[test]
fn mode_speed_and_direction_menus_cycle_both_ways() {
    for m in [
        TrackPlayMode::Normal,
        TrackPlayMode::Arp,
        TrackPlayMode::Eucl,
    ] {
        assert_eq!(m.next().prev(), m);
        assert_eq!(m.next().next().next(), m);
        assert!(!m.label().is_empty());
    }
    for d in [
        ArpDirection::Up,
        ArpDirection::Down,
        ArpDirection::UpDown,
        ArpDirection::Random,
    ] {
        assert_eq!(d.next().prev(), d);
        assert_eq!(d.next().next().next().next(), d);
        assert!(!d.label().is_empty());
    }
    for a in [
        ParamAutoMode::Fixed,
        ParamAutoMode::Lfo,
        ParamAutoMode::Random,
    ] {
        assert_eq!(a.next().prev(), a);
        assert!(!a.label().is_empty());
    }
    // Speeds stop at the ends instead of wrapping, and are ordered by multiplier
    let mut s = TrackSpeed::Quarter;
    assert_eq!(s.prev(), TrackSpeed::Quarter);
    let mut labels = vec![s.label()];
    while s.next() != s {
        let n = s.next();
        assert!(n.multiplier() > s.multiplier());
        assert_eq!(n.prev(), s);
        s = n;
        labels.push(s.label());
    }
    assert_eq!(s, TrackSpeed::Quad);
    assert_eq!(labels, ["1/4x", "1/2x", "3/4x", "1x", "3/2x", "2x", "4x"]);
}

#[test]
fn euclid_spreads_hits_evenly_and_rotates() {
    let defs = defs();
    let mut seq = blank(&defs);
    let tr = &mut seq.tracks[0];
    let hits = |tr: &TrackState| -> Vec<usize> {
        let p = tr.active_pattern_data();
        (0..p.length).filter(|&i| p.steps[i].active).collect()
    };
    tr.eucl_k = 3;
    tr.eucl_n = 8;
    tr.eucl_rot = 0;
    tr.apply_euclidean();
    assert_eq!(hits(tr), vec![0, 3, 6]);
    assert_eq!(tr.active_pattern_data().length, 8);
    tr.eucl_rot = 1;
    tr.apply_euclidean();
    assert_eq!(hits(tr), vec![1, 4, 7]);

    tr.eucl_k = 5;
    tr.eucl_n = 16;
    tr.eucl_rot = 0;
    tr.apply_euclidean();
    let h = hits(tr);
    assert_eq!(h.len(), 5);
    let gaps: Vec<usize> = h.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(gaps.iter().all(|&g| g == 3 || g == 4), "{h:?}");

    tr.eucl_k = 0;
    tr.apply_euclidean();
    assert!(hits(tr).is_empty());
    tr.eucl_k = 99;
    tr.eucl_n = 99;
    tr.eucl_rot = 200;
    tr.apply_euclidean();
    assert_eq!((tr.eucl_n, tr.eucl_k), (MAX_STEPS, MAX_STEPS));
    assert!(tr.eucl_rot < MAX_STEPS);
    assert_eq!(hits(tr).len(), MAX_STEPS);
}

#[test]
fn pattern_length_loops_the_track_and_tracks_loop_independently() {
    let defs = defs();
    let mut seq = blank(&defs);
    seq.tracks[0].patterns[0].steps[0].active = true;
    seq.tracks[0].patterns[0].length = 5;
    seq.tracks[1].patterns[0].steps[0].active = true;
    let (int, _) = run(&mut seq, &defs, 16);
    let ch0 = seq.tracks[0].midi_channel & 0x0F;
    let n0 = seq.tracks[0].drum_note;
    let n1 = seq.tracks[1].drum_note;
    let t0: Vec<u64> = ons(&int, ch0)
        .into_iter()
        .filter(|e| e.1 == n0)
        .map(|e| e.0 / STEP)
        .collect();
    let t1: Vec<u64> = ons(&int, seq.tracks[1].midi_channel & 0x0F)
        .into_iter()
        .filter(|e| e.1 == n1)
        .map(|e| e.0 / STEP)
        .collect();
    assert_eq!(t0, vec![0, 5, 10, 15]);
    assert_eq!(t1, vec![0]);
}

#[test]
fn probability_zero_never_plays_and_half_plays_about_half() {
    let defs = defs();
    let mut seq = blank(&defs);
    let ch = seq.tracks[0].midi_channel & 0x0F;
    for st in &mut seq.tracks[0].patterns[0].steps[..16] {
        st.active = true;
        st.probability = 0;
    }
    let (int, _) = run(&mut seq, &defs, 32);
    assert!(ons(&int, ch).is_empty());

    for st in &mut seq.tracks[0].patterns[0].steps[..16] {
        st.probability = 50;
    }
    let (int, _) = run(&mut seq, &defs, 400);
    let n = ons(&int, ch).len();
    assert!((140..=260).contains(&n), "{n} of 400 at 50%");
}

#[test]
fn gate_length_sets_when_the_note_ends() {
    let defs = defs();
    for gate in [1u64, 2, 4] {
        let mut seq = blank(&defs);
        let ti = melodic(&seq);
        let ch = seq.tracks[ti].midi_channel & 0x0F;
        let st = &mut seq.tracks[ti].patterns[0].steps[0];
        st.active = true;
        st.note = 50;
        st.gate_steps = gate as u8;
        let (int, _) = run(&mut seq, &defs, 8);
        let on = int
            .iter()
            .find(|(_, b)| b[..] == [0x90 | ch, 50, b[2]] && b[2] > 0)
            .unwrap()
            .0;
        let off = int
            .iter()
            .find(|(_, b)| b[0] == 0x80 | ch && b[1] == 50)
            .expect("note-off")
            .0;
        let want = STEP * gate * 3 / 4;
        assert!(
            (off - on).abs_diff(want) <= BS as u64,
            "gate {gate}: {} samples, want {want}",
            off - on
        );
    }
}

#[test]
fn track_speeds_scale_the_hit_rate() {
    let defs = defs();
    for (speed, hits_in_32) in [
        (TrackSpeed::Quarter, 2),
        (TrackSpeed::Half, 4),
        (TrackSpeed::Normal, 8),
        (TrackSpeed::Double, 16),
        (TrackSpeed::Quad, 32),
    ] {
        let mut seq = blank(&defs);
        seq.tracks[0].speed = speed;
        for (i, st) in seq.tracks[0].patterns[0].steps[..16].iter_mut().enumerate() {
            st.active = i % 4 == 0;
        }
        let (int, _) = run(&mut seq, &defs, 32);
        let n = ons(&int, seq.tracks[0].midi_channel & 0x0F)
            .iter()
            .filter(|e| e.1 == seq.tracks[0].drum_note)
            .count();
        assert!(
            n.abs_diff(hits_in_32) <= 1,
            "{speed:?}: {n} hits, want {hits_in_32}"
        );
    }
}

#[test]
fn arp_directions_and_octaves_order_the_held_notes() {
    let defs = defs();
    let cases: [(ArpDirection, u8, Vec<u8>); 3] = [
        (ArpDirection::Up, 1, vec![60, 64, 67, 60, 64, 67]),
        (ArpDirection::Down, 1, vec![67, 64, 60, 67, 64, 60]),
        (ArpDirection::UpDown, 1, vec![60, 64, 67, 64, 60, 64]),
    ];
    for (dir, octaves, want) in cases {
        let mut seq = blank(&defs);
        let ti = melodic(&seq);
        let ch = seq.tracks[ti].midi_channel & 0x0F;
        let tr = &mut seq.tracks[ti];
        tr.mode = TrackPlayMode::Arp;
        tr.arp.direction = dir;
        tr.arp.octaves = octaves;
        tr.held_arp_notes = vec![67, 60, 64, 60];
        let (int, _) = run(&mut seq, &defs, 6);
        let got: Vec<u8> = ons(&int, ch).iter().map(|e| e.1).collect();
        assert_eq!(got[..6], want[..], "{dir:?}");
    }

    // Octaves repeat the pool higher up; Random stays inside the pool
    let mut seq = blank(&defs);
    let ti = melodic(&seq);
    let ch = seq.tracks[ti].midi_channel & 0x0F;
    let tr = &mut seq.tracks[ti];
    tr.mode = TrackPlayMode::Arp;
    tr.arp.octaves = 3;
    tr.held_arp_notes = vec![60, 62];
    let (int, _) = run(&mut seq, &defs, 6);
    let got: Vec<u8> = ons(&int, ch).iter().map(|e| e.1).collect();
    assert_eq!(got[..6], [60, 62, 72, 74, 84, 86]);

    seq.tracks[ti].arp.direction = ArpDirection::Random;
    seq.reset_playhead();
    let (int, _) = run(&mut seq, &defs, 64);
    let got: Vec<u8> = ons(&int, ch).iter().map(|e| e.1).collect();
    let pool = [60u8, 62, 72, 74, 84, 86];
    assert!(got.iter().all(|n| pool.contains(n)), "{got:?}");
    let distinct: std::collections::BTreeSet<_> = got.iter().collect();
    assert!(distinct.len() >= 4, "random covers the pool: {distinct:?}");

    // Arp gate shortens notes
    let mut seq = blank(&defs);
    let tr = &mut seq.tracks[ti];
    tr.mode = TrackPlayMode::Arp;
    tr.arp.gate_pct = 35;
    tr.held_arp_notes = vec![60];
    let (int, _) = run(&mut seq, &defs, 3);
    let on = int
        .iter()
        .find(|(_, b)| b[0] == 0x90 | ch && b[2] > 0)
        .unwrap()
        .0;
    let off = int.iter().find(|(_, b)| b[0] == 0x80 | ch).unwrap().0;
    assert!(
        (off - on).abs_diff(STEP * 35 / 100) <= BS as u64,
        "{}",
        off - on
    );
}

#[test]
fn lfo_and_random_automation_modulate_the_parameter_on_each_hit() {
    let defs = defs();
    let mut seq = blank(&defs);
    let ti = 0;
    let tr = &seq.tracks[ti];
    let ch = tr.midi_channel & 0x0F;
    let mdef = defs.machine_by_id(tr.active_machine_id()).unwrap();
    let pidx = 0;
    let cc = param_cc(tr.base_cc, mdef.parameters[pidx].ctrl);
    for st in &mut seq.tracks[ti].patterns[0].steps[..16] {
        st.active = true;
    }
    let ccs = |ev: &[(u64, [u8; 3])]| -> Vec<u8> {
        ev.iter()
            .filter(|(_, b)| b[0] == 0xB0 | ch && b[1] == cc)
            .map(|(_, b)| b[2])
            .collect()
    };

    // Fixed or zero amount: nothing extra is sent
    let (int, _) = run(&mut seq, &defs, 8);
    assert!(ccs(&int).is_empty());
    seq.tracks[ti].param_auto.insert(
        pidx,
        ParamAutomation {
            mode: ParamAutoMode::Lfo,
            amount: 0,
            ..Default::default()
        },
    );
    let (int, _) = run(&mut seq, &defs, 8);
    assert!(ccs(&int).is_empty());

    // LFO: one value per hit, following a sine over the period
    seq.tracks[ti].param_auto.insert(
        pidx,
        ParamAutomation {
            mode: ParamAutoMode::Lfo,
            amount: 100,
            speed: 1,
            period_steps: 16,
        },
    );
    let (int, _) = run(&mut seq, &defs, 16);
    let v = ccs(&int);
    assert_eq!(v.len(), 16, "one CC per hit");
    let (lo, hi) = (*v.iter().min().unwrap(), *v.iter().max().unwrap());
    assert!(hi - lo > 40, "the LFO sweeps: {v:?}");
    let peak = v.iter().position(|&x| x == hi).unwrap();
    let trough = v.iter().position(|&x| x == lo).unwrap();
    assert!(
        peak.abs_diff(trough) >= 6,
        "peak and trough half a period apart: {v:?}"
    );

    // Random: values vary, and switching back to Fixed reverts to the base value once
    seq.tracks[ti].param_auto.get_mut(&pidx).unwrap().mode = ParamAutoMode::Random;
    let (int, _) = run(&mut seq, &defs, 16);
    let v = ccs(&int);
    let distinct: std::collections::BTreeSet<_> = v.iter().collect();
    assert!(distinct.len() > 4, "{v:?}");
    seq.tracks[ti].param_auto.get_mut(&pidx).unwrap().mode = ParamAutoMode::Fixed;
    let (int, _) = run(&mut seq, &defs, 4);
    let base = mdef.parameters[pidx].to_midi_cc7(seq.tracks[ti].param_values[pidx]);
    assert_eq!(ccs(&int), vec![base], "one revert, then quiet");
}

#[test]
fn muted_and_soloed_tracks_play_as_the_panel_shows() {
    let defs = defs();
    let mut seq = blank(&defs);
    for tr in &mut seq.tracks[..4] {
        tr.patterns[0].steps[0].active = true;
    }
    seq.tracks[1].muted = true;
    let heard = |seq: &mut Sequencer| -> Vec<usize> {
        seq.reset_playhead();
        let (int, _) = run(seq, &defs, 1);
        (0..4)
            .filter(|&ti| {
                let t = &seq.tracks[ti];
                ons(&int, t.midi_channel & 0x0F)
                    .iter()
                    .any(|e| e.1 == t.drum_note)
            })
            .collect()
    };
    assert_eq!(heard(&mut seq), vec![0, 2, 3]);
    seq.tracks[2].soloed = true;
    seq.tracks[1].soloed = true;
    assert_eq!(heard(&mut seq), vec![1, 2], "solo beats mute");
    assert!(!seq.is_track_audible(99));
}

#[test]
fn daw_output_gets_external_tracks_or_everything_when_asked() {
    let defs = defs();
    let mut seq = blank(&defs);
    seq.tracks[0].patterns[0].steps[0].active = true;
    let ch0 = seq.tracks[0].midi_channel & 0x0F;
    let (int, daw) = run(&mut seq, &defs, 2);
    assert_eq!(ons(&int, ch0).len(), 1);
    assert!(daw.is_empty(), "internal machines stay internal by default");

    seq.midi_out_all_tracks = true;
    seq.reset_playhead();
    let (_, daw) = run(&mut seq, &defs, 2);
    assert_eq!(ons(&daw, ch0).len(), 1);
    assert!(
        daw.iter().any(|(_, b)| b[0] == 0x80 | ch0),
        "drum hits get a note-off on the DAW side"
    );

    // External MIDI machines only go to the host
    if let Some((ti, pos)) = seq.tracks.iter().enumerate().find_map(|(i, t)| {
        t.available_machines
            .iter()
            .position(|m| is_external_midi_machine(m))
            .map(|p| (i, p))
    }) {
        seq.midi_out_all_tracks = false;
        seq.clear_all_patterns();
        seq.tracks[ti].machine_idx = pos;
        seq.tracks[ti].patterns[0].steps[0].active = true;
        seq.reset_playhead();
        let ch = seq.tracks[ti].midi_channel & 0x0F;
        let (int, daw) = run(&mut seq, &defs, 2);
        assert!(ons(&int, ch).is_empty());
        assert_eq!(ons(&daw, ch).len(), 1);
    }
}

#[test]
fn clipboard_and_clear_work_per_track_and_reject_bad_indices() {
    let defs = defs();
    let mut seq = blank(&defs);
    assert!(!seq.paste_active_pattern(0), "nothing copied yet");
    seq.tracks[3].patterns[0].steps[7].active = true;
    seq.tracks[3].patterns[0].steps[7].plocks.insert(1, 5);
    seq.tracks[3].patterns[0].length = 12;
    assert!(seq.copy_active_pattern(3));
    assert!(!seq.copy_active_pattern(NUM_TRACKS));
    seq.tracks[9].active_pattern = 5;
    assert!(seq.paste_active_pattern(9));
    assert!(!seq.paste_active_pattern(NUM_TRACKS));
    let p = &seq.tracks[9].patterns[5];
    assert!(p.steps[7].active && p.steps[7].plocks[&1] == 5 && p.length == 12);

    seq.tracks[9].patterns[5].steps[7].ratchets = 4;
    seq.clear_track_active_pattern(9);
    let st = &seq.tracks[9].patterns[5].steps[7];
    assert!(!st.active && st.plocks.is_empty() && st.ratchets == 1);
    assert!(
        seq.tracks[3].patterns[0].steps[7].active,
        "source untouched"
    );
    seq.clear_track_active_pattern(NUM_TRACKS);

    // Global launch: now when stopped, at the next bar when playing
    seq.playing = false;
    assert!(!seq.queue_global_pattern(9), "clamped and launched at once");
    assert!(seq
        .tracks
        .iter()
        .all(|t| t.active_pattern == NUM_PATTERNS - 1));
}

#[test]
fn demo_grooves_fill_all_six_patterns() {
    let defs = defs();
    let mut seq = blank(&defs);
    seq.load_demo_pattern();
    for p in 0..NUM_PATTERNS {
        let hits: usize = seq
            .tracks
            .iter()
            .map(|t| t.patterns[p].steps.iter().filter(|s| s.active).count())
            .sum();
        assert!(hits >= 8, "pattern {} has {hits} hits", p + 1);
    }
}

#[test]
fn rewinding_keeps_pending_note_offs_only() {
    let defs = defs();
    let mut seq = blank(&defs);
    let ti = melodic(&seq);
    let ch = seq.tracks[ti].midi_channel & 0x0F;
    let st = &mut seq.tracks[ti].patterns[0].steps[0];
    st.active = true;
    st.note = 70;
    st.ratchets = 4;
    st.micro_timing = 40;
    // Run into the step so ratchets are scheduled ahead
    let mut int_m = Vec::with_capacity(1024);
    let mut daw_m = Vec::with_capacity(1024);
    seq.advance_with_host_and_daw_out(64, SR, &defs, None, false, None, &mut int_m, &mut daw_m);
    assert!(!seq.scheduled_events.is_empty());
    seq.reset_playhead();
    assert!(seq.scheduled_events.iter().all(|e| e.is_note_off()));
    assert!(seq.scheduled_events.iter().all(|e| e.delay_samples == 0));

    // Stop flushes them out, internal and (when routed) DAW
    int_m.clear();
    seq.stop_active_notes_split(&mut int_m, &mut daw_m);
    assert!(seq.scheduled_events.is_empty());
    assert!(int_m
        .iter()
        .all(|e| e.bytes[0] == 0x80 | ch && e.offset == 0));
}

#[test]
fn midi_message_lengths_and_sorting() {
    assert_eq!(midi_message_len(0x93), 3);
    assert_eq!(midi_message_len(0xC5), 2);
    assert_eq!(midi_message_len(0xD0), 2);
    assert_eq!(midi_message_len(0xF8), 1);
    assert_eq!(midi_message_len(0xF0), 0, "SysEx is not supported here");
    assert_eq!(midi_message_len(0x40), 0, "data byte");
    let pc = TimedMidi::new(0, [0xC1, 5, 99]);
    assert_eq!(pc.as_bytes(), &[0xC1, 5]);

    let mut v = vec![
        TimedMidi::new(5, [0x90, 1, 1]),
        TimedMidi::new(0, [0x90, 2, 1]),
        TimedMidi::new(5, [0x80, 1, 0]),
        TimedMidi::new(3, [0x90, 3, 1]),
    ];
    sort_timed_midi(&mut v);
    let order: Vec<(u32, u8)> = v.iter().map(|e| (e.offset, e.bytes[0])).collect();
    assert_eq!(
        order,
        vec![(0, 0x90), (3, 0x90), (5, 0x90), (5, 0x80)],
        "stable"
    );
}
