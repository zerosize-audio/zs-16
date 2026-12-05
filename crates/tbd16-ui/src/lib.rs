pub mod geometry;
pub mod renderer;

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use tbd16_core::{ButtonId, EncoderId, Tbd16Runtime, UiAction, UiRenderSnapshot};

use crate::geometry::{all_step_buttons, AUX_BUTTONS_MM, ENCODERS_MM, PANEL_W_MM};
use crate::renderer::{FastHardwareCanvas, HardwareSurfaceRenderer, FRAME_MARGIN_RATIO};

/// Default VST/CLAP/AU editor window dimensions (clean crisp square matching the 110x110 mm TBD-16)
pub const EDITOR_WIDTH: u32 = 600;
pub const EDITOR_HEIGHT: u32 = 600;

/// Retina-crisp backing resolution for the CoreGraphics/CALayer hardware canvas
pub const CANVAS_PX: u32 = 900;

/// Discrete UI input events dispatched from the native window to `Tbd16Runtime`
#[derive(Debug, Clone)]
pub enum UiInputEvent {
    ButtonPress(ButtonId),
    ButtonRelease(ButtonId),
    EncoderTurn(EncoderId, i32),
    EncoderClick(EncoderId),
    EncoderLongPress(EncoderId),
    Escape,
    LoadFile(PathBuf),
    OpenSoundPresets,
    OpenTrackKits,
    OpenSdSamples,
    OpenCtagBrowser,
    ResetGroovebox,
    SaveTrackPreset,
    SaveUserKit,
    ToggleInputSampling,
    ToggleMidiOutAll,
}

#[derive(Debug, Clone, Copy)]
struct ActiveEncoderDrag {
    id: EncoderId,
    idx: usize,
    start_x: f32,
    start_y: f32,
    last_y: f32,
    accum: f32,
    dragged: bool,
    pressed_at: Instant,
}

/// Platform-agnostic interactive controller + fast premultiplied-RGBA8 hardware compositor.
/// Zero OpenGL dependency — drives native macOS CoreGraphics/CALayer directly!
pub struct Tbd16HardwareController {
    canvas: FastHardwareCanvas,
    pub last_snapshot: UiRenderSnapshot,
    mouse_pressed_buttons: HashSet<ButtonId>,
    key_pressed_buttons: HashSet<ButtonId>,
    active_drag_encoder: Option<ActiveEncoderDrag>,
    key_pressed_encoder: Option<usize>,
    hovered_button: Option<ButtonId>,
    hovered_encoder: Option<usize>,
    dirty: bool,
    has_rendered_once: bool,
}

impl Default for Tbd16HardwareController {
    fn default() -> Self {
        Self::new()
    }
}

impl Tbd16HardwareController {
    pub fn new() -> Self {
        Self {
            canvas: FastHardwareCanvas::new(CANVAS_PX),
            last_snapshot: UiRenderSnapshot::default(),
            mouse_pressed_buttons: HashSet::new(),
            key_pressed_buttons: HashSet::new(),
            active_drag_encoder: None,
            key_pressed_encoder: None,
            hovered_button: None,
            hovered_encoder: None,
            dirty: true,
            has_rendered_once: false,
        }
    }

    pub fn canvas_size(&self) -> u32 {
        CANVAS_PX
    }

    /// Converts normalized top-left view coordinates `(nx, ny)` in `0.0..=1.0` to mm `(0..110)`.
    fn norm_to_mm(nx: f32, ny: f32) -> (f32, f32) {
        let m = FRAME_MARGIN_RATIO;
        let inner = 1.0 - m * 2.0;
        (((nx - m) / inner) * PANEL_W_MM, ((ny - m) / inner) * PANEL_W_MM)
    }

    pub fn on_mouse_move(&mut self, nx: f32, ny: f32) {
        let (mx, my) = Self::norm_to_mm(nx, ny);
        let next_enc = hit_test_encoder(mx, my);
        let next_btn = if next_enc.is_none() {
            hit_test_button(mx, my)
        } else {
            None
        };
        if next_enc != self.hovered_encoder || next_btn != self.hovered_button {
            self.hovered_encoder = next_enc;
            self.hovered_button = next_btn;
            self.dirty = true;
        }
    }

