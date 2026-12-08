//! Panel buttons, D-pad, overlays and menus: every screen change and button combination the
//! README and the OLED labels promise, driven through `press_button`/`release_button` the way the
//! editor and the keyboard map drive them.

use super::test_rig::*;
use super::*;
use crate::io_jobs::IoRequest;

#[test]
fn any_button_leaves_the_boot_splash() {
    for btn in [ButtonId::Play, ButtonId::Shift, ButtonId::Left, step(3)] {
        let mut rt = rt();
        rt.screen = Screen::BootSplash;
        rt.record_mode = RecordMode::Off;
        tap(&mut rt, btn);
        assert_ne!(rt.screen, Screen::BootSplash, "{btn:?}");
    }
    let mut rt = rt();
    rt.screen = Screen::BootSplash;
    rt.turn_encoder(EncoderId::Knob1, 1);
    assert_eq!(rt.screen, Screen::Sound);
    rt.screen = Screen::BootSplash;
    rt.click_encoder(EncoderId::Knob1);
    assert_eq!(rt.screen, Screen::Sound);
}

#[test]
fn function_buttons_open_and_close_their_screens() {
    let mut rt = rt();

    // FUNC1: project menu, again to go back; with SHIFT the CTAG plugin browser
    tap(&mut rt, ButtonId::Func1);
    assert_eq!(rt.screen, Screen::ProjectMenu);
    tap(&mut rt, ButtonId::Func1);
    assert_eq!(rt.screen, Screen::Sound);
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Func1);
    assert_eq!(rt.screen, Screen::CtagPluginBrowser);

    // FUNC2: global sound and back from any of its pages; with SHIFT the delay page
    rt.screen = Screen::Sound;
    tap(&mut rt, ButtonId::Func2);
    assert_eq!(rt.screen, Screen::GlobalSound);
    tap(&mut rt, ButtonId::Func2);
    assert_eq!(rt.screen, Screen::Sound);
    for s in [
        Screen::Mixer,
        Screen::Tempo,
        Screen::Fx1,
        Screen::Fx2,
        Screen::Master,
    ] {
        rt.screen = s;
        tap(&mut rt, ButtonId::Func2);
        assert_eq!(rt.screen, Screen::Sound, "FUNC2 from {s:?}");
    }
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Func2);
    assert_eq!(rt.screen, Screen::Fx1);

    // FUNC3 (x): Sound -> track mixer -> track params -> Sound
    rt.screen = Screen::Sound;
    for expect in [Screen::TrackMixer, Screen::TrackParams, Screen::Sound] {
        tap(&mut rt, ButtonId::Func3);
        assert_eq!(rt.screen, expect);
    }

    // FUNC4 (y): pattern select; with SHIFT the kit browser, toggled
    tap(&mut rt, ButtonId::Func4);
    assert_eq!(rt.screen, Screen::PatternSelect);
    rt.screen = Screen::Sound;
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Func4);
    assert_eq!(rt.screen, Screen::TrackKitBrowser);
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Func4);
    assert_eq!(rt.screen, Screen::Sound);

    // SHIFT + FUNC3: sound preset browser, toggled
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Func3);
    assert_eq!(rt.screen, Screen::SoundPresetBrowser);
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Func3);
    assert_eq!(rt.screen, Screen::Sound);
}

#[test]
fn held_buttons_are_tracked_until_released() {
    let mut rt = rt();
    for (btn, held) in [
        (
            ButtonId::Shift,
            (|r: &Tbd16Runtime| r.shift_held) as fn(&Tbd16Runtime) -> bool,
        ),
        (ButtonId::Hyper, |r| r.hyper_held),
        (ButtonId::Func3, |r| r.func3_held),
        (ButtonId::Func4, |r| r.func4_held),
        (ButtonId::Func5, |r| r.func5_held),
    ] {
        rt.screen = Screen::Sound;
        rt.press_button(btn);
        assert!(held(&rt), "{btn:?} held");
        rt.release_button(btn);
        assert!(!held(&rt), "{btn:?} released");
    }
    rt.screen = Screen::Sound;
    rt.press_button(step(4));
    assert_eq!(rt.held_step, Some(4));
    rt.release_button(step(4));
    assert_eq!(rt.held_step, None);
}

