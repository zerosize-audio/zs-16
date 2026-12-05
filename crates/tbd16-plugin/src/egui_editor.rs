//! Cross-platform Windows & Linux fallback editor using nih_plug_egui to display the
//! exact same Rust `Tbd16HardwareController` pixel-accurate hardware surface.
//! (On macOS we use `macos_editor.rs` with CoreGraphics/CALayer so zero OpenGL is linked,
//! preventing macOS NSOpenGLContext corruption in OpenGL hosts like VCV Rack Pro.)

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nih_plug::prelude::*;
use nih_plug_egui::egui::{Color32, ColorImage, Pos2, Rect, Sense, TextureHandle, TextureOptions, Vec2};
use nih_plug_egui::{create_egui_editor, EguiState};
use parking_lot::Mutex;

use tbd16_core::{ButtonId, EncoderId, Screen, Tbd16Runtime, Tbd16Snapshot, UiAction};
use tbd16_ui::{Tbd16HardwareController, UiInputEvent, EDITOR_HEIGHT, EDITOR_WIDTH};

struct CrossPlatformState {
    controller: Tbd16HardwareController,
    tex: Option<TextureHandle>,
    last_saved_rev: u64,
    last_save_time: Instant,
    pending_dialog: Option<UiAction>,
    kb_shift_down: bool,
    kb_alt_down: bool,
}