    /// Updates visual button-depressed state for keyboard shortcuts (SHIFT, HYPER, steps, etc.)
    pub fn set_button_visual(&mut self, bid: ButtonId, pressed: bool) {
        let changed = if pressed {
            self.key_pressed_buttons.insert(bid)
        } else {
            self.key_pressed_buttons.remove(&bid)
        };
        if changed {
            self.dirty = true;
        }
    }

    /// Updates visual encoder-depressed state for keyboard encoder clicks (F3-F6)
    pub fn set_encoder_visual(&mut self, idx: Option<usize>) {
        if self.key_pressed_encoder != idx {
            self.key_pressed_encoder = idx;
            self.dirty = true;
        }
    }

    pub fn on_mouse_down(&mut self, nx: f32, ny: f32, _click_count: i32) -> Vec<UiInputEvent> {
        let mut events = Vec::new();
        let (mx, my) = Self::norm_to_mm(nx, ny);
        if let Some(eidx) = hit_test_encoder(mx, my) {
            let id = ENCODERS_MM[eidx].id;
            // Start press on encoder: release without dragging fires click (<500ms) or long-press (>=500ms)!
            self.active_drag_encoder = Some(ActiveEncoderDrag {
                id,
                idx: eidx,
                start_x: nx,
                start_y: ny,
                last_y: ny,
                accum: 0.0,
                dragged: false,
                pressed_at: Instant::now(),
            });
            self.hovered_encoder = Some(eidx);
            self.dirty = true;
        } else if let Some(bid) = hit_test_button(mx, my) {
            if self.mouse_pressed_buttons.insert(bid) {
                events.push(UiInputEvent::ButtonPress(bid));
                self.dirty = true;
            }
        }
        events
    }

    pub fn on_mouse_drag(&mut self, nx: f32, ny: f32) -> Vec<UiInputEvent> {
        let mut events = Vec::new();
        if let Some(ref mut drag) = self.active_drag_encoder {
            let moved_px = ((nx - drag.start_x).hypot(ny - drag.start_y)) * (EDITOR_HEIGHT as f32);
            if !drag.dragged && moved_px >= 3.0 {
                drag.dragged = true;
                self.dirty = true;
            }
            if drag.dragged {
                // Match official TBD-16 Web UI panel-runtime.mjs responsiveness (~2.5 px per step)
                let dy_px = (drag.last_y - ny) * (EDITOR_HEIGHT as f32);
                drag.last_y = ny;
                drag.accum += dy_px;
                let step_px = 2.5;
                while drag.accum.abs() >= step_px {
                    let dir = if drag.accum > 0.0 { 1 } else { -1 };
                    drag.accum -= dir as f32 * step_px;
                    events.push(UiInputEvent::EncoderTurn(drag.id, dir));
                    self.dirty = true;
                }
            } else {
                drag.last_y = ny;
            }
        }
        events
    }

    pub fn on_mouse_up(&mut self) -> Vec<UiInputEvent> {
        let mut events = Vec::new();
        if let Some(drag) = self.active_drag_encoder.take() {
            if !drag.dragged {
                if drag.pressed_at.elapsed() >= Duration::from_millis(500) {
                    events.push(UiInputEvent::EncoderLongPress(drag.id));
                } else {
                    events.push(UiInputEvent::EncoderClick(drag.id));
                }
            }
            self.dirty = true;
        }
        if !self.mouse_pressed_buttons.is_empty() {
            for bid in self.mouse_pressed_buttons.drain() {
                if !self.key_pressed_buttons.contains(&bid) {
                    events.push(UiInputEvent::ButtonRelease(bid));
                }
            }
            self.dirty = true;
        }
        events
    }