#[test]
fn track_select_overlay_selects_mutes_and_solos() {
    let mut rt = rt();
    tap(&mut rt, ButtonId::Func6);
    assert_eq!(rt.overlay, Overlay::TrackSelect);
    tap(&mut rt, ButtonId::Func6);
    assert_eq!(rt.overlay, Overlay::None);

    // Step picks the track and closes the overlay
    tap(&mut rt, ButtonId::Func6);
    rt.param_page = 2;
    tap(&mut rt, step(9));
    assert_eq!(rt.active_track, 9);
    assert_eq!(rt.param_page, 0);
    assert_eq!(rt.overlay, Overlay::None);
    assert_eq!(rt.screen, Screen::Sound);

    // SHIFT + step mutes, HYPER + step solos, and the overlay stays open
    tap(&mut rt, ButtonId::Func6);
    tap_with(&mut rt, ButtonId::Shift, step(3));
    assert!(rt.sequencer.tracks[3].muted);
    assert!(!rt.sequencer.is_track_audible(3));
    assert_eq!(rt.overlay, Overlay::TrackSelect);
    tap_with(&mut rt, ButtonId::Shift, step(3));
    assert!(!rt.sequencer.tracks[3].muted);

    tap_with(&mut rt, ButtonId::Hyper, step(5));
    assert!(rt.sequencer.tracks[5].soloed);
    assert!(rt.sequencer.is_track_audible(5));
    assert!(!rt.sequencer.is_track_audible(0));
    assert_eq!(toast(&rt), "T6 SOLO ON");
    tap_with(&mut rt, ButtonId::Hyper, step(5));
    assert!(rt.sequencer.is_track_audible(0));
    assert_eq!(rt.overlay, Overlay::TrackSelect);

    // SHIFT + Up opens it too
    rt.overlay = Overlay::None;
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Up);
    assert_eq!(rt.overlay, Overlay::TrackSelect);
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Up);
    assert_eq!(rt.overlay, Overlay::None);
}

#[test]
fn quick_jump_overlay_reaches_every_page() {
    let targets = [
        (1u8, Screen::PatternSelect),
        (2, Screen::Mixer),
        (3, Screen::Tempo),
        (4, Screen::Master),
        (5, Screen::Fx1),
    ];
    for (s, expect) in targets {
        let mut rt = rt();
        tap_with(&mut rt, ButtonId::Shift, ButtonId::Func6);
        assert_eq!(rt.overlay, Overlay::MixerSelect);
        tap(&mut rt, step(s));
        assert_eq!(rt.screen, expect, "step {}", s + 1);
        assert_eq!(rt.overlay, Overlay::None);
    }
    let mut rt = rt();
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Func6);
    tap(&mut rt, step(0));
    assert_eq!(rt.overlay, Overlay::TrackSelect);

    // From track select SHIFT + FUNC6 goes back to the jump list; unused steps leave it open,
    // and SHIFT + FUNC6 again closes it
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Func6);
    assert_eq!(rt.overlay, Overlay::MixerSelect);
    tap(&mut rt, step(12));
    assert_eq!(rt.overlay, Overlay::MixerSelect);
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Func6);
    assert_eq!(rt.overlay, Overlay::None);
}

#[test]
fn pattern_select_assigns_launches_and_mutes() {
    let mut rt = rt();
    tap(&mut rt, ButtonId::Func4);
    assert_eq!(rt.screen, Screen::PatternSelect);

    // Up/Down move the pattern cursor (wrapping over 6), Left/Right the track
    tap(&mut rt, ButtonId::Up);
    assert_eq!(rt.pattern_cursor, NUM_PATTERNS - 1);
    tap(&mut rt, ButtonId::Down);
    tap(&mut rt, ButtonId::Down);
    tap(&mut rt, ButtonId::Down);
    assert_eq!(rt.pattern_cursor, 2);
    tap(&mut rt, ButtonId::Left);
    assert_eq!(rt.active_track, NUM_TRACKS - 1);
    tap(&mut rt, ButtonId::Right);
    tap(&mut rt, ButtonId::Right);
    assert_eq!(rt.active_track, 1);
    rt.turn_encoder(EncoderId::Knob1, 1);
    assert_eq!(rt.pattern_cursor, 3);

    // FUNC5 puts the active track on the cursor's pattern, with SHIFT every track
    tap(&mut rt, ButtonId::Func5);
    assert_eq!(rt.sequencer.tracks[1].active_pattern, 3);
    assert_eq!(rt.sequencer.tracks[0].active_pattern, 0);
    assert_eq!(toast(&rt), "T2 -> P4");
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Func5);
    assert!(rt.sequencer.tracks.iter().all(|t| t.active_pattern == 3));

    // Encoder push does the same
    rt.pattern_cursor = 1;
    rt.click_encoder(EncoderId::Knob1);
    assert_eq!(rt.sequencer.tracks[1].active_pattern, 1);
    assert_eq!(rt.sequencer.tracks[0].active_pattern, 3);

    // A plain step mutes that track
    tap(&mut rt, step(6));
    assert!(rt.sequencer.tracks[6].muted);
    tap(&mut rt, step(6));
    assert!(!rt.sequencer.tracks[6].muted);

    // HYPER + step 1-6 switches every track at once
    tap_with(&mut rt, ButtonId::Hyper, step(4));
    assert!(rt.sequencer.tracks.iter().all(|t| t.active_pattern == 4));
    assert_eq!(rt.pattern_cursor, 4);

    // SHIFT + step 1-6 while playing waits for the bar line
    rt.sequencer.playing = true;
    tap_with(&mut rt, ButtonId::Shift, step(2));
    assert_eq!(rt.sequencer.pending_global_pattern, Some(2));
    assert_eq!(toast(&rt), "QUEUED ALL -> P3");
    assert!(rt.sequencer.tracks.iter().all(|t| t.active_pattern == 4));

    // ...and when stopped switches right away
    rt.sequencer.playing = false;
    rt.sequencer.pending_global_pattern = None;
    tap_with(&mut rt, ButtonId::Shift, step(5));
    assert!(rt.sequencer.tracks.iter().all(|t| t.active_pattern == 5));

    // SHIFT + steps 7-16 are not patterns: they fall through to muting
    tap_with(&mut rt, ButtonId::Shift, step(9));
    assert!(rt.sequencer.tracks[9].muted);
}

