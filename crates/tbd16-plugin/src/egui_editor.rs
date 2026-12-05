//! Editor for Linux and Windows: the same tiny-skia panel as on macOS, shown as an egui texture.
//! macOS uses `macos_editor` instead, which avoids OpenGL entirely.

use std::sync::Arc;
use std::time::Duration;

use nih_plug::prelude::*;
use nih_plug_egui::egui::{
    self, Color32, ColorImage, Key, Pos2, Rect, Sense, TextureHandle, TextureOptions, Vec2,
};
use nih_plug_egui::{create_egui_editor, EguiState};
use parking_lot::Mutex;

use tbd16_core::{ButtonId, EncoderId, Tbd16Runtime, UiAction};
use tbd16_ui::{Tbd16HardwareController, UiInputEvent, EDITOR_HEIGHT, EDITOR_WIDTH};

use crate::editor_common;

struct EditorState {
    controller: Tbd16HardwareController,
    tex: Option<TextureHandle>,
    /// A file dialog asked for last frame. It opens at the start of the next frame, before
    /// egui lays anything out.
    pending_dialog: Option<UiAction>,
    shift_down: bool,
    alt_down: bool,
}

/// F3–F6 push encoders 1–4.
const ENCODER_KEYS: [(Key, usize, EncoderId); 4] = [
    (Key::F3, 0, EncoderId::Knob1),
    (Key::F4, 1, EncoderId::Knob2),
    (Key::F5, 2, EncoderId::Knob3),
    (Key::F6, 3, EncoderId::Knob4),
];

/// The same layout as the macOS editor; see the README's key table.
const BUTTON_KEYS: [(Key, ButtonId); 31] = [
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
];

pub fn create_cross_platform_editor(runtime: Arc<Mutex<Tbd16Runtime>>) -> Option<Box<dyn Editor>> {
    let state = EditorState {
        controller: Tbd16HardwareController::new(),
        tex: None,
        pending_dialog: None,
        shift_down: false,
        alt_down: false,
    };

    create_egui_editor(
        EguiState::from_size(EDITOR_WIDTH, EDITOR_HEIGHT),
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
            keyboard_and_drop_events(ctx, st, &mut events);
            dispatch(&runtime, st, events);

            update_texture(ctx, &runtime, st);
            let pointer_events = draw_panel(ctx, st);
            dispatch(&runtime, st, pointer_events);
        },
    )
}

/// Applies `events` (waiting for the lock, so none are lost) and remembers a dialog request.
fn dispatch(runtime: &Mutex<Tbd16Runtime>, st: &mut EditorState, events: Vec<UiInputEvent>) {
    if events.is_empty() {
        return;
    }
    if let Some(action) = editor_common::apply_ui_events(runtime, events) {
        st.pending_dialog = Some(action);
    }
}

fn press_or_release(b: ButtonId, pressed: bool) -> UiInputEvent {
    if pressed {
        UiInputEvent::ButtonPress(b)
    } else {
        UiInputEvent::ButtonRelease(b)
    }
}

fn keyboard_and_drop_events(
    ctx: &egui::Context,
    st: &mut EditorState,
    events: &mut Vec<UiInputEvent>,
) {
    ctx.input(|i| {
        events.extend(
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .map(UiInputEvent::LoadFile),
        );

        // Shift and Alt act as the panel's SHIFT and HYPER buttons.
        if i.modifiers.shift != st.shift_down {
            st.shift_down = i.modifiers.shift;
            st.controller
                .set_button_visual(ButtonId::Shift, st.shift_down);
            events.push(press_or_release(ButtonId::Shift, st.shift_down));
        }
        if i.modifiers.alt != st.alt_down {
            st.alt_down = i.modifiers.alt;
            st.controller
                .set_button_visual(ButtonId::Hyper, st.alt_down);
            events.push(press_or_release(ButtonId::Hyper, st.alt_down));
        }

        if i.key_pressed(Key::Escape) {
            events.push(UiInputEvent::Escape);
        }
        for (key, idx, id) in ENCODER_KEYS {
            if i.key_pressed(key) {
                st.controller.set_encoder_visual(Some(idx));
                events.push(UiInputEvent::EncoderClick(id));
            }
            if i.key_released(key) {
                st.controller.set_encoder_visual(None);
            }
        }
        for (key, b) in BUTTON_KEYS {
            if i.key_pressed(key) {
                st.controller.set_button_visual(b, true);
                events.push(UiInputEvent::ButtonPress(b));
            }
            if i.key_released(key) {
                st.controller.set_button_visual(b, false);
                events.push(UiInputEvent::ButtonRelease(b));
            }
        }
    });
}

fn update_texture(ctx: &egui::Context, runtime: &Mutex<Tbd16Runtime>, st: &mut EditorState) {
    // If the audio thread holds the lock, redraw local changes (hover, presses) only.
    let snapshot = runtime.try_lock().map(|mut rt| rt.ui_snapshot());
    if st.controller.render_if_needed(snapshot).is_none() {
        return;
    }
    let size = st.controller.canvas_size() as usize;
    let img =
        ColorImage::from_rgba_unmultiplied([size, size], &st.controller.unpremultiplied_rgba());
    match &mut st.tex {
        Some(tex) => tex.set(img, TextureOptions::LINEAR),
        None => st.tex = Some(ctx.load_texture("zs16_panel", img, TextureOptions::LINEAR)),
    }
}

/// Draws the panel centred in the window and returns the events the pointer produced.
fn draw_panel(ctx: &egui::Context, st: &mut EditorState) -> Vec<UiInputEvent> {
    let mut events = Vec::new();
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(Color32::from_rgb(24, 26, 29)))
        .show(ctx, |ui| {
            let avail = ui.available_size();
            let side = avail.x.min(avail.y).max(100.0);
            let offset = Vec2::new((avail.x - side) * 0.5, (avail.y - side) * 0.5);
            let (full_rect, _) = ui.allocate_exact_size(avail, Sense::hover());
            let panel_rect = Rect::from_min_size(full_rect.min + offset, Vec2::splat(side));

            let resp = ui.interact(
                panel_rect,
                ui.id().with("zs16_panel"),
                Sense::click_and_drag(),
            );
            let norm = |p: Pos2| {
                (
                    (p.x - panel_rect.min.x) / side,
                    (p.y - panel_rect.min.y) / side,
                )
            };

            if let Some(pos) = resp.hover_pos() {
                let (nx, ny) = norm(pos);
                st.controller.on_mouse_move(nx, ny);
                let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                if scroll.abs() > 1.0 {
                    events.extend(st.controller.on_scroll(nx, ny, scroll));
                }
            }
            if ui.input(|i| i.pointer.primary_pressed()) {
                if let Some(pos) = resp.interact_pointer_pos().or_else(|| resp.hover_pos()) {
                    if panel_rect.contains(pos) {
                        let (nx, ny) = norm(pos);
                        events.extend(st.controller.on_mouse_down(nx, ny, 1));
                    }
                }
            }
            if resp.dragged() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let (nx, ny) = norm(pos);
                    events.extend(st.controller.on_mouse_drag(nx, ny));
                }
            }
            if ui.input(|i| i.pointer.primary_released()) {
                events.extend(st.controller.on_mouse_up());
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
    events
}