    pub fn on_scroll(&mut self, nx: f32, ny: f32, delta_y: f32) -> Vec<UiInputEvent> {
        let mut events = Vec::new();
        let (mx, my) = Self::norm_to_mm(nx, ny);
        if let Some(eidx) = hit_test_encoder(mx, my) {
            let steps = if delta_y > 0.1 {
                1
            } else if delta_y < -0.1 {
                -1
            } else {
                0
            };
            if steps != 0 {
                events.push(UiInputEvent::EncoderTurn(ENCODERS_MM[eidx].id, steps));
                self.dirty = true;
            }
        }
        events
    }

    /// Updates visual state from `snapshot` and re-composites ONLY if pixels actually changed.
    /// Returns `Some(premultiplied_rgba8)` when a new frame is ready, or `None` (0.0ms CPU!) if idle.
    pub fn render_if_needed(&mut self, snapshot: Option<UiRenderSnapshot>) -> Option<&[u8]> {
        if let Some(snap) = snapshot {
            if !self.has_rendered_once
                || snap.oled != self.last_snapshot.oled
                || snap.leds.func1_rgb != self.last_snapshot.leds.func1_rgb
                || snap.leds.func2_rgb != self.last_snapshot.leds.func2_rgb
                || snap.leds.rec_led_rgb != self.last_snapshot.leds.rec_led_rgb
                || snap.leds.step_rgb != self.last_snapshot.leds.step_rgb
                || snap.encoder_angles != self.last_snapshot.encoder_angles
            {
                self.last_snapshot = snap;
                self.dirty = true;
            }
        }

        if !self.dirty && self.has_rendered_once {
            return None;
        }

        let pressed_encoder = self
            .active_drag_encoder
            .filter(|d| !d.dragged)
            .map(|d| d.idx)
            .or(self.key_pressed_encoder);

        let mut combined_pressed = self.mouse_pressed_buttons.clone();
        combined_pressed.extend(self.key_pressed_buttons.iter().copied());

        self.canvas.composite(
            &self.last_snapshot.oled,
            &self.last_snapshot.leds,
            &self.last_snapshot.encoder_angles,
            &combined_pressed,
            self.hovered_button,
            self.hovered_encoder,
            pressed_encoder,
        );
        self.dirty = false;
        self.has_rendered_once = true;
        Some(self.canvas.premultiplied_rgba())
    }

    /// Opens native OS file dialog for the requested TBD-16 firmware/ROM/preset action
    pub fn pick_file_for_action(action: UiAction) -> Option<PathBuf> {
        let dialog = match action {
            UiAction::OpenFirmwareFilePicker => rfd::FileDialog::new()
                .set_title("Load Firmware / WAV / ROM / Plugin")
                .add_filter(
                    "TBD Firmware & Samples",
                    &["wav", "uf2", "bin", "tbd", "json", "dylib", "so"],
                ),
            UiAction::OpenWavSampleFilePicker => rfd::FileDialog::new()
                .set_title("Load WAV Sample to Active Track")
                .add_filter("WAV Audio", &["wav", "WAV"]),
            UiAction::OpenSampleRomFilePicker => rfd::FileDialog::new()
                .set_title("Load Sample ROM (.tbd)")
                .add_filter("TBD Sample ROM", &["tbd", "srom"]),
            UiAction::OpenPresetFilePicker => rfd::FileDialog::new()
                .set_title("Load Kit / Preset / Project (.json)")
                .add_filter("JSON Kit / Preset", &["json"]),
            UiAction::None => return None,
        };
        dialog.pick_file()
    }
}

pub fn hit_test_encoder(x_mm: f32, y_mm: f32) -> Option<usize> {
    for (i, e) in ENCODERS_MM.iter().enumerate() {
        let r = e.diameter * 0.56;
        let dx = x_mm - e.x;
        let dy = y_mm - e.y;
        if dx * dx + dy * dy <= r * r {
            return Some(i);
        }
    }
    None
}