#[test]
fn mixer_screen_steps_mute_and_hyper_steps_solo() {
    let mut rt = rt();
    rt.screen = Screen::Mixer;
    tap(&mut rt, step(2));
    assert!(rt.sequencer.tracks[2].muted);
    tap_with(&mut rt, ButtonId::Hyper, step(7));
    assert!(rt.sequencer.tracks[7].soloed);
    assert!(!rt.sequencer.is_track_audible(2));
    assert!(!rt.sequencer.is_track_audible(0));
    assert!(rt.sequencer.is_track_audible(7));
}

#[test]
fn play_starts_from_the_top_and_stop_releases_notes() {
    let mut rt = rt();
    let ti = synth_track(&rt);
    rt.sequencer.step_index = 9;
    tap(&mut rt, ButtonId::Play);
    assert!(rt.sequencer.playing);
    assert_eq!(rt.sequencer.step_index, 0);

    // A sustaining note is released on stop
    let ch = rt.sequencer.tracks[ti].midi_channel & 0x0F;
    rt.sequencer.tracks[ti].active_note = Some((61, 100_000));
    let m = mark(&rt);
    tap(&mut rt, ButtonId::Play);
    assert!(!rt.sequencer.playing);
    let sent = midi_since(&rt, m);
    assert!(
        sent.iter().any(|b| b[..] == [0x80 | ch, 61, 0]),
        "note-off for the sustaining note, got {sent:?}"
    );
    assert!(rt.sequencer.tracks[ti].active_note.is_none());
}

#[test]
fn rec_cycles_record_modes_and_hyper_rec_samples_the_input() {
    let mut rt = rt();
    rt.record_mode = RecordMode::Off;
    for expect in [RecordMode::Live, RecordMode::Step, RecordMode::Off] {
        tap(&mut rt, ButtonId::Rec);
        assert_eq!(rt.record_mode, expect);
    }

    rt.active_track = 4;
    tap_with(&mut rt, ButtonId::Hyper, ButtonId::Rec);
    assert!(rt.input_recording);
    assert_eq!(
        rt.record_mode,
        RecordMode::Off,
        "HYPER+REC leaves the record mode alone"
    );
    assert_eq!(rt.input_record_track, 4);
    // Half a second of input, then stop: the take waits for the I/O side
    let mut l = vec![0.25f32; 24_000];
    let mut r = vec![-0.25f32; 24_000];
    rt.process_audio(&mut l, &mut r, 48_000.0, &[], None, true);
    tap_with(&mut rt, ButtonId::Hyper, ButtonId::Rec);
    assert!(!rt.input_recording);
    let take = rt.pending_recording.as_ref().expect("a recording");
    assert!(
        take.samples.len() >= 20_000,
        "{} samples",
        take.samples.len()
    );
    assert_eq!(take.track, 4);
    assert!(rt.take_pending_recording().is_some());

    // Stopping right away is too short to keep
    tap_with(&mut rt, ButtonId::Hyper, ButtonId::Rec);
    tap_with(&mut rt, ButtonId::Hyper, ButtonId::Rec);
    assert_eq!(toast(&rt), "REC TOO SHORT");
    assert!(rt.take_pending_recording().is_none());
}

#[test]
fn dpad_walks_tracks_and_wraps_into_the_global_pages() {
    let mut rt = rt();
    assert_eq!((rt.screen, rt.active_track), (Screen::Sound, 0));
    rt.param_page = 1;
    tap(&mut rt, ButtonId::Right);
    assert_eq!(rt.active_track, 1);
    assert_eq!(rt.param_page, 0, "a new track starts on its first page");

    // Left of track 1 is the master page, right of track 16 is the delay page
    rt.active_track = 0;
    tap(&mut rt, ButtonId::Left);
    assert_eq!(rt.screen, Screen::Master);
    rt.screen = Screen::Sound;
    rt.active_track = 15;
    tap(&mut rt, ButtonId::Right);
    assert_eq!(rt.screen, Screen::Fx1);

    // The global ring: Fx1 -> Fx2 -> Master -> track 1, and back
    tap(&mut rt, ButtonId::Right);
    assert_eq!(rt.screen, Screen::Fx2);
    tap(&mut rt, ButtonId::Right);
    assert_eq!(rt.screen, Screen::Master);
    tap(&mut rt, ButtonId::Right);
    assert_eq!((rt.screen, rt.active_track), (Screen::Sound, 0));
    rt.screen = Screen::Master;
    tap(&mut rt, ButtonId::Left);
    assert_eq!(rt.screen, Screen::Fx2);
    tap(&mut rt, ButtonId::Left);
    assert_eq!(rt.screen, Screen::Fx1);
    tap(&mut rt, ButtonId::Left);
    assert_eq!((rt.screen, rt.active_track), (Screen::Sound, 15));

    // Track mixer and track params also walk tracks
    for s in [Screen::TrackMixer, Screen::TrackParams] {
        rt.screen = s;
        rt.active_track = 5;
        tap(&mut rt, ButtonId::Right);
        assert_eq!((rt.screen, rt.active_track), (s, 6));
    }
}

