pub mod geometry;
pub mod key_overlay;
pub mod keymap;
pub mod renderer;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use tbd16_core::{ButtonId, EncoderId, Tbd16Runtime, UiAction, UiRenderSnapshot};

use crate::geometry::{all_step_buttons, AUX_BUTTONS_MM, ENCODERS_MM, PANEL_W_MM};
use crate::key_overlay::{KeyOverlay, OverlayOutcome};
use crate::keymap::{Control, Keymap, OVERLAY_KEY};
use crate::renderer::{FastHardwareCanvas, PanelFrame, FRAME_MARGIN_RATIO};

/// Holding an encoder push this long gives a long press instead of a click.
pub const LONG_PRESS: Duration = Duration::from_millis(500);

/// Editor window size in logical pixels (the panel is square).
pub const EDITOR_WIDTH: u32 = 600;
pub const EDITOR_HEIGHT: u32 = 600;

/// Backing resolution of the rendered panel, 1.5x the window size for Retina displays.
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

/// Turns pointer and keyboard input into `UiInputEvent`s and redraws the panel when it changes.
pub struct Tbd16HardwareController {
    canvas: FastHardwareCanvas,
    pub last_snapshot: UiRenderSnapshot,
    mouse_pressed_buttons: HashSet<ButtonId>,
    /// Keys held down, with the control each pushed when it went down (so rebinding a held key
    /// still releases what it pressed).
    held_keys: HashMap<String, Control>,
    /// When each encoder's key push started.
    key_encoder_down: [Option<Instant>; 4],
    active_drag_encoder: Option<ActiveEncoderDrag>,
    keymap: Keymap,
    /// Where rebinding saves the keymap; `None` keeps changes in memory (tests).
    keymap_path: Option<PathBuf>,
    /// Why the saved keymap could not be loaded, shown when the overlay opens.
    keymap_notice: Option<String>,
    overlay: Option<KeyOverlay>,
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
            held_keys: HashMap::new(),
            key_encoder_down: [None; 4],
            active_drag_encoder: None,
            keymap: Keymap::default(),
            keymap_path: None,
            keymap_notice: None,
            overlay: None,
            hovered_button: None,
            hovered_encoder: None,
            dirty: true,
            has_rendered_once: false,
        }
    }

    /// A controller using the keymap saved in the user data folder (see `Keymap::default_path`).
    pub fn with_user_keymap() -> Self {
        let path = Keymap::default_path();
        let (keymap, notice) = Keymap::load(&path);
        Self {
            keymap,
            keymap_path: Some(path),
            keymap_notice: notice,
            ..Self::new()
        }
    }

    pub fn keymap(&self) -> &Keymap {
        &self.keymap
    }

    pub fn overlay_open(&self) -> bool {
        self.overlay.is_some()
    }

    /// Opens or closes the key overlay. Opening releases every held key.
    pub fn toggle_overlay(&mut self) -> Vec<UiInputEvent> {
        self.dirty = true;
        if self.overlay.take().is_some() {
            return Vec::new();
        }
        let mut events = self.release_all_keys();
        events.extend(self.release_mouse());
        self.overlay = Some(KeyOverlay::new(self.keymap_notice.take()));
        events
    }

    fn save_keymap(&mut self) {
        if let Some(path) = &self.keymap_path {
            if let Err(e) = self.keymap.save(path) {
                if let Some(ov) = &mut self.overlay {
                    ov.message = Some(format!("Save failed: {e}"));
                }
            }
        }
    }

    pub fn canvas_size(&self) -> u32 {
        CANVAS_PX
    }

    /// Converts normalized top-left view coordinates `(nx, ny)` in `0.0..=1.0` to mm `(0..110)`.
    fn norm_to_mm(nx: f32, ny: f32) -> (f32, f32) {
        let m = FRAME_MARGIN_RATIO;
        let inner = 1.0 - m * 2.0;
        (
            ((nx - m) / inner) * PANEL_W_MM,
            ((ny - m) / inner) * PANEL_W_MM,
        )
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

    fn key_holds_button(&self, bid: ButtonId) -> bool {
        self.held_keys.values().any(|c| *c == Control::button(bid))
    }

    fn key_holds(&self, control: Control) -> bool {
        self.held_keys.values().any(|c| *c == control)
    }

    /// A key went down (`pressed`) or up. `code` is the W3C physical key name. Repeats of a held
    /// key are ignored, so callers can pass auto-repeat events through unfiltered.
    /// F12 opens the key overlay instead.
    pub fn on_key(&mut self, code: &str, pressed: bool) -> Vec<UiInputEvent> {
        self.on_key_at(code, pressed, Instant::now())
    }

    fn on_key_at(&mut self, code: &str, pressed: bool, now: Instant) -> Vec<UiInputEvent> {
        let mut events = Vec::new();
        if self.overlay.is_some() {
            if pressed {
                let ov = self.overlay.as_mut().expect("overlay");
                match ov.on_key_down(&mut self.keymap, code) {
                    OverlayOutcome::Unchanged => {}
                    OverlayOutcome::KeymapChanged => self.save_keymap(),
                    OverlayOutcome::Close => self.overlay = None,
                }
                self.dirty = true;
            }
            return events;
        }
        if pressed && code == OVERLAY_KEY {
            return self.toggle_overlay();
        }
        if pressed {
            if self.held_keys.contains_key(code) {
                return events;
            }
            let Some(control) = self.keymap.control_for(code) else {
                return events;
            };
            let already = self.key_holds(control);
            self.held_keys.insert(code.to_string(), control);
            if already {
                return events;
            }
            match control {
                Control::Button(b) => {
                    if !self.mouse_pressed_buttons.contains(&b.id()) {
                        events.push(UiInputEvent::ButtonPress(b.id()));
                    }
                }
                Control::EncoderPush(i) => self.key_encoder_down[i as usize] = Some(now),
                Control::Back => events.push(UiInputEvent::Escape),
            }
            self.dirty = true;
        } else {
            let Some(control) = self.held_keys.remove(code) else {
                return events;
            };
            if self.key_holds(control) {
                return events;
            }
            match control {
                Control::Button(b) => {
                    if !self.mouse_pressed_buttons.contains(&b.id()) {
                        events.push(UiInputEvent::ButtonRelease(b.id()));
                    }
                }
                Control::EncoderPush(i) => {
                    if let Some(t) = self.key_encoder_down[i as usize].take() {
                        let id = Control::encoder_id(i);
                        events.push(if now.saturating_duration_since(t) >= LONG_PRESS {
                            UiInputEvent::EncoderLongPress(id)
                        } else {
                            UiInputEvent::EncoderClick(id)
                        });
                    }
                }
                Control::Back => {}
            }
            self.dirty = true;
        }
        events
    }

    /// Releases every held key without firing encoder pushes, e.g. when the window loses focus
    /// and key-up events will not arrive.
    pub fn release_all_keys(&mut self) -> Vec<UiInputEvent> {
        let mut events = Vec::new();
        let mut released: Vec<ButtonId> = Vec::new();
        for (_, control) in self.held_keys.drain() {
            if let Control::Button(b) = control {
                let bid = b.id();
                if !released.contains(&bid) && !self.mouse_pressed_buttons.contains(&bid) {
                    released.push(bid);
                    events.push(UiInputEvent::ButtonRelease(bid));
                }
            }
        }
        if self.key_encoder_down.iter().any(Option::is_some) || !events.is_empty() {
            self.dirty = true;
        }
        self.key_encoder_down = [None; 4];
        events
    }

    /// Whether any key is held down.
    pub fn keys_held(&self) -> bool {
        !self.held_keys.is_empty()
    }

    pub fn on_mouse_down(&mut self, nx: f32, ny: f32, _click_count: i32) -> Vec<UiInputEvent> {
        let mut events = Vec::new();
        let (mx, my) = Self::norm_to_mm(nx, ny);
        if let Some(ov) = &mut self.overlay {
            ov.select(key_overlay::control_at(mx, my));
            self.dirty = true;
            return events;
        }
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
                if !self.key_holds_button(bid) {
                    events.push(UiInputEvent::ButtonPress(bid));
                }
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
                // One encoder step per 2.5 px of vertical drag.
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

    /// Lets go of whatever the mouse holds without firing an encoder push.
    fn release_mouse(&mut self) -> Vec<UiInputEvent> {
        if self.active_drag_encoder.take().is_some() {
            self.dirty = true;
        }
        let mut events = Vec::new();
        for bid in std::mem::take(&mut self.mouse_pressed_buttons) {
            if !self.key_holds_button(bid) {
                events.push(UiInputEvent::ButtonRelease(bid));
            }
            self.dirty = true;
        }
        events
    }

    pub fn on_mouse_up(&mut self) -> Vec<UiInputEvent> {
        let mut events = Vec::new();
        if let Some(drag) = self.active_drag_encoder.take() {
            if !drag.dragged {
                if drag.pressed_at.elapsed() >= LONG_PRESS {
                    events.push(UiInputEvent::EncoderLongPress(drag.id));
                } else {
                    events.push(UiInputEvent::EncoderClick(drag.id));
                }
            }
            self.dirty = true;
        }
        if !self.mouse_pressed_buttons.is_empty() {
            for bid in std::mem::take(&mut self.mouse_pressed_buttons) {
                if !self.key_holds_button(bid) {
                    events.push(UiInputEvent::ButtonRelease(bid));
                }
            }
            self.dirty = true;
        }
        events
    }

    pub fn on_scroll(&mut self, nx: f32, ny: f32, delta_y: f32) -> Vec<UiInputEvent> {
        let mut events = Vec::new();
        if self.overlay.is_some() {
            return events;
        }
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

    /// Takes the latest runtime state and re-composites only if something visible changed.
    /// Returns the new premultiplied RGBA8 frame, or `None` when nothing changed.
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
            .or_else(|| self.key_encoder_down.iter().position(Option::is_some));

        let mut combined_pressed = self.mouse_pressed_buttons.clone();
        combined_pressed.extend(self.held_keys.values().filter_map(|c| match c {
            Control::Button(b) => Some(b.id()),
            _ => None,
        }));

        let (overlay_oled, badges) = match &self.overlay {
            Some(ov) => (Some(ov.oled(&self.keymap)), ov.badges(&self.keymap)),
            None => (None, Vec::new()),
        };
        self.canvas.composite(&PanelFrame {
            oled: overlay_oled.as_ref().unwrap_or(&self.last_snapshot.oled),
            leds: &self.last_snapshot.leds,
            encoder_angles: &self.last_snapshot.encoder_angles,
            pressed_buttons: &combined_pressed,
            hovered_button: self.hovered_button,
            hovered_encoder: self.hovered_encoder,
            pressed_encoder,
            key_badges: &badges,
        });
        self.dirty = false;
        self.has_rendered_once = true;
        Some(self.canvas.premultiplied_rgba())
    }

    /// The last composited frame with straight alpha (for egui textures).
    pub fn unpremultiplied_rgba(&self) -> Vec<u8> {
        self.canvas.unpremultiplied_rgba()
    }

    /// Opens a native file dialog for `action`. Blocks until the user picks a file or cancels.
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

/// Renders the panel for `runtime`'s current state to a `size_px` square PNG, without a window.
pub fn render_panel_png(
    runtime: &mut Tbd16Runtime,
    output_path: &std::path::Path,
    size_px: u32,
) -> Result<(), String> {
    runtime.refresh_oled_and_leds();
    let mut canvas = FastHardwareCanvas::new(size_px);
    canvas.composite(&PanelFrame {
        oled: &runtime.oled,
        leds: &runtime.leds,
        encoder_angles: &runtime.encoder_angles,
        pressed_buttons: &HashSet::new(),
        hovered_button: None,
        hovered_encoder: None,
        pressed_encoder: None,
        key_badges: &[],
    });
    canvas.save_png(output_path)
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
            assert!(
                down.is_empty(),
                "press alone should depress knob, not fire click yet"
            );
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
            drag.iter()
                .any(|e| matches!(e, UiInputEvent::EncoderTurn(EncoderId::Knob1, d) if *d > 0)),
            "dragging upward should turn Knob1 clockwise, got {:?}",
            drag
        );
        let up = ctrl.on_mouse_up();
        assert!(
            up.is_empty(),
            "releasing after drag must not emit EncoderClick"
        );
    }

    #[test]
    fn scrolling_over_a_knob_turns_it_one_detent() {
        let mut ctrl = Tbd16HardwareController::new();
        for enc in ENCODERS_MM.iter() {
            let (nx, ny) = mm_to_norm(enc.x, enc.y);
            assert!(matches!(
                ctrl.on_scroll(nx, ny, 3.0).as_slice(),
                [UiInputEvent::EncoderTurn(id, 1)] if *id == enc.id
            ));
            assert!(matches!(
                ctrl.on_scroll(nx, ny, -0.5).as_slice(),
                [UiInputEvent::EncoderTurn(id, -1)] if *id == enc.id
            ));
            assert!(ctrl.on_scroll(nx, ny, 0.05).is_empty(), "tiny scroll");
        }
        // Off the knobs, or with the key overlay open, scrolling does nothing
        let step0 = all_step_buttons()[0];
        let (nx, ny) = mm_to_norm(step0.x, step0.y);
        assert!(ctrl.on_scroll(nx, ny, 3.0).is_empty());
        ctrl.toggle_overlay();
        let (nx, ny) = mm_to_norm(ENCODERS_MM[0].x, ENCODERS_MM[0].y);
        assert!(ctrl.on_scroll(nx, ny, 3.0).is_empty());
    }

    #[test]
    fn frames_are_redrawn_only_when_something_visible_changes() {
        let mut ctrl = Tbd16HardwareController::new();
        let snap = UiRenderSnapshot::default();
        assert!(
            ctrl.render_if_needed(Some(snap.clone())).is_some(),
            "first frame"
        );
        assert!(
            ctrl.render_if_needed(Some(snap.clone())).is_none(),
            "unchanged"
        );
        assert!(ctrl.render_if_needed(None).is_none());

        // Runtime changes: OLED, each LED group, knob angles
        let mut changed = snap.clone();
        changed.oled.pixels[100] = !changed.oled.pixels[100];
        assert!(ctrl.render_if_needed(Some(changed.clone())).is_some());
        changed.leds.step_rgb[3] = [1, 2, 3];
        assert!(ctrl.render_if_needed(Some(changed.clone())).is_some());
        changed.leds.rec_led_rgb = [9, 9, 9];
        assert!(ctrl.render_if_needed(Some(changed.clone())).is_some());
        changed.encoder_angles[2] += 0.5;
        assert!(ctrl.render_if_needed(Some(changed.clone())).is_some());
        assert!(ctrl.render_if_needed(Some(changed.clone())).is_none());

        // Hovering a different control redraws; staying on it does not
        let (nx, ny) = mm_to_norm(ENCODERS_MM[1].x, ENCODERS_MM[1].y);
        ctrl.on_mouse_move(nx, ny);
        assert!(ctrl.render_if_needed(None).is_some());
        ctrl.on_mouse_move(nx, ny);
        assert!(ctrl.render_if_needed(None).is_none());
        let step0 = all_step_buttons()[0];
        let (nx, ny) = mm_to_norm(step0.x, step0.y);
        ctrl.on_mouse_move(nx, ny);
        assert!(ctrl.render_if_needed(None).is_some());

        // The key overlay replaces the screen while open
        let before = ctrl.unpremultiplied_rgba();
        ctrl.toggle_overlay();
        assert!(ctrl.overlay_open());
        ctrl.render_if_needed(None).expect("overlay frame");
        assert_ne!(ctrl.unpremultiplied_rgba(), before);
        ctrl.toggle_overlay();
        assert!(!ctrl.overlay_open());
        assert!(ctrl.render_if_needed(None).is_some());
        assert_eq!(ctrl.unpremultiplied_rgba(), before);
    }

    #[test]
    fn opening_the_key_overlay_releases_everything_held() {
        let mut ctrl = Tbd16HardwareController::new();
        ctrl.on_key("ShiftLeft", true);
        let step0 = all_step_buttons()[0];
        let (nx, ny) = mm_to_norm(step0.x, step0.y);
        ctrl.on_mouse_down(nx, ny, 1);
        let released = ctrl.toggle_overlay();
        let releases = |b: ButtonId| {
            released
                .iter()
                .filter(|e| matches!(e, UiInputEvent::ButtonRelease(r) if *r == b))
                .count()
        };
        assert_eq!(releases(ButtonId::Shift), 1, "{released:?}");
        assert_eq!(releases(ButtonId::Step(0)), 1, "{released:?}");
        assert!(!ctrl.key_holds_button(ButtonId::Shift));
        // Closing it releases nothing more
        assert!(ctrl.toggle_overlay().is_empty());
        assert!(Tbd16HardwareController::pick_file_for_action(UiAction::None).is_none());
        assert_eq!(ctrl.canvas_size(), CANVAS_PX);
    }

    #[test]
    fn keyboard_shift_stays_held_across_mouse_clicks() {
        let mut ctrl = Tbd16HardwareController::new();
        let down = ctrl.on_key("ShiftLeft", true);
        assert!(matches!(
            down.as_slice(),
            [UiInputEvent::ButtonPress(ButtonId::Shift)]
        ));

        // Mouse click on step 0 should not release keyboard Shift
        let step0 = all_step_buttons()[0];
        let (nx, ny) = mm_to_norm(step0.x, step0.y);
        let down = ctrl.on_mouse_down(nx, ny, 1);
        assert!(matches!(
            down.as_slice(),
            [UiInputEvent::ButtonPress(ButtonId::Step(0))]
        ));
        let up = ctrl.on_mouse_up();
        assert!(
            matches!(
                up.as_slice(),
                [UiInputEvent::ButtonRelease(ButtonId::Step(0))]
            ),
            "mouse up should only release mouse-pressed Step(0), not keyboard Shift: {:?}",
            up
        );
        assert!(ctrl.key_holds_button(ButtonId::Shift));
    }

    #[test]
    fn keys_press_and_release_buttons_and_ignore_repeats() {
        let mut ctrl = Tbd16HardwareController::new();
        let mut ev = ctrl.on_key("ShiftLeft", true);
        ev.extend(ctrl.on_key("Digit3", true));
        ev.extend(ctrl.on_key("Digit3", true)); // auto-repeat
        ev.extend(ctrl.on_key("KeyQ", true));
        ev.extend(ctrl.on_key("Digit3", false));
        ev.extend(ctrl.on_key("KeyQ", false));
        ev.extend(ctrl.on_key("ShiftLeft", false));
        ev.extend(ctrl.on_key("KeyK", true)); // unbound
        let got: Vec<String> = ev.iter().map(|e| format!("{e:?}")).collect();
        assert_eq!(
            got,
            [
                "ButtonPress(Shift)",
                "ButtonPress(Step(2))",
                "ButtonPress(Step(8))",
                "ButtonRelease(Step(2))",
                "ButtonRelease(Step(8))",
                "ButtonRelease(Shift)",
            ]
        );
        assert!(!ctrl.keys_held());
    }

    #[test]
    fn two_keys_on_one_button_press_it_once() {
        let mut ctrl = Tbd16HardwareController::new();
        assert_eq!(ctrl.on_key("F1", true).len(), 1);
        assert!(ctrl.on_key("BracketLeft", true).is_empty());
        assert!(ctrl.on_key("F1", false).is_empty());
        assert!(matches!(
            ctrl.on_key("BracketLeft", false).as_slice(),
            [UiInputEvent::ButtonRelease(ButtonId::Func1)]
        ));
    }

    #[test]
    fn encoder_keys_click_or_long_press_on_release() {
        let mut ctrl = Tbd16HardwareController::new();
        let t0 = Instant::now();
        assert!(ctrl.on_key_at("KeyS", true, t0).is_empty());
        let ev = ctrl.on_key_at("KeyS", false, t0 + Duration::from_millis(120));
        assert!(matches!(
            ev.as_slice(),
            [UiInputEvent::EncoderClick(EncoderId::Knob2)]
        ));
        ctrl.on_key_at("KeyF", true, t0);
        let ev = ctrl.on_key_at("KeyF", false, t0 + LONG_PRESS);
        assert!(matches!(
            ev.as_slice(),
            [UiInputEvent::EncoderLongPress(EncoderId::Knob4)]
        ));
    }

    #[test]
    fn escape_goes_back_once_per_press() {
        let mut ctrl = Tbd16HardwareController::new();
        assert!(matches!(
            ctrl.on_key("Escape", true).as_slice(),
            [UiInputEvent::Escape]
        ));
        assert!(ctrl.on_key("Escape", true).is_empty());
        assert!(ctrl.on_key("Escape", false).is_empty());
    }

    #[test]
    fn focus_loss_releases_held_buttons_without_pushing_encoders() {
        let mut ctrl = Tbd16HardwareController::new();
        ctrl.on_key("ShiftLeft", true);
        ctrl.on_key("Digit1", true);
        ctrl.on_key("KeyA", true);
        let mut ev: Vec<String> = ctrl
            .release_all_keys()
            .iter()
            .map(|e| format!("{e:?}"))
            .collect();
        ev.sort();
        assert_eq!(ev, ["ButtonRelease(Shift)", "ButtonRelease(Step(0))"]);
        assert!(ctrl.on_key("KeyA", false).is_empty());
        assert!(!ctrl.keys_held());
    }

    #[test]
    fn rebinding_a_held_key_still_releases_what_it_pressed() {
        let mut ctrl = Tbd16HardwareController::new();
        ctrl.on_key("Space", true);
        ctrl.keymap.bind("Space", Control::button(ButtonId::Rec));
        assert!(matches!(
            ctrl.on_key("Space", false).as_slice(),
            [UiInputEvent::ButtonRelease(ButtonId::Play)]
        ));
    }

    #[test]
    fn f12_overlay_swallows_keys_and_rebinds() {
        let mut ctrl = Tbd16HardwareController::new();
        ctrl.on_key("ShiftLeft", true);
        let ev = ctrl.on_key("F12", true);
        assert!(matches!(
            ev.as_slice(),
            [UiInputEvent::ButtonRelease(ButtonId::Shift)]
        ));
        assert!(ctrl.overlay_open());
        assert!(ctrl.on_key("ShiftLeft", false).is_empty());

        // Click PLAY, press P: P now pushes PLAY.
        let play = AUX_BUTTONS_MM
            .iter()
            .find(|b| b.id == ButtonId::Play)
            .unwrap();
        let (nx, ny) = mm_to_norm(play.x, play.y);
        assert!(ctrl.on_mouse_down(nx, ny, 1).is_empty());
        assert!(ctrl.on_mouse_up().is_empty());
        assert!(ctrl.on_key("KeyP", true).is_empty());
        assert!(ctrl.on_key("KeyP", false).is_empty());
        assert!(ctrl.render_if_needed(None).is_some());

        ctrl.on_key("F12", true);
        assert!(!ctrl.overlay_open());
        assert!(matches!(
            ctrl.on_key("KeyP", true).as_slice(),
            [UiInputEvent::ButtonPress(ButtonId::Play)]
        ));
    }

    #[test]
    fn letter_buttons_are_wired_to_the_functions_their_labels_name() {
        use crate::geometry::ButtonStyle;
        let id_of = |c| {
            AUX_BUTTONS_MM
                .iter()
                .find(|b| b.style == ButtonStyle::DarkLetter(c))
                .map(|b| b.id)
        };
        assert_eq!(id_of('x'), Some(ButtonId::Func3));
        assert_eq!(id_of('y'), Some(ButtonId::Func4));
        assert_eq!(id_of('a'), Some(ButtonId::Func5));
        assert_eq!(id_of('b'), Some(ButtonId::Func6));
    }

    #[test]
    fn renders_clean_hardware_frame() {
        let mut rt = Tbd16Runtime::new().expect("runtime");
        let out = std::env::temp_dir().join(format!("zs16-render-test-{}.png", std::process::id()));
        render_panel_png(&mut rt, &out, 900).expect("render png");
        let len = std::fs::metadata(&out).unwrap().len();
        let _ = std::fs::remove_file(&out);
        assert!(len > 20_000);
    }
}
