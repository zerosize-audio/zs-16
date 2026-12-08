//! What the OLED and the LEDs show: screen titles, overlays, toasts and the step/status LED
//! colours for each state.

use super::test_rig::*;
use super::*;
use crate::font::CHAR_ADVANCE;
use crate::oled::{OledFramebuffer, OLED_H, OLED_W};

/// True if `text` appears on the OLED exactly as `draw_text` renders it (lit on dark, or dark on
/// lit when `inverted`), every pixel of its box matching.
fn shows(rt: &Tbd16Runtime, text: &str, inverted: bool) -> bool {
    let n = text.chars().count();
    let (w, h) = (n * CHAR_ADVANCE - 1, 7);
    let mut glyphs = OledFramebuffer::default();
    glyphs.draw_text(0, 0, text, true);
    let want = |x: usize, y: usize| glyphs.pixels[y * OLED_W + x] != inverted;
    (0..=OLED_H - h).any(|oy| {
        (0..=OLED_W - w).any(|ox| {
            (0..h).all(|y| (0..w).all(|x| rt.oled.pixels[(oy + y) * OLED_W + ox + x] == want(x, y)))
        })
    })
}

fn on_screen(rt: &mut Tbd16Runtime, screen: Screen) {
    rt.screen = screen;
    rt.overlay = Overlay::None;
    rt.refresh_oled_and_leds();
}

const MINT: [u8; 3] = [152, 248, 158];
const DIM: [u8; 3] = [98, 132, 104];
const PAST_END: [u8; 3] = [86, 94, 92];
const LOCKED: [u8; 3] = [245, 135, 235];
const GREY: [u8; 3] = [118, 124, 128];

#[test]
fn every_screen_and_overlay_draws_something() {
    let screens = [
        Screen::BootSplash,
        Screen::Sound,
        Screen::TrackMixer,
        Screen::TrackParams,
        Screen::GlobalSound,
        Screen::Mixer,
        Screen::Tempo,
        Screen::Fx1,
        Screen::Fx2,
        Screen::Master,
        Screen::PatternSelect,
        Screen::ProjectMenu,
        Screen::SoundPresetBrowser,
        Screen::TrackKitBrowser,
        Screen::SdSampleBrowser,
        Screen::CtagPluginBrowser,
        Screen::CtagPluginControl,
        Screen::FirmwareInfo,
    ];
    let overlays = [
        Overlay::None,
        Overlay::TrackSelect,
        Overlay::MixerSelect,
        Overlay::StepEditor(0),
        Overlay::ParamEditor {
            param_idx: 0,
            col: 0,
        },
        Overlay::MidiCcMap {
            param_idx: 0,
            col: 0,
        },
    ];
    let mut rt = rt();
    for screen in screens {
        for overlay in overlays {
            rt.screen = screen;
            rt.overlay = overlay;
            rt.refresh_oled_and_leds();
            let lit = rt.oled.pixels.iter().filter(|p| **p).count();
            assert!(lit > 40, "{screen:?} / {overlay:?}: only {lit} pixels lit");
        }
    }
}

#[test]
fn screens_show_their_titles() {
    let mut rt = rt();
    for (screen, title) in [
        (Screen::GlobalSound, "GLOBAL SOUND"),
        (Screen::Tempo, "TEMPO & CLOCK"),
        (Screen::ProjectMenu, "PROJECT / SD CARD"),
        (Screen::FirmwareInfo, "FIRMWARE INFO"),
    ] {
        on_screen(&mut rt, screen);
        assert!(shows(&rt, title, false), "{screen:?} has no '{title}'");
        for other in ["GLOBAL SOUND", "TEMPO & CLOCK", "FIRMWARE INFO"] {
            if other != title {
                assert!(!shows(&rt, other, false), "{screen:?} also shows '{other}'");
            }
        }
    }
    // The project menu lists its entries, the selected one inverted
    on_screen(&mut rt, Screen::ProjectMenu);
    assert!(shows(&rt, PROJECT_MENU_ITEMS[0], true));
    assert!(shows(&rt, PROJECT_MENU_ITEMS[1], false));
    tap(&mut rt, ButtonId::Down);
    assert!(shows(&rt, PROJECT_MENU_ITEMS[0], false));
    assert!(shows(&rt, PROJECT_MENU_ITEMS[1], true));
}