#[test]
fn dpad_pages_wrap_on_every_paged_screen() {
    let mut rt = rt();

    // Sound: Up/Down through the machine's parameter pages
    let pages = rt.active_track_param_count().max(1).div_ceil(4);
    assert!(pages >= 2, "track 1 has several parameter pages");
    tap(&mut rt, ButtonId::Down);
    assert_eq!(rt.param_page, 1);
    rt.param_page = 0;
    tap(&mut rt, ButtonId::Up);
    assert_eq!(rt.param_page, pages - 1);

    type Page = fn(&Tbd16Runtime) -> usize;
    let cases: [(Screen, Page, usize); 4] = [
        (Screen::TrackParams, |r| r.track_params_page, 2),
        (Screen::Fx1, |r| r.fx1_page, 3),
        (Screen::Fx2, |r| r.fx2_page, 2),
        (Screen::Master, |r| r.master_page, 2),
    ];
    for (screen, page, n) in cases {
        rt.screen = screen;
        for i in 1..=n {
            tap(&mut rt, ButtonId::Down);
            assert_eq!(page(&rt), i % n, "{screen:?} down {i}");
        }
        tap(&mut rt, ButtonId::Up);
        assert_eq!(page(&rt), n - 1, "{screen:?} up wraps");
        tap(&mut rt, ButtonId::Down);
    }

    // Mixer: Up/Down pick the row (5), Left/Right the group of 4 tracks, then the next page
    rt.screen = Screen::Mixer;
    tap(&mut rt, ButtonId::Up);
    assert_eq!(rt.mixer_param_row, 4);
    tap(&mut rt, ButtonId::Down);
    assert_eq!(rt.mixer_param_row, 0);
    for g in 1..4 {
        tap(&mut rt, ButtonId::Right);
        assert_eq!(rt.mixer_group_page, g);
    }
    tap(&mut rt, ButtonId::Right);
    assert_eq!((rt.screen, rt.mixer_group_page), (Screen::Tempo, 0));
    tap(&mut rt, ButtonId::Right);
    assert_eq!(rt.screen, Screen::GlobalSound);
    tap(&mut rt, ButtonId::Right);
    assert_eq!(rt.screen, Screen::Mixer);
    tap(&mut rt, ButtonId::Left);
    assert_eq!(rt.screen, Screen::GlobalSound);
    tap(&mut rt, ButtonId::Left);
    assert_eq!(rt.screen, Screen::Tempo);
    tap(&mut rt, ButtonId::Left);
    assert_eq!(rt.screen, Screen::Mixer);
    rt.mixer_group_page = 2;
    tap(&mut rt, ButtonId::Left);
    assert_eq!((rt.screen, rt.mixer_group_page), (Screen::Mixer, 1));
}

#[test]
fn shift_and_hyper_arrows_mute_solo_and_page_steps() {
    let mut rt = rt();
    rt.active_track = 3;
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Down);
    assert!(rt.sequencer.tracks[3].muted);
    assert_eq!(toast(&rt), "T4 MUTED");
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Down);
    assert!(!rt.sequencer.tracks[3].muted);
    assert_eq!(toast(&rt), "T4 ACTIVE");

    tap_with(&mut rt, ButtonId::Hyper, ButtonId::Up);
    assert!(rt.sequencer.tracks[3].soloed);
    tap_with(&mut rt, ButtonId::Hyper, ButtonId::Up);
    assert!(!rt.sequencer.tracks[3].soloed);

    // SHIFT + Left/Right page the 64 steps in banks of 16
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Right);
    assert_eq!(rt.step_page, 1);
    assert_eq!(toast(&rt), "STEPS 17-32");
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Left);
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Left);
    assert_eq!(rt.step_page, 3);
    assert_eq!(toast(&rt), "STEPS 49-64");
}

#[test]
fn step_record_toggles_steps_on_the_visible_page() {
    let mut rt = rt();
    rt.sequencer.clear_all_patterns();
    assert_eq!(
        rt.record_mode,
        RecordMode::Step,
        "step entry is the default"
    );
    let tr = &rt.sequencer.tracks[0];
    let (ch, drum_note) = (tr.midi_channel & 0x0F, tr.drum_note);

    let m = mark(&rt);
    tap(&mut rt, step(2));
    assert!(rt.sequencer.tracks[0].patterns[0].steps[2].active);
    assert_eq!(note_ons(&midi_since(&rt, m)), vec![(ch, drum_note)]);

    // Removing a step makes no sound
    let m = mark(&rt);
    tap(&mut rt, step(2));
    assert!(!rt.sequencer.tracks[0].patterns[0].steps[2].active);
    assert!(note_ons(&midi_since(&rt, m)).is_empty());

    // On step page 3 the same button is step 35, in the track's active pattern
    rt.step_page = 2;
    rt.sequencer.tracks[0].active_pattern = 4;
    tap(&mut rt, step(2));
    assert!(rt.sequencer.tracks[0].patterns[4].steps[34].active);
    assert!(!rt.sequencer.tracks[0].patterns[0].steps[34].active);
}

