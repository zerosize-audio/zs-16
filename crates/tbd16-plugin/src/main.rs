use std::path::PathBuf;

use tbd16_core::{ButtonId, Screen, Tbd16Runtime};
use tbd16_plugin::Tbd16Plugin;
use tbd16_ui::render_panel_png;

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if let Some(pos) = args.iter().position(|a| a == "--screenshot") {
        let out_path = args
            .get(pos + 1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("tbd16_screenshot.png"));
        let mut rt = Tbd16Runtime::new().expect("init runtime");

        let arg_after = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
        };
        if args.iter().any(|a| a == "--demo") {
            demo_scene(
                &mut rt,
                arg_after("--track").and_then(|t| t.parse::<usize>().ok()),
            );
        }
        if args.iter().any(|a| a == "--playing") {
            rt.press_button(ButtonId::Play);
            let mut l = vec![0.0f32; 512];
            let mut r = vec![0.0f32; 512];
            rt.process_audio(&mut l, &mut r, 44_100.0, &[], None, false);
        }
        if let Some(sp) = args.iter().position(|a| a == "--screen") {
            if let Some(name) = args.get(sp + 1) {
                rt.screen = match name.as_str() {
                    "splash" => Screen::BootSplash,
                    "project" => Screen::ProjectMenu,
                    "plugins" => Screen::CtagPluginBrowser,
                    "global" => Screen::GlobalSound,
                    "firmware" => Screen::FirmwareInfo,
                    "mixer" => Screen::Mixer,
                    "tempo" => Screen::Tempo,
                    "fx1" => Screen::Fx1,
                    "fx2" => Screen::Fx2,
                    "master" => Screen::Master,
                    "patterns" => Screen::PatternSelect,
                    "trackmix" => Screen::TrackMixer,
                    _ => Screen::Sound,
                };
            }
        }

        let size = arg_after("--size")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(1200)
            .clamp(256, 4096);
        render_panel_png(&mut rt, &out_path, size).expect("render screenshot");
        println!("Rendered ZS-16 panel to {}", out_path.display());
        return;
    }

    nih_plug::nih_export_standalone::<Tbd16Plugin>();
}

/// A busy panel for screenshots: the demo grooves playing mid-bar on track `track` (1-based,
/// default 1), a few parameter locks and the knobs turned.
fn demo_scene(rt: &mut Tbd16Runtime, track: Option<usize>) {
    rt.sequencer.load_demo_pattern();
    let ti = track.unwrap_or(1).clamp(1, 15) - 1;
    rt.active_track = ti;
    let pat = rt.sequencer.tracks[ti].active_pattern_data_mut();
    let active: Vec<usize> = (0..pat.length.min(16))
        .filter(|&s| pat.steps[s].active)
        .collect();
    for &s in active.iter().skip(1).step_by(2) {
        pat.steps[s].plocks.insert(0, 96);
    }
    // Turn the four knobs of the first parameter page away from their defaults
    for (k, (frac, angle)) in [(0.62, -0.9), (0.35, 0.7), (0.8, 2.3), (0.48, -0.4)]
        .into_iter()
        .enumerate()
    {
        let max = rt
            .defs
            .machine_by_id(rt.sequencer.tracks[ti].active_machine_id())
            .and_then(|m| m.parameters.get(k))
            .map(|p| p.max_value());
        if let (Some(max), Some(v)) = (max, rt.sequencer.tracks[ti].param_values.get_mut(k)) {
            *v = (max as f32 * frac) as i32;
        }
        rt.encoder_angles[k] = angle;
    }
    rt.press_button(ButtonId::Play);
    rt.release_button(ButtonId::Play);
    // About half a bar at 120 BPM, so the playhead sits mid-pattern and tracks flash
    let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
    for _ in 0..42 {
        rt.process_audio(&mut l, &mut r, 44_100.0, &[], None, false);
    }
}