pub fn hit_test_button(x_mm: f32, y_mm: f32) -> Option<ButtonId> {
    for b in AUX_BUTTONS_MM.iter() {
        let r = b.diameter * 0.58;
        let dx = x_mm - b.x;
        let dy = y_mm - b.y;
        if dx * dx + dy * dy <= r * r {
            return Some(b.id);
        }
    }
    for b in all_step_buttons().iter() {
        let r = b.diameter * 0.58;
        let dx = x_mm - b.x;
        let dy = y_mm - b.y;
        if dx * dx + dy * dy <= r * r {
            return Some(b.id);
        }
    }
    None
}

/// Renders a high-resolution PNG screenshot of the TBD-16 hardware panel headlessly
pub fn render_panel_png(
    runtime: &mut Tbd16Runtime,
    output_path: &std::path::Path,
    size_px: u32,
) -> Result<(), String> {
    runtime.refresh_oled_and_leds();
    let mut r = HardwareSurfaceRenderer::new(size_px);
    let pressed = HashSet::new();
    r.render(
        &runtime.oled,
        &runtime.leds,
        &runtime.encoder_angles,
        &pressed,
        None,
        None,
    );
    r.save_png(output_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::PANEL_W_MM;

    fn mm_to_norm(mx: f32, my: f32) -> (f32, f32) {
        let m = FRAME_MARGIN_RATIO;
        let inner = 1.0 - m * 2.0;
        (m + (mx / PANEL_W_MM) * inner, m + (my / PANEL_W_MM) * inner)
    }

    #[test]
    fn single_click_on_all_four_knobs_emits_encoder_click_while_drag_turns() {
        let mut ctrl = Tbd16HardwareController::new();
        for enc in ENCODERS_MM.iter() {
            let (nx, ny) = mm_to_norm(enc.x, enc.y);
            let down = ctrl.on_mouse_down(nx, ny, 1);
            assert!(down.is_empty(), "press alone should depress knob, not fire click yet");
            let up = ctrl.on_mouse_up();
            assert!(
                matches!(up.as_slice(), [UiInputEvent::EncoderClick(id)] if *id == enc.id),
                "single click release should fire EncoderClick({:?}), got {:?}",
                enc.id,
                up
            );
        }

        // Dragging vertically turns encoder and does NOT fire click on mouse_up
        let enc = ENCODERS_MM[0];
        let (nx, ny) = mm_to_norm(enc.x, enc.y);
        ctrl.on_mouse_down(nx, ny, 1);
        let drag = ctrl.on_mouse_drag(nx, ny - 0.04);
        assert!(
            drag.iter().any(|e| matches!(e, UiInputEvent::EncoderTurn(EncoderId::Knob1, d) if *d > 0)),
            "dragging upward should turn Knob1 clockwise, got {:?}",
            drag
        );
        let up = ctrl.on_mouse_up();
        assert!(up.is_empty(), "releasing after drag must not emit EncoderClick");
    }

    #[test]
    fn keyboard_shift_stays_held_across_mouse_clicks() {
        let mut ctrl = Tbd16HardwareController::new();
        ctrl.set_button_visual(ButtonId::Shift, true);

        // Mouse click on step 0 should not release keyboard Shift
        let step0 = all_step_buttons()[0];
        let (nx, ny) = mm_to_norm(step0.x, step0.y);
        let down = ctrl.on_mouse_down(nx, ny, 1);
        assert!(matches!(down.as_slice(), [UiInputEvent::ButtonPress(ButtonId::Step(0))]));
        let up = ctrl.on_mouse_up();
        assert!(
            matches!(up.as_slice(), [UiInputEvent::ButtonRelease(ButtonId::Step(0))]),
            "mouse up should only release mouse-pressed Step(0), not keyboard Shift: {:?}",
            up
        );
        assert!(ctrl.key_pressed_buttons.contains(&ButtonId::Shift));
    }

    #[test]
    fn renders_clean_hardware_frame() {
        let mut rt = Tbd16Runtime::new().expect("runtime");
        let out = std::env::temp_dir().join("tbd16_v4_shadows.png");
        render_panel_png(&mut rt, &out, 900).expect("render png");
        assert!(std::fs::metadata(&out).unwrap().len() > 20_000);
    }
}