#[test]
fn shift_step_opens_the_step_editor_until_the_step_is_released() {
    for page in 0..4 {
        let mut rt = rt();
        rt.step_page = page;
        let idx = page * 16 + 6;
        rt.press_button(ButtonId::Shift);
        rt.press_button(step(6));
        assert_eq!(rt.overlay, Overlay::StepEditor(idx), "page {page}");
        assert!(
            !rt.sequencer.tracks[0].patterns[0].steps[idx].active,
            "opening the editor does not toggle the step"
        );
        rt.release_button(ButtonId::Shift);

        // Arrows flip between the two editor pages
        tap(&mut rt, ButtonId::Right);
        assert_eq!(rt.step_editor_page, 1);
        tap(&mut rt, ButtonId::Up);
        assert_eq!(rt.step_editor_page, 0);
        assert_eq!(rt.overlay, Overlay::StepEditor(idx));

        rt.release_button(step(6));
        assert_eq!(
            rt.overlay,
            Overlay::None,
            "page {page}: release closes the editor"
        );
    }
}

#[test]
fn live_drum_pads_play_select_and_record() {
    let mut rt = rt();
    rt.record_mode = RecordMode::Live;
    rt.sequencer.clear_all_patterns();
    assert!(rt.sequencer.tracks[0].is_drum);

    // Steps 1-8 pick and play drum tracks 1-8
    let m = mark(&rt);
    tap(&mut rt, step(3));
    assert_eq!(rt.active_track, 3);
    let t3 = &rt.sequencer.tracks[3];
    assert_eq!(
        note_ons(&midi_since(&rt, m)),
        vec![(t3.midi_channel & 0x0F, t3.drum_note)]
    );

    // Steps 9-16 play them too, and record into the playing pattern
    rt.sequencer.playing = true;
    rt.sequencer.tracks[5].current_step = 7;
    let m = mark(&rt);
    tap(&mut rt, step(13));
    assert_eq!(rt.active_track, 5);
    assert_eq!(note_ons(&midi_since(&rt, m)).len(), 1);
    assert!(rt.sequencer.tracks[5].patterns[0].steps[7].active);

    // Not recording when Live mode is on but the transport is stopped
    rt.sequencer.playing = false;
    rt.sequencer.tracks[6].current_step = 2;
    tap(&mut rt, step(14));
    assert!(!rt.sequencer.tracks[6].patterns[0].steps[2].active);
}

#[test]
fn live_synth_keyboard_plays_notes_and_shifts_octaves() {
    let mut rt = rt();
    rt.record_mode = RecordMode::Off;
    let ti = synth_track(&rt);
    rt.active_track = ti;
    let ch = rt.sequencer.tracks[ti].midi_channel & 0x0F;

    let m = mark(&rt);
    rt.press_button(step(9));
    let on = note_ons(&midi_since(&rt, m));
    assert_eq!(on.len(), 1);
    let (_, note) = on[0];
    assert_eq!(Some(note), step_to_chromatic_note(9, 0));
    rt.release_button(step(9));
    assert!(
        midi_since(&rt, m)
            .iter()
            .any(|b| b[..] == [0x80 | ch, note, 0]),
        "release sends the note-off"
    );

    // Steps 1 and 8 move the octave, within -2..=+2, and transpose what plays
    for _ in 0..5 {
        tap(&mut rt, step(7));
    }
    assert_eq!(rt.synth_octave, 2);
    assert_eq!(toast(&rt), "OCTAVE 2");
    for _ in 0..6 {
        tap(&mut rt, step(0));
    }
    assert_eq!(rt.synth_octave, -2);
    let m = mark(&rt);
    tap(&mut rt, step(9));
    assert_eq!(note_ons(&midi_since(&rt, m))[0].1, note - 24);

    // In arp mode held keys feed the arpeggiator and leave it on release
    rt.synth_octave = 0;
    rt.sequencer.tracks[ti].mode = crate::sequencer::TrackPlayMode::Arp;
    rt.press_button(step(9));
    rt.press_button(step(11));
    assert_eq!(rt.sequencer.tracks[ti].held_arp_notes.len(), 2);
    rt.release_button(step(9));
    rt.release_button(step(11));
    assert!(rt.sequencer.tracks[ti].held_arp_notes.is_empty());

    // Live record while playing writes note and velocity into the current step
    rt.sequencer.tracks[ti].mode = crate::sequencer::TrackPlayMode::Normal;
    rt.record_mode = RecordMode::Live;
    rt.sequencer.playing = true;
    rt.sequencer.tracks[ti].current_step = 4;
    tap(&mut rt, step(10));
    let st = &rt.sequencer.tracks[ti].patterns[0].steps[4];
    assert!(st.active);
    assert_eq!(Some(st.note), step_to_chromatic_note(10, 0));
    assert_eq!(st.velocity, 112);
}