pub fn create_cross_platform_editor(
    runtime: Arc<Mutex<Tbd16Runtime>>,
    saved_state: Arc<Mutex<String>>,
) -> Option<Box<dyn Editor>> {
    let egui_state = EguiState::from_size(EDITOR_WIDTH, EDITOR_HEIGHT);
    let state = CrossPlatformState {
        controller: Tbd16HardwareController::new(),
        tex: None,
        last_saved_rev: 0,
        last_save_time: Instant::now(),
        pending_dialog: None,
        kb_shift_down: false,
        kb_alt_down: false,
    };

    create_egui_editor(
        egui_state,
        state,
        |_, _| {},
        move |ctx, _setter, st| {
            ctx.request_repaint_after(Duration::from_millis(33));

            let mut events = Vec::new();
            if let Some(action) = st.pending_dialog.take() {
                if let Some(path) = Tbd16HardwareController::pick_file_for_action(action) {
                    events.push(UiInputEvent::LoadFile(path));
                }
            }

            let dropped: Vec<PathBuf> = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect()
            });
            for p in dropped {
                events.push(UiInputEvent::LoadFile(p));
            }

            // Sync Shift (SHIFT) and Alt (HYPER) hardware modifier buttons from keyboard
            let (shift_now, alt_now) = ctx.input(|i| (i.modifiers.shift, i.modifiers.alt));
            if shift_now != st.kb_shift_down {
                st.kb_shift_down = shift_now;
                st.controller.set_button_visual(ButtonId::Shift, shift_now);
                events.push(if shift_now {
                    UiInputEvent::ButtonPress(ButtonId::Shift)
                } else {
                    UiInputEvent::ButtonRelease(ButtonId::Shift)
                });
            }
            if alt_now != st.kb_alt_down {
                st.kb_alt_down = alt_now;
                st.controller.set_button_visual(ButtonId::Hyper, alt_now);
                events.push(if alt_now {
                    UiInputEvent::ButtonPress(ButtonId::Hyper)
                } else {
                    UiInputEvent::ButtonRelease(ButtonId::Hyper)
                });
            }

            if ctx.input(|i| i.key_pressed(nih_plug_egui::egui::Key::Escape)) {
                events.push(UiInputEvent::Escape);
            }

            // F3..F6 click rotary push-encoders Knob1..Knob4
            for (idx, k, eid) in [
                (0usize, nih_plug_egui::egui::Key::F3, EncoderId::Knob1),
                (1usize, nih_plug_egui::egui::Key::F4, EncoderId::Knob2),
                (2usize, nih_plug_egui::egui::Key::F5, EncoderId::Knob3),
                (3usize, nih_plug_egui::egui::Key::F6, EncoderId::Knob4),
            ] {
                if ctx.input(|i| i.key_pressed(k)) {
                    st.controller.set_encoder_visual(Some(idx));
                    events.push(UiInputEvent::EncoderClick(eid));
                }
                if ctx.input(|i| i.key_released(k)) {
                    st.controller.set_encoder_visual(None);
                }
            }

            // Full cross-platform keyboard mapping matching every TBD-16 hardware button
            use nih_plug_egui::egui::Key;
            for (k, b) in [
                (Key::Space, ButtonId::Play),
                (Key::R, ButtonId::Rec),
                (Key::ArrowUp, ButtonId::Up),
                (Key::ArrowDown, ButtonId::Down),
                (Key::ArrowLeft, ButtonId::Left),
                (Key::ArrowRight, ButtonId::Right),
                (Key::F1, ButtonId::Func1),
                (Key::OpenBracket, ButtonId::Func1),
                (Key::F2, ButtonId::Func2),
                (Key::CloseBracket, ButtonId::Func2),
                (Key::X, ButtonId::Func3),
                (Key::Y, ButtonId::Func4),
                (Key::A, ButtonId::Func5),
                (Key::Enter, ButtonId::Func5),
                (Key::B, ButtonId::Func6),
                (Key::Num1, ButtonId::Step(0)),
                (Key::Num2, ButtonId::Step(1)),
                (Key::Num3, ButtonId::Step(2)),
                (Key::Num4, ButtonId::Step(3)),
                (Key::Num5, ButtonId::Step(4)),
                (Key::Num6, ButtonId::Step(5)),
                (Key::Num7, ButtonId::Step(6)),
                (Key::Num8, ButtonId::Step(7)),
                (Key::S, ButtonId::Step(8)),
                (Key::D, ButtonId::Step(9)),
                (Key::F, ButtonId::Step(10)),
                (Key::G, ButtonId::Step(11)),
                (Key::H, ButtonId::Step(12)),
                (Key::J, ButtonId::Step(13)),
                (Key::K, ButtonId::Step(14)),
                (Key::L, ButtonId::Step(15)),
            ] {
                if ctx.input(|i| i.key_pressed(k)) {
                    st.controller.set_button_visual(b, true);
                    events.push(UiInputEvent::ButtonPress(b));
                }
                if ctx.input(|i| i.key_released(k)) {
                    st.controller.set_button_visual(b, false);
                    events.push(UiInputEvent::ButtonRelease(b));
                }
            }

            // Microsecond lock for snapshot + applying prior events
            let mut persist_snap: Option<Tbd16Snapshot> = None;
            let ui_snap = if let Some(mut rt) = runtime.try_lock() {
                for ev in events.drain(..) {
                    apply_one(&mut rt, ev, &mut st.pending_dialog);
                }
                let snap = rt.ui_snapshot();
                if snap.state_rev != st.last_saved_rev
                    && st.last_save_time.elapsed() >= Duration::from_millis(500)
                {
                    st.last_saved_rev = snap.state_rev;
                    st.last_save_time = Instant::now();
                    persist_snap = Some(rt.snapshot());
                }
                Some(snap)
            } else {
                None
            };

            if let Some(snap_to_save) = persist_snap {
                if let Ok(json) = serde_json::to_string(&snap_to_save) {
                    *saved_state.lock() = json;
                }
            }

            let size = st.controller.canvas_size() as usize;
            if let Some(premul) = st.controller.render_if_needed(ui_snap) {
                let mut unpremul = vec![0u8; premul.len()];
                for (src, dst) in premul.chunks_exact(4).zip(unpremul.chunks_exact_mut(4)) {
                    let a = src[3];
                    if a == 255 || a == 0 {
                        dst.copy_from_slice(src);
                    } else {
                        let af = a as f32 / 255.0;
                        dst[0] = ((src[0] as f32 / af).min(255.0)) as u8;
                        dst[1] = ((src[1] as f32 / af).min(255.0)) as u8;
                        dst[2] = ((src[2] as f32 / af).min(255.0)) as u8;
                        dst[3] = a;
                    }
                }
                let img = ColorImage::from_rgba_unmultiplied([size, size], &unpremul);
                match &mut st.tex {
                    Some(t) => t.set(img, TextureOptions::LINEAR),
                    None => st.tex = Some(ctx.load_texture("tbd16_panel", img, TextureOptions::LINEAR)),
                }
            }

            let mut pointer_events = Vec::new();
            nih_plug_egui::egui::CentralPanel::default()
                .frame(nih_plug_egui::egui::Frame::NONE.fill(Color32::from_rgb(24, 26, 29)))
                .show(ctx, |ui| {
                    let avail = ui.available_size();
                    let side = avail.x.min(avail.y).max(100.0);
                    let offset = Vec2::new((avail.x - side) * 0.5, (avail.y - side) * 0.5);
                    let (full_rect, _) = ui.allocate_exact_size(avail, Sense::hover());
                    let panel_rect = Rect::from_min_size(full_rect.min + offset, Vec2::splat(side));

                    let resp = ui.interact(panel_rect, ui.id().with("tbd16_xp"), Sense::click_and_drag());
                    let norm = |p: Pos2| ((p.x - panel_rect.min.x) / side, (p.y - panel_rect.min.y) / side);

                    if let Some(pos) = resp.hover_pos() {
                        let (nx, ny) = norm(pos);
                        st.controller.on_mouse_move(nx, ny);
                        let sy = ui.input(|i| i.smooth_scroll_delta.y);
                        if sy.abs() > 1.0 {
                            pointer_events.extend(st.controller.on_scroll(nx, ny, sy));
                        }
                    }
                    if ui.input(|i| i.pointer.primary_pressed()) {
                        if let Some(pos) = resp.interact_pointer_pos().or_else(|| resp.hover_pos()) {
                            if panel_rect.contains(pos) {
                                let (nx, ny) = norm(pos);
                                pointer_events.extend(st.controller.on_mouse_down(nx, ny, 1));
                            }
                        }
                    }
                    if resp.dragged() {
                        if let Some(pos) = resp.interact_pointer_pos() {
                            let (nx, ny) = norm(pos);
                            pointer_events.extend(st.controller.on_mouse_drag(nx, ny));
                        }
                    }
                    if ui.input(|i| i.pointer.primary_released()) {
                        pointer_events.extend(st.controller.on_mouse_up());
                    }

                    if let Some(tex) = &st.tex {
                        ui.painter().image(
                            tex.id(),
                            panel_rect,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                });

            if !pointer_events.is_empty() {
                if let Some(mut rt) = runtime.try_lock() {
                    for ev in pointer_events {
                        apply_one(&mut rt, ev, &mut st.pending_dialog);
                    }
                }
            }
        },
    )
}

