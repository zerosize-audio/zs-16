//! Editor for Linux and Windows: the same tiny-skia panel as on macOS, shown as an egui texture.
//! macOS uses `macos_editor` instead, which avoids OpenGL entirely.

use std::sync::Arc;
use std::time::Duration;

use nih_plug::prelude::*;
use nih_plug_egui::egui::{
    self, Color32, ColorImage, Pos2, Rect, Sense, TextureHandle, TextureOptions, Vec2,
};
use nih_plug_egui::{create_egui_editor, EguiState};
use parking_lot::Mutex;

use tbd16_core::{Tbd16Runtime, UiAction};
use tbd16_ui::{Tbd16HardwareController, UiInputEvent, EDITOR_HEIGHT, EDITOR_WIDTH};

use crate::editor_common;

struct EditorState {
    controller: Tbd16HardwareController,
    tex: Option<TextureHandle>,
    /// A file dialog asked for last frame. It opens at the start of the next frame, before
    /// egui lays anything out.
    pending_dialog: Option<UiAction>,
}

/// Where the vendored egui-baseview queues physical key events (`vendor/egui-baseview`, the
/// `PHYSICAL_KEYS_ID` constant): `(W3C code name, pressed, repeat)`.
const PHYSICAL_KEYS_ID: &str = "egui_baseview_physical_keys";

pub fn create_cross_platform_editor(runtime: Arc<Mutex<Tbd16Runtime>>) -> Option<Box<dyn Editor>> {
    let state = EditorState {
        controller: Tbd16HardwareController::with_user_keymap(),
        tex: None,
        pending_dialog: None,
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

fn keyboard_and_drop_events(
    ctx: &egui::Context,
    st: &mut EditorState,
    events: &mut Vec<UiInputEvent>,
) {
    let focus_lost = ctx.input(|i| {
        events.extend(
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .map(UiInputEvent::LoadFile),
        );
        i.raw
            .events
            .iter()
            .any(|e| matches!(e, egui::Event::WindowFocused(false)))
    });

    let keys: Vec<(String, bool, bool)> = ctx
        .data_mut(|d| d.remove_temp(egui::Id::new(PHYSICAL_KEYS_ID)))
        .unwrap_or_default();
    for (code, pressed, repeat) in keys {
        if !repeat {
            events.extend(st.controller.on_key(&code, pressed));
        }
    }
    if focus_lost {
        events.extend(st.controller.release_all_keys());
    }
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