#[test]
fn back_closes_overlays_first_then_returns_to_the_main_screen() {
    let mut rt = rt();
    rt.screen = Screen::Mixer;
    rt.overlay = Overlay::TrackSelect;
    rt.escape_back();
    assert_eq!((rt.screen, rt.overlay), (Screen::Mixer, Overlay::None));
    rt.escape_back();
    assert_eq!(rt.screen, Screen::Sound);

    // Arrows also dismiss the parameter and MIDI-map editors
    for ov in [
        Overlay::ParamEditor {
            param_idx: 0,
            col: 0,
        },
        Overlay::MidiCcMap {
            param_idx: 0,
            col: 0,
        },
    ] {
        rt.overlay = ov;
        tap(&mut rt, ButtonId::Down);
        assert_eq!(rt.overlay, Overlay::None);
        assert_eq!(rt.param_page, 0, "the arrow only closed the overlay");
    }
}

#[test]
fn project_menu_navigates_and_every_item_does_its_job() {
    let mut rt = rt();
    tap(&mut rt, ButtonId::Func1);
    let n = PROJECT_MENU_ITEMS.len();
    tap(&mut rt, ButtonId::Up);
    assert_eq!(rt.project_cursor, n - 1);
    tap(&mut rt, ButtonId::Down);
    assert_eq!(rt.project_cursor, 0);
    rt.turn_encoder(EncoderId::Knob1, -1);
    assert_eq!(rt.project_cursor, n - 1);

    let open = |rt: &mut Tbd16Runtime, item: usize, how: usize| -> UiAction {
        rt.screen = Screen::ProjectMenu;
        rt.overlay = Overlay::None;
        rt.project_cursor = item;
        match how {
            0 => tap(rt, ButtonId::Func5),
            1 => tap(rt, ButtonId::Func6),
            _ => rt.click_encoder(EncoderId::Knob1),
        }
    };

    for how in 0..3 {
        assert_eq!(open(&mut rt, 0, how), UiAction::None);
        assert_eq!(rt.screen, Screen::SoundPresetBrowser);
        open(&mut rt, 1, how);
        assert_eq!(rt.screen, Screen::TrackKitBrowser);
        open(&mut rt, 2, how);
        assert_eq!(rt.screen, Screen::SdSampleBrowser);
        open(&mut rt, 3, how);
        assert_eq!(rt.screen, Screen::CtagPluginBrowser);
        assert_eq!(open(&mut rt, 8, how), UiAction::OpenWavSampleFilePicker);
        assert_eq!(open(&mut rt, 9, how), UiAction::OpenFirmwareFilePicker);
        assert_eq!(open(&mut rt, 10, how), UiAction::OpenSampleRomFilePicker);
        assert_eq!(open(&mut rt, 12, how), UiAction::OpenPresetFilePicker);
        open(&mut rt, 13, how);
        assert_eq!(rt.screen, Screen::FirmwareInfo);
    }

    // Sample input starts and stops a recording
    open(&mut rt, 4, 0);
    assert!(rt.input_recording);
    assert_eq!(rt.screen, Screen::Sound);
    open(&mut rt, 4, 0);
    assert!(!rt.input_recording);

    // Saves are queued for the I/O thread
    rt.take_io_requests();
    open(&mut rt, 5, 0);
    open(&mut rt, 6, 0);
    let reqs = rt.take_io_requests();
    assert!(matches!(
        reqs[..],
        [IoRequest::SaveTrackPreset, IoRequest::SaveTrackKit]
    ));

    // MIDI out toggle
    let before = rt.sequencer.midi_out_all_tracks;
    open(&mut rt, 7, 0);
    assert_eq!(rt.sequencer.midi_out_all_tracks, !before);
    open(&mut rt, 7, 0);
    assert_eq!(rt.sequencer.midi_out_all_tracks, before);

    // Demo grooves fill the patterns, clear empties them
    rt.sequencer.clear_all_patterns();
    open(&mut rt, 14, 0);
    let any_active = |rt: &Tbd16Runtime| {
        rt.sequencer
            .tracks
            .iter()
            .any(|t| t.patterns.iter().any(|p| p.steps.iter().any(|s| s.active)))
    };
    assert!(any_active(&rt));
    assert_eq!(toast(&rt), "6 GROOVES IN P1-P6");
    open(&mut rt, 15, 0);
    assert!(!any_active(&rt));
    assert_eq!(rt.screen, Screen::Sound);

    // Firmware info: any arrow or push goes back to the menu
    rt.screen = Screen::FirmwareInfo;
    tap(&mut rt, ButtonId::Left);
    assert_eq!(rt.screen, Screen::ProjectMenu);
    rt.screen = Screen::FirmwareInfo;
    rt.click_encoder(EncoderId::Knob3);
    assert_eq!(rt.screen, Screen::ProjectMenu);
}