#[test]
fn overlays_and_master_mute_take_over_the_screen() {
    let mut rt = rt();
    on_screen(&mut rt, Screen::Sound);
    tap(&mut rt, ButtonId::Func6);
    assert_eq!(rt.overlay, Overlay::TrackSelect);
    assert!(shows(&rt, "SELECT TRACK 1-16", false));
    assert!(shows(&rt, "SHF:MUTE HYP:SOLO", false));

    rt.overlay = Overlay::MixerSelect;
    rt.refresh_oled_and_leds();
    assert!(shows(&rt, "QUICK JUMP", false));
    assert!(shows(&rt, "1:TRK 2:PAT 3:MIX", false));

    rt.overlay = Overlay::None;
    rt.global_fx.master_muted = true;
    for screen in [Screen::Sound, Screen::Mixer, Screen::ProjectMenu] {
        on_screen(&mut rt, screen);
        assert!(shows(&rt, "MASTER MUTED", false), "{screen:?}");
        assert!(shows(&rt, "CLICK K4 UNMUTE", false), "{screen:?}");
    }
    rt.global_fx.master_muted = false;
    on_screen(&mut rt, Screen::Sound);
    assert!(!shows(&rt, "MASTER MUTED", false));
}

#[test]
fn toasts_are_drawn_inverted_and_expire() {
    let mut rt = rt();
    on_screen(&mut rt, Screen::Sound);
    rt.show_toast("HELLO PANEL");
    rt.refresh_oled_and_leds();
    assert!(shows(&rt, "HELLO PANEL", true));
    assert!(!shows(&rt, "HELLO PANEL", false));

    // The toast goes after its 2.4 s are up
    for _ in 0..240 {
        let mut l = vec![0.0f32; 512];
        let mut r = vec![0.0f32; 512];
        rt.process_audio(&mut l, &mut r, 48_000.0, &[], None, false);
    }
    rt.refresh_oled_and_leds();
    // (the text is kept, with no time left, so the audio thread frees nothing)
    assert!(
        rt.toast.as_ref().is_none_or(|(_, rem)| *rem <= 0.0),
        "toast still up after 2.56 s"
    );
    assert!(!shows(&rt, "HELLO PANEL", true));
}

#[test]
fn firmware_info_lists_the_firmware() {
    let mut rt = rt();
    on_screen(&mut rt, Screen::FirmwareInfo);
    let name = format!("FW: {}", rt.firmware.name);
    let ver = format!("VER: {}", rt.firmware.version);
    assert!(shows(&rt, &name, false), "no '{name}'");
    assert!(shows(&rt, &ver, false), "no '{ver}'");
}

#[test]
fn function_and_status_leds_follow_the_screen_and_transport() {
    let mut rt = rt();
    on_screen(&mut rt, Screen::Sound);
    assert_eq!(rt.leds.func1_rgb, GREY);
    assert_eq!(rt.leds.func2_rgb, GREY);
    for screen in [
        Screen::ProjectMenu,
        Screen::CtagPluginBrowser,
        Screen::FirmwareInfo,
    ] {
        on_screen(&mut rt, screen);
        assert_ne!(rt.leds.func1_rgb, GREY, "{screen:?}");
        assert_eq!(rt.leds.func2_rgb, GREY, "{screen:?}");
    }
    for screen in [
        Screen::GlobalSound,
        Screen::Mixer,
        Screen::Tempo,
        Screen::Fx1,
        Screen::Fx2,
        Screen::Master,
    ] {
        on_screen(&mut rt, screen);
        assert_eq!(rt.leds.func1_rgb, GREY, "{screen:?}");
        assert_ne!(rt.leds.func2_rgb, GREY, "{screen:?}");
    }

    on_screen(&mut rt, Screen::Sound);
    rt.record_mode = RecordMode::Off;
    rt.refresh_oled_and_leds();
    let idle = rt.leds.rec_led_rgb;
    tap(&mut rt, ButtonId::Play);
    assert!(rt.sequencer.playing);
    let playing = rt.leds.rec_led_rgb;
    assert_ne!(playing, idle, "status LED does not show playback");
    rt.record_mode = RecordMode::Live;
    rt.refresh_oled_and_leds();
    let live = rt.leds.rec_led_rgb;
    assert!(
        live[0] > 200 && live[1] < 100,
        "live recording is not red: {live:?}"
    );
    rt.record_mode = RecordMode::Step;
    rt.refresh_oled_and_leds();
    assert_ne!(rt.leds.rec_led_rgb, live);
}

