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
                    _ => Screen::Sound,
                };
            }
        }

        render_panel_png(&mut rt, &out_path, 1200).expect("render screenshot");
        println!("Rendered ZS-16 panel to {}", out_path.display());
        return;
    }

    nih_plug::nih_export_standalone::<Tbd16Plugin>();
}