#[test]
fn project_menu_switches_sample_kits_and_resets_to_the_groovebox() {
    let _rom = crate::test_util::lock_sample_rom();
    let mut rt = rt();
    if rt.engine.sample_rom_path().is_none() {
        eprintln!("no sample ROM: skipping kit switch");
    } else {
        rt.firmware.sample_rom_name = "Kit: Default".into();
        rt.screen = Screen::ProjectMenu;
        rt.project_cursor = 11;
        tap(&mut rt, ButtonId::Func5);
        assert_eq!(rt.firmware.sample_rom_name, "Kit: A4 Dub");
        rt.screen = Screen::ProjectMenu;
        tap(&mut rt, ButtonId::Func5);
        assert_eq!(rt.firmware.sample_rom_name, "Kit: Default");
    }

    let other = rt
        .ctag_plugins
        .iter()
        .find(|p| p.as_str() != "GrooveBoxRack")
        .cloned()
        .expect("a CTAG plugin");
    rt.switch_ctag_plugin(&other).unwrap();
    assert!(!rt.engine.is_groovebox());
    rt.screen = Screen::ProjectMenu;
    rt.project_cursor = 16;
    tap(&mut rt, ButtonId::Func5);
    assert!(rt.engine.is_groovebox());
    assert_eq!(rt.screen, Screen::Sound);
}

#[test]
fn ctag_plugin_mode_keeps_the_panel_on_the_plugin_page() {
    let mut rt = rt();
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Func1);
    assert_eq!(rt.screen, Screen::CtagPluginBrowser);
    let n = rt.ctag_plugins.len();
    assert!(n > 10, "the CTAG plugins are listed");
    tap(&mut rt, ButtonId::Up);
    assert_eq!(rt.ctag_plugin_cursor, n - 1);
    rt.turn_encoder(EncoderId::Knob1, 1);
    assert_eq!(rt.ctag_plugin_cursor, 0);

    let target = rt
        .ctag_plugins
        .iter()
        .position(|p| p != "GrooveBoxRack")
        .unwrap();
    rt.ctag_plugin_cursor = target;
    tap(&mut rt, ButtonId::Func5);
    assert!(!rt.engine.is_groovebox());
    assert_eq!(rt.screen, Screen::CtagPluginControl);
    assert_eq!(rt.firmware.active_plugin_id, rt.ctag_plugins[target]);
    assert!(!rt.ctag_active_params.is_empty());

    // Every "go home" path lands on the plugin page instead of the groovebox's Sound page
    tap(&mut rt, ButtonId::Func1);
    assert_eq!(rt.screen, Screen::ProjectMenu);
    tap(&mut rt, ButtonId::Func1);
    assert_eq!(rt.screen, Screen::CtagPluginControl);
    tap(&mut rt, ButtonId::Func2);
    tap(&mut rt, ButtonId::Func2);
    assert_eq!(rt.screen, Screen::CtagPluginControl);
    rt.screen = Screen::Mixer;
    rt.escape_back();
    assert_eq!(rt.screen, Screen::CtagPluginControl);
    rt.screen = Screen::Mixer;
    tap(&mut rt, ButtonId::Func3);
    assert_eq!(rt.screen, Screen::CtagPluginControl);

    // Up/Down page through the plugin's parameters
    let pages = rt.ctag_active_params.len().max(1).div_ceil(4);
    tap(&mut rt, ButtonId::Up);
    assert_eq!(rt.ctag_param_page, pages - 1);
    tap(&mut rt, ButtonId::Down);
    assert_eq!(rt.ctag_param_page, 0);

    // Track select from the plugin page does not jump to the groovebox Sound page
    tap(&mut rt, ButtonId::Func6);
    tap(&mut rt, step(2));
    assert_eq!(rt.screen, Screen::CtagPluginControl);
}

#[test]
fn ctag_plugin_patches_cycle_from_the_sd_card() {
    let mut rt = rt();
    let Some((pid, count)) = rt
        .sd_library
        .plugin_patches
        .iter()
        .find(|(id, p)| p.len() >= 2 && rt.ctag_plugins.contains(id))
        .map(|(id, p)| (id.clone(), p.len()))
    else {
        eprintln!("no SD-card plugin patches: skipping");
        return;
    };
    rt.switch_ctag_plugin(&pid).unwrap();
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Func3);
    assert_eq!(rt.ctag_patch_idx, 1);
    assert!(
        toast(&rt).starts_with(&format!("P2/{count}:")),
        "{}",
        toast(&rt)
    );
    tap(&mut rt, ButtonId::Left);
    assert_eq!(rt.ctag_patch_idx, 0);
    tap(&mut rt, ButtonId::Left);
    assert_eq!(rt.ctag_patch_idx, count - 1);

    // The patch's values reach the engine
    let patch = rt.sd_library.plugin_patches[&pid][count - 1].clone();
    if let Some((id, v)) = patch.params.first() {
        let spec = rt
            .engine
            .get_param_specs()
            .into_iter()
            .find(|s| &s.id == id);
        if let Some(spec) = spec {
            assert_eq!(spec.current, *v, "{id}");
        }
    }

    // A plugin without SD patches says so
    let bare = rt
        .ctag_plugins
        .iter()
        .find(|p| p.as_str() != "GrooveBoxRack" && !rt.sd_library.plugin_patches.contains_key(*p))
        .cloned();
    if let Some(bare) = bare {
        rt.switch_ctag_plugin(&bare).unwrap();
        tap(&mut rt, ButtonId::Right);
        assert_eq!(toast(&rt), "NO SD PATCHES");
    }
}