fn apply_one(rt: &mut Tbd16Runtime, ev: UiInputEvent, pending_dialog: &mut Option<UiAction>) {
    match ev {
        UiInputEvent::ButtonPress(b) => {
            let a = rt.press_button(b);
            if a != UiAction::None {
                *pending_dialog = Some(a);
            }
        }
        UiInputEvent::ButtonRelease(b) => rt.release_button(b),
        UiInputEvent::EncoderTurn(e, d) => rt.turn_encoder(e, d),
        UiInputEvent::EncoderClick(e) => {
            let a = rt.click_encoder(e);
            if a != UiAction::None {
                *pending_dialog = Some(a);
            }
        }
        UiInputEvent::EncoderLongPress(e) => rt.long_press_encoder(e),
        UiInputEvent::Escape => rt.escape_back(),
        UiInputEvent::LoadFile(path) => {
            if let Err(err) = rt.load_firmware_file(&path) {
                let short: String = err.chars().take(15).collect();
                rt.show_toast(format!("ERR: {short}"));
            }
        }
        UiInputEvent::OpenSoundPresets => {
            rt.open_sound_preset_browser();
            rt.refresh_oled_and_leds();
            rt.state_rev = rt.state_rev.wrapping_add(1);
        }
        UiInputEvent::OpenTrackKits => {
            rt.overlay = tbd16_core::Overlay::None;
            rt.screen = Screen::TrackKitBrowser;
            rt.refresh_oled_and_leds();
            rt.state_rev = rt.state_rev.wrapping_add(1);
        }
        UiInputEvent::OpenSdSamples => {
            rt.overlay = tbd16_core::Overlay::None;
            rt.screen = Screen::SdSampleBrowser;
            rt.refresh_oled_and_leds();
            rt.state_rev = rt.state_rev.wrapping_add(1);
        }
        UiInputEvent::OpenCtagBrowser => {
            rt.screen = Screen::CtagPluginBrowser;
            rt.state_rev = rt.state_rev.wrapping_add(1);
        }
        UiInputEvent::ResetGroovebox => {
            let _ = rt.switch_ctag_plugin("GrooveBoxRack");
            rt.state_rev = rt.state_rev.wrapping_add(1);
        }
        UiInputEvent::SaveTrackPreset => {
            let _ = rt.save_active_track_preset();
            rt.refresh_oled_and_leds();
            rt.state_rev = rt.state_rev.wrapping_add(1);
        }
        UiInputEvent::SaveUserKit => {
            let _ = rt.save_current_track_kit();
            rt.refresh_oled_and_leds();
            rt.state_rev = rt.state_rev.wrapping_add(1);
        }
        UiInputEvent::ToggleInputSampling => {
            if rt.input_recording {
                let _ = rt.finish_input_sampling();
            } else {
                rt.start_input_sampling();
            }
            rt.refresh_oled_and_leds();
            rt.state_rev = rt.state_rev.wrapping_add(1);
        }
        UiInputEvent::ToggleMidiOutAll => {
            let all = !rt.sequencer.midi_out_all_tracks;
            rt.sequencer.midi_out_all_tracks = all;
            rt.show_toast(if all {
                "MIDI OUT: ALL TRKS"
            } else {
                "MIDI OUT: EXT ONLY"
            });
            rt.refresh_oled_and_leds();
            rt.state_rev = rt.state_rev.wrapping_add(1);
        }
    }
}