#[test]
fn step_leds_show_steps_locks_length_and_playhead() {
    let mut rt = rt();
    on_screen(&mut rt, Screen::Sound);
    let ti = rt.active_track;
    {
        let pat = rt.sequencer.tracks[ti].active_pattern_data_mut();
        for s in &mut pat.steps {
            s.active = false;
            s.plocks.clear();
        }
        pat.length = 12;
        pat.steps[0].active = true;
        pat.steps[4].active = true;
        pat.steps[4].plocks.insert(0, 10);
        pat.steps[5].plocks.insert(0, 10); // a lock on an inactive step does not show
    }
    rt.refresh_oled_and_leds();
    let leds = rt.leds.step_rgb;
    assert_eq!(leds[0], MINT);
    assert_eq!(leds[1], DIM);
    assert_eq!(leds[4], LOCKED);
    assert_eq!(leds[5], DIM);
    for (i, led) in leds.iter().enumerate().skip(12) {
        assert_eq!(*led, PAST_END, "step {} is past the pattern end", i + 1);
    }

    // The playhead is white on an active step, pale blue on an empty one
    rt.sequencer.playing = true;
    rt.sequencer.tracks[ti].current_step = 0;
    rt.refresh_oled_and_leds();
    assert_eq!(rt.leds.step_rgb[0], [255, 255, 255]);
    rt.sequencer.tracks[ti].current_step = 1;
    rt.refresh_oled_and_leds();
    assert_eq!(rt.leds.step_rgb[1], [170, 235, 255]);
    assert_eq!(rt.leds.step_rgb[0], MINT);

    // The LEDs show the visible step page
    rt.sequencer.playing = false;
    {
        let pat = rt.sequencer.tracks[ti].active_pattern_data_mut();
        pat.length = 32;
        pat.steps[17].active = true;
    }
    rt.step_page = 1;
    rt.refresh_oled_and_leds();
    assert_eq!(rt.leds.step_rgb[1], MINT);
    assert_eq!(rt.leds.step_rgb[0], DIM);
}

#[test]
fn step_leds_show_tracks_in_track_select_and_pattern_select() {
    let mut rt = rt();
    on_screen(&mut rt, Screen::Sound);
    rt.active_track = 2;
    rt.sequencer.tracks[5].muted = true;
    rt.overlay = Overlay::TrackSelect;
    rt.refresh_oled_and_leds();
    assert_eq!(rt.leds.step_rgb[2], [255, 255, 255]);
    assert_eq!(rt.leds.step_rgb[5], [235, 65, 65]);
    assert_eq!(rt.leds.step_rgb[0], [88, 134, 96]);
    rt.sequencer.tracks[0].trigger_flash = 1.0;
    rt.refresh_oled_and_leds();
    assert_eq!(rt.leds.step_rgb[0], [142, 250, 152]);

    rt.overlay = Overlay::None;
    on_screen(&mut rt, Screen::PatternSelect);
    assert_eq!(rt.leds.step_rgb[2], [255, 232, 130]);
    assert_eq!(rt.leds.step_rgb[5], [235, 68, 68]);
    assert_eq!(rt.leds.step_rgb[0], [130, 235, 145]);

    // Quick jump lights its six targets
    rt.overlay = Overlay::MixerSelect;
    rt.refresh_oled_and_leds();
    for (i, led) in rt.leds.step_rgb[..6].iter().enumerate() {
        assert_ne!(*led, [96, 118, 102], "target {}", i + 1);
    }
    assert_eq!(rt.leds.step_rgb[6], [96, 118, 102]);
}

#[test]
fn header_screen_names_do_not_run_into_the_play_mode() {
    let mut rt = rt();
    for (screen, label) in [
        (Screen::Sound, "SOUND"),
        (Screen::TrackMixer, "TR MIX"),
        (Screen::TrackParams, "TRACK"),
    ] {
        on_screen(&mut rt, screen);
        assert!(shows(&rt, label, false), "{screen:?}: no '{label}'");
        // The play mode is drawn at x = 40: the name must end at least one pixel before it
        assert!(
            label.len() * CHAR_ADVANCE <= 40,
            "{screen:?}: '{label}' is too long"
        );
        let mode = rt.sequencer.tracks[rt.active_track].mode.label();
        let short: String = mode.chars().take(4).collect();
        assert!(
            shows(&rt, &short, false),
            "{screen:?}: mode '{short}' is not clean"
        );
    }
}