#[test]
fn sound_preset_browser_previews_applies_and_switches_tracks() {
    let mut rt = rt();
    let machines = rt.sequencer.tracks[0].available_machines.clone();
    let presets: Vec<_> = rt
        .sd_library
        .presets_for_machines(&machines)
        .into_iter()
        .cloned()
        .collect();
    assert!(presets.len() >= 2, "factory presets for track 1");
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Func3);
    assert_eq!(rt.screen, Screen::SoundPresetBrowser);

    // Moving the cursor loads and auditions the preset
    let ch = rt.sequencer.tracks[0].midi_channel & 0x0F;
    let m = mark(&rt);
    tap(&mut rt, ButtonId::Down);
    assert_eq!(rt.sound_preset_cursor, 1);
    let p = &presets[1];
    assert_eq!(rt.sequencer.tracks[0].active_machine_id(), p.machine_id);
    assert_eq!(toast(&rt), p.name.to_uppercase());
    assert!(note_ons(&midi_since(&rt, m)).iter().any(|&(c, _)| c == ch));
    tap(&mut rt, ButtonId::Up);
    tap(&mut rt, ButtonId::Up);
    assert_eq!(rt.sound_preset_cursor, presets.len() - 1);

    // Left/Right change track within 1-15 (track 16 is the audio input)
    rt.sound_preset_cursor = 3;
    tap(&mut rt, ButtonId::Left);
    assert_eq!(rt.active_track, 14);
    assert_eq!(rt.sound_preset_cursor, 0);
    tap(&mut rt, ButtonId::Right);
    assert_eq!(rt.active_track, 0);

    // FUNC5 confirms and goes back to Sound
    tap(&mut rt, ButtonId::Func5);
    assert_eq!(rt.screen, Screen::Sound);
}

#[test]
fn kit_browser_loads_a_kit_onto_every_track() {
    let _rom = crate::test_util::lock_sample_rom();
    let mut rt = rt();
    let kits = rt.sd_library.track_kits.clone();
    assert!(!kits.is_empty(), "factory kits");
    tap_with(&mut rt, ButtonId::Shift, ButtonId::Func4);
    tap(&mut rt, ButtonId::Up);
    assert_eq!(rt.track_kit_cursor, kits.len() - 1);
    tap(&mut rt, ButtonId::Down);
    assert_eq!(rt.track_kit_cursor, 0);
    rt.turn_encoder(EncoderId::Knob1, 1);
    let cursor = rt.track_kit_cursor;
    let kit = &kits[cursor];

    tap(&mut rt, ButtonId::Func5);
    assert_eq!(rt.screen, Screen::Sound);
    assert_eq!(rt.active_kit_name, kit.name);
    assert_eq!(toast(&rt), format!("KIT: {}", kit.name.to_uppercase()));
    for spec in kit.tracks.iter().filter(|s| s.index < 15) {
        let want = rt
            .sd_library
            .preset_by_id(&spec.preset_id)
            .map(|p| p.machine_id.clone())
            .or_else(|| spec.machine_id.clone());
        if let Some(want) = want {
            let tr = &rt.sequencer.tracks[spec.index];
            if tr.available_machines.contains(&want) {
                assert_eq!(tr.active_machine_id(), want, "track {}", spec.index + 1);
            }
        }
    }
    // Kits can switch the process-wide sample kit: leave the default in place
    let _ = rt.engine.set_active_sample_kit(0);
}

#[test]
fn sd_sample_browser_steps_jumps_and_requests_the_load() {
    let mut rt = rt();
    let n = rt.sd_library.samples.len();
    assert!(n > 24, "factory samples");
    rt.screen = Screen::SdSampleBrowser;
    tap(&mut rt, ButtonId::Down);
    assert_eq!(rt.sd_sample_cursor, 1);
    tap(&mut rt, ButtonId::Right);
    assert_eq!(rt.sd_sample_cursor, 13);
    tap(&mut rt, ButtonId::Left);
    tap(&mut rt, ButtonId::Left);
    assert_eq!(rt.sd_sample_cursor, n - 11);
    rt.sd_sample_cursor = 0;
    rt.turn_encoder(EncoderId::Knob1, 1);
    assert_eq!(rt.sd_sample_cursor, 1);
    rt.turn_encoder(EncoderId::Knob3, 1);
    assert_eq!(rt.sd_sample_cursor, 9);

    rt.take_io_requests();
    let path = rt.sd_library.samples[9].path.clone();
    tap(&mut rt, ButtonId::Func5);
    assert_eq!(rt.screen, Screen::Sound);
    assert_eq!(toast(&rt), "LOADING SAMPLE...");
    let reqs = rt.take_io_requests();
    assert!(matches!(&reqs[..], [IoRequest::Load(p)] if *p == path));

    // An encoder push loads too but stays in the browser to try the next one
    rt.screen = Screen::SdSampleBrowser;
    rt.click_encoder(EncoderId::Knob1);
    assert_eq!(rt.screen, Screen::SdSampleBrowser);
    assert_eq!(rt.take_io_requests().len(), 1);
}
