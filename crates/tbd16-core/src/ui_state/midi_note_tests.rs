//! Incoming notes and controllers no map claims: what a MIDI keyboard on the active track does.

use super::test_rig::*;
use super::*;
use crate::sequencer::TrackPlayMode;

fn feed(rt: &mut Tbd16Runtime, msgs: &[[u8; 3]]) {
    let midi: Vec<TimedMidi> = msgs.iter().map(|&b| TimedMidi::new(0, b)).collect();
    let mut l = vec![0.0f32; 64];
    let mut r = vec![0.0f32; 64];
    rt.process_audio(&mut l, &mut r, 48_000.0, &midi, None, false);
}

#[test]
fn notes_play_the_engine_and_flash_the_active_track() {
    let mut rt = rt();
    let ti = synth_track(&rt);
    rt.active_track = ti;
    rt.sequencer.tracks[ti].trigger_flash = 0.0;
    let ch = rt.sequencer.tracks[ti].midi_channel & 0x0F;
    // The engine receives the note during the block; the flash is the visible trace
    feed(&mut rt, &[[0x90 | ch, 60, 100]]);
    assert!(rt.sequencer.tracks[ti].trigger_flash > 0.5);
    // A note-on with velocity 0 is a note-off and does not flash
    rt.sequencer.tracks[ti].trigger_flash = 0.0;
    feed(&mut rt, &[[0x90 | ch, 60, 0]]);
    assert_eq!(rt.sequencer.tracks[ti].trigger_flash, 0.0);
}

#[test]
fn held_notes_feed_the_arpeggiator() {
    let mut rt = rt();
    let ti = synth_track(&rt);
    rt.active_track = ti;
    rt.sequencer.tracks[ti].mode = TrackPlayMode::Arp;
    feed(
        &mut rt,
        &[[0x90, 60, 100], [0x90, 64, 100], [0x90, 60, 100]],
    );
    assert_eq!(rt.sequencer.tracks[ti].held_arp_notes, vec![60, 64]);
    feed(&mut rt, &[[0x80, 60, 0]]);
    assert_eq!(rt.sequencer.tracks[ti].held_arp_notes, vec![64]);
    feed(&mut rt, &[[0x90, 64, 0]]);
    assert!(rt.sequencer.tracks[ti].held_arp_notes.is_empty());

    // Only in Arp mode
    rt.sequencer.tracks[ti].mode = TrackPlayMode::Normal;
    feed(&mut rt, &[[0x90, 67, 100]]);
    assert!(rt.sequencer.tracks[ti].held_arp_notes.is_empty());
}

#[test]
fn live_recording_writes_played_notes_into_the_pattern() {
    let mut rt = rt();
    let ti = synth_track(&rt);
    rt.active_track = ti;
    for s in &mut rt.sequencer.tracks[ti].active_pattern_data_mut().steps {
        s.active = false;
    }
    // Not while stopped
    rt.record_mode = RecordMode::Live;
    feed(&mut rt, &[[0x90, 62, 90]]);
    assert!(rt.sequencer.tracks[ti]
        .active_pattern_data()
        .steps
        .iter()
        .all(|s| !s.active));

    rt.sequencer.playing = true;
    let cur = rt.sequencer.tracks[ti].current_step;
    let midi = [TimedMidi::new(0, [0x90, 62, 90])];
    let (mut l, mut r) = (vec![0.0f32; 1], vec![0.0f32; 1]);
    rt.process_audio(&mut l, &mut r, 48_000.0, &midi, None, false);
    let step = &rt.sequencer.tracks[ti].active_pattern_data().steps[cur];
    assert!(step.active, "step {} not recorded", cur + 1);
    assert_eq!(step.note, 62);
    assert_eq!(step.velocity, 90);

    // Not without live record
    rt.sequencer.playing = false;
    rt.record_mode = RecordMode::Off;
    rt.sequencer.tracks[ti].active_pattern_data_mut().steps[cur].active = false;
    rt.sequencer.playing = true;
    let (mut l, mut r) = (vec![0.0f32; 1], vec![0.0f32; 1]);
    rt.process_audio(&mut l, &mut r, 48_000.0, &midi, None, false);
    let cur = rt.sequencer.tracks[ti].current_step;
    assert!(!rt.sequencer.tracks[ti].active_pattern_data().steps[cur].active);
}

#[test]
fn live_recording_on_a_drum_track_keeps_the_drum_note() {
    let mut rt = rt();
    let ti = (0..NUM_TRACKS)
        .find(|&i| rt.sequencer.tracks[i].is_drum)
        .unwrap();
    rt.active_track = ti;
    let drum_note = rt.sequencer.tracks[ti].active_pattern_data().steps[0].note;
    for s in &mut rt.sequencer.tracks[ti].active_pattern_data_mut().steps {
        s.active = false;
    }
    rt.record_mode = RecordMode::Live;
    rt.sequencer.playing = true;
    let cur = rt.sequencer.tracks[ti].current_step;
    let midi = [TimedMidi::new(0, [0x99, 70, 64])];
    let (mut l, mut r) = (vec![0.0f32; 1], vec![0.0f32; 1]);
    rt.process_audio(&mut l, &mut r, 48_000.0, &midi, None, false);
    let step = &rt.sequencer.tracks[ti].active_pattern_data().steps[cur];
    assert!(step.active);
    assert_eq!(step.note, drum_note);
    assert_eq!(step.velocity, 64);
}

#[test]
fn unclaimed_controllers_and_other_messages_change_no_panel_state() {
    let mut rt = rt();
    // A controller on a channel no track or map uses, pitch bend and aftertouch: the runtime
    // changes nothing it owns
    let before = rt.snapshot_json();
    feed(&mut rt, &[[0xBE, 1, 64], [0xEE, 0, 64], [0xAE, 60, 10]]);
    assert_eq!(rt.snapshot_json(), before);
    // Malformed / empty input is ignored
    let empty = TimedMidi::new(0, [0, 0, 0]);
    let (mut l, mut r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
    rt.process_audio(&mut l, &mut r, 48_000.0, &[empty], None, false);
    assert!(l.iter().all(|x| x.is_finite()));
}
