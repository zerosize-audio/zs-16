//! Native macOS AppKit / CoreGraphics Editor implementation for nih-plug.
//! Uses ZERO OpenGL — eliminates all OpenGL context corruption in VCV Rack Pro and other GL hosts.

use std::ffi::{c_char, c_void, CStr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nih_plug::prelude::*;
use parking_lot::Mutex;

use tbd16_core::{ButtonId, EncoderId, Screen, Tbd16Runtime, Tbd16Snapshot, UiAction};
use tbd16_ui::{Tbd16HardwareController, UiInputEvent, EDITOR_HEIGHT, EDITOR_WIDTH};

#[repr(C)]
struct Tbd16ViewCallbacks {
    user_data: *mut c_void,
    on_tick: extern "C" fn(*mut c_void, *mut *const u8, *mut u32, *mut u32) -> i32,
    on_mouse_move: extern "C" fn(*mut c_void, f32, f32),
    on_mouse_down: extern "C" fn(*mut c_void, f32, f32, i32),
    on_mouse_drag: extern "C" fn(*mut c_void, f32, f32),
    on_mouse_up: extern "C" fn(*mut c_void),
    on_scroll: extern "C" fn(*mut c_void, f32, f32, f32),
    on_key: extern "C" fn(*mut c_void, u16, i32),
    on_modifiers: extern "C" fn(*mut c_void, i32, i32),
    on_file_drop: extern "C" fn(*mut c_void, *const c_char),
    on_menu_action: extern "C" fn(*mut c_void, i32),
}

extern "C" {
    fn tbd16_macos_view_create(
        parent_nsview: *mut c_void,
        width: u32,
        height: u32,
        cb: Tbd16ViewCallbacks,
    ) -> *mut c_void;
    fn tbd16_macos_view_destroy(view_ptr: *mut c_void);
}

struct EditorInstance {
    runtime: Arc<Mutex<Tbd16Runtime>>,
    saved_state: Arc<Mutex<String>>,
    controller: Tbd16HardwareController,
    last_saved_rev: u64,
    last_save_time: Instant,
    kb_shift_down: bool,
    kb_alt_down: bool,
}

impl EditorInstance {
    fn apply_events(&mut self, events: Vec<UiInputEvent>) {
        if events.is_empty() {
            return;
        }
        let mut dialog_action = UiAction::None;
        {
            let mut rt = self.runtime.lock();
            for ev in events {
                match ev {
                    UiInputEvent::ButtonPress(b) => {
                        let a = rt.press_button(b);
                        if a != UiAction::None {
                            dialog_action = a;
                        }
                    }
                    UiInputEvent::ButtonRelease(b) => rt.release_button(b),
                    UiInputEvent::EncoderTurn(e, d) => rt.turn_encoder(e, d),
                    UiInputEvent::EncoderClick(e) => {
                        let a = rt.click_encoder(e);
                        if a != UiAction::None {
                            dialog_action = a;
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
        }

        // Open native OS file picker OUTSIDE the audio lock!
        if dialog_action != UiAction::None {
            if let Some(path) = Tbd16HardwareController::pick_file_for_action(dialog_action) {
                let mut rt = self.runtime.lock();
                if let Err(err) = rt.load_firmware_file(&path) {
                    let short: String = err.chars().take(15).collect();
                    rt.show_toast(format!("ERR: {short}"));
                }
            }
        }
    }
}

extern "C" fn cb_on_tick(
    user_data: *mut c_void,
    out_rgba: *mut *const u8,
    out_w: *mut u32,
    out_h: *mut u32,
) -> i32 {
    let inst = unsafe { &mut *(user_data as *mut EditorInstance) };
    let mut persist_snap: Option<Tbd16Snapshot> = None;

    // Microsecond lock: only copy lightweight UI snapshot!
    let ui_snap = if let Some(mut rt) = inst.runtime.try_lock() {
        let snap = rt.ui_snapshot();
        if snap.state_rev != inst.last_saved_rev
            && inst.last_save_time.elapsed() >= Duration::from_millis(500)
        {
            inst.last_saved_rev = snap.state_rev;
            inst.last_save_time = Instant::now();
            persist_snap = Some(rt.snapshot());
        }
        Some(snap)
    } else {
        None
    };

    // Serialize DAW preset OUTSIDE the audio lock
    if let Some(snap_to_save) = persist_snap {
        if let Ok(json) = serde_json::to_string(&snap_to_save) {
            *inst.saved_state.lock() = json;
        }
    }

    let size = inst.controller.canvas_size();
    if let Some(rgba) = inst.controller.render_if_needed(ui_snap) {
        unsafe {
            *out_rgba = rgba.as_ptr();
            *out_w = size;
            *out_h = size;
        }
        1
    } else {
        0
    }
}

extern "C" fn cb_on_mouse_move(user_data: *mut c_void, nx: f32, ny: f32) {
    let inst = unsafe { &mut *(user_data as *mut EditorInstance) };
    inst.controller.on_mouse_move(nx, ny);
}

extern "C" fn cb_on_mouse_down(user_data: *mut c_void, nx: f32, ny: f32, click_count: i32) {
    let inst = unsafe { &mut *(user_data as *mut EditorInstance) };
    let events = inst.controller.on_mouse_down(nx, ny, click_count);
    inst.apply_events(events);
}

extern "C" fn cb_on_mouse_drag(user_data: *mut c_void, nx: f32, ny: f32) {
    let inst = unsafe { &mut *(user_data as *mut EditorInstance) };
    let events = inst.controller.on_mouse_drag(nx, ny);
    inst.apply_events(events);
}

extern "C" fn cb_on_mouse_up(user_data: *mut c_void) {
    let inst = unsafe { &mut *(user_data as *mut EditorInstance) };
    let events = inst.controller.on_mouse_up();
    inst.apply_events(events);
}

extern "C" fn cb_on_scroll(user_data: *mut c_void, nx: f32, ny: f32, delta_y: f32) {
    let inst = unsafe { &mut *(user_data as *mut EditorInstance) };
    let events = inst.controller.on_scroll(nx, ny, delta_y);
    inst.apply_events(events);
}

extern "C" fn cb_on_modifiers(user_data: *mut c_void, shift_down: i32, alt_down: i32) {
    let inst = unsafe { &mut *(user_data as *mut EditorInstance) };
    let shift = shift_down != 0;
    let alt = alt_down != 0;
    let mut events = Vec::new();
    if shift != inst.kb_shift_down {
        inst.kb_shift_down = shift;
        inst.controller.set_button_visual(ButtonId::Shift, shift);
        events.push(if shift {
            UiInputEvent::ButtonPress(ButtonId::Shift)
        } else {
            UiInputEvent::ButtonRelease(ButtonId::Shift)
        });
    }
    if alt != inst.kb_alt_down {
        inst.kb_alt_down = alt;
        inst.controller.set_button_visual(ButtonId::Hyper, alt);
        events.push(if alt {
            UiInputEvent::ButtonPress(ButtonId::Hyper)
        } else {
            UiInputEvent::ButtonRelease(ButtonId::Hyper)
        });
    }
    inst.apply_events(events);
}

extern "C" fn cb_on_key(user_data: *mut c_void, key_code: u16, is_down: i32) {
    let inst = unsafe { &mut *(user_data as *mut EditorInstance) };
    let pressed = is_down != 0;

    // Escape closes overlays / returns to Sound screen
    if key_code == 53 {
        if pressed {
            inst.apply_events(vec![UiInputEvent::Escape]);
        }
        return;
    }

    // F3..F6 click rotary push-encoders Knob1..Knob4
    let enc_click = match key_code {
        99 => Some((0usize, EncoderId::Knob1)),  // F3
        118 => Some((1usize, EncoderId::Knob2)), // F4
        96 => Some((2usize, EncoderId::Knob3)),  // F5
        97 => Some((3usize, EncoderId::Knob4)),  // F6
        _ => None,
    };
    if let Some((idx, eid)) = enc_click {
        inst.controller.set_encoder_visual(if pressed { Some(idx) } else { None });
        if pressed {
            inst.apply_events(vec![UiInputEvent::EncoderClick(eid)]);
        }
        return;
    }

    // Full macOS virtual key code mapping for every TBD-16 hardware button
    // (Hold keyboard Shift for SHIFT combos, Option/Alt for HYPER!)
    let btn = match key_code {
        49 => Some(ButtonId::Play),       // Space
        15 => Some(ButtonId::Rec),        // R
        126 => Some(ButtonId::Up),        // Up Arrow
        125 => Some(ButtonId::Down),      // Down Arrow
        123 => Some(ButtonId::Left),      // Left Arrow
        124 => Some(ButtonId::Right),     // Right Arrow
        122 | 33 => Some(ButtonId::Func1),// F1 or '[' (Project Menu / SHIFT: CTAG Browser)
        120 | 30 => Some(ButtonId::Func2),// F2 or ']' (Global/Mixer / SHIFT: FX1)
        7 => Some(ButtonId::Func3),       // X ('x' button / SHIFT+X: cycle machine)
        16 => Some(ButtonId::Func4),      // Y ('y' button / SHIFT+Y: Quick Jump)
        0 | 36 => Some(ButtonId::Func5),  // A or Return ('a' button / Confirm / Erase)
        11 => Some(ButtonId::Func6),      // B ('b' button / Track Select / SHIFT+B: Mute)
        // Top row Step / Track pads 1..8 -> keys 1..8
        18 => Some(ButtonId::Step(0)),
        19 => Some(ButtonId::Step(1)),
        20 => Some(ButtonId::Step(2)),
        21 => Some(ButtonId::Step(3)),
        23 => Some(ButtonId::Step(4)),
        22 => Some(ButtonId::Step(5)),
        26 => Some(ButtonId::Step(6)),
        28 => Some(ButtonId::Step(7)),
        // Bottom row Step / Track pads 9..16 -> keys S D F G H J K L
        1 => Some(ButtonId::Step(8)),     // S
        2 => Some(ButtonId::Step(9)),     // D
        3 => Some(ButtonId::Step(10)),    // F
        5 => Some(ButtonId::Step(11)),    // G
        4 => Some(ButtonId::Step(12)),    // H
        38 => Some(ButtonId::Step(13)),   // J
        40 => Some(ButtonId::Step(14)),   // K
        37 => Some(ButtonId::Step(15)),   // L
        _ => None,
    };
    if let Some(b) = btn {
        inst.controller.set_button_visual(b, pressed);
        let ev = if pressed {
            UiInputEvent::ButtonPress(b)
        } else {
            UiInputEvent::ButtonRelease(b)
        };
        inst.apply_events(vec![ev]);
    }
}

extern "C" fn cb_on_file_drop(user_data: *mut c_void, utf8_path: *const c_char) {
    if utf8_path.is_null() {
        return;
    }
    let inst = unsafe { &mut *(user_data as *mut EditorInstance) };
    if let Ok(s) = unsafe { CStr::from_ptr(utf8_path) }.to_str() {
        inst.apply_events(vec![UiInputEvent::LoadFile(PathBuf::from(s))]);
    }
}

extern "C" fn cb_on_menu_action(user_data: *mut c_void, action_id: i32) {
    let inst = unsafe { &mut *(user_data as *mut EditorInstance) };
    match action_id {
        1 => {
            if let Some(p) =
                Tbd16HardwareController::pick_file_for_action(UiAction::OpenFirmwareFilePicker)
            {
                inst.apply_events(vec![UiInputEvent::LoadFile(p)]);
            }
        }
        2 => {
            if let Some(p) =
                Tbd16HardwareController::pick_file_for_action(UiAction::OpenSampleRomFilePicker)
            {
                inst.apply_events(vec![UiInputEvent::LoadFile(p)]);
            }
        }
        3 => {
            if let Some(p) =
                Tbd16HardwareController::pick_file_for_action(UiAction::OpenPresetFilePicker)
            {
                inst.apply_events(vec![UiInputEvent::LoadFile(p)]);
            }
        }
        4 => inst.apply_events(vec![UiInputEvent::OpenCtagBrowser]),
        5 => inst.apply_events(vec![UiInputEvent::ResetGroovebox]),
        6 => {
            if let Some(p) =
                Tbd16HardwareController::pick_file_for_action(UiAction::OpenWavSampleFilePicker)
            {
                inst.apply_events(vec![UiInputEvent::LoadFile(p)]);
            }
        }
        7 => inst.apply_events(vec![UiInputEvent::OpenSoundPresets]),
        8 => inst.apply_events(vec![UiInputEvent::OpenTrackKits]),
        9 => inst.apply_events(vec![UiInputEvent::OpenSdSamples]),
        10 => inst.apply_events(vec![UiInputEvent::SaveTrackPreset]),
        11 => inst.apply_events(vec![UiInputEvent::SaveUserKit]),
        12 => inst.apply_events(vec![UiInputEvent::ToggleInputSampling]),
        13 => inst.apply_events(vec![UiInputEvent::ToggleMidiOutAll]),
        _ => {}
    }
}

struct NativeEditorHandle {
    view_ptr: *mut c_void,
    inst_ptr: *mut EditorInstance,
}

unsafe impl Send for NativeEditorHandle {}

impl Drop for NativeEditorHandle {
    fn drop(&mut self) {
        if !self.view_ptr.is_null() {
            unsafe { tbd16_macos_view_destroy(self.view_ptr) };
            self.view_ptr = std::ptr::null_mut();
        }
        if !self.inst_ptr.is_null() {
            unsafe { drop(Box::from_raw(self.inst_ptr)) };
            self.inst_ptr = std::ptr::null_mut();
        }
    }
}

pub struct MacosTbd16Editor {
    runtime: Arc<Mutex<Tbd16Runtime>>,
    saved_state: Arc<Mutex<String>>,
}

impl MacosTbd16Editor {
    pub fn new(runtime: Arc<Mutex<Tbd16Runtime>>, saved_state: Arc<Mutex<String>>) -> Self {
        Self {
            runtime,
            saved_state,
        }
    }
}

impl Editor for MacosTbd16Editor {
    fn spawn(
        &self,
        parent: ParentWindowHandle,
        _context: Arc<dyn GuiContext>,
    ) -> Box<dyn std::any::Any + Send> {
        let parent_nsview = match parent {
            ParentWindowHandle::AppKitNsView(ptr) => ptr,
            _ => std::ptr::null_mut(),
        };

        let inst = Box::new(EditorInstance {
            runtime: self.runtime.clone(),
            saved_state: self.saved_state.clone(),
            controller: Tbd16HardwareController::new(),
            last_saved_rev: 0,
            last_save_time: Instant::now(),
            kb_shift_down: false,
            kb_alt_down: false,
        });
        let inst_ptr = Box::into_raw(inst);

        let callbacks = Tbd16ViewCallbacks {
            user_data: inst_ptr as *mut c_void,
            on_tick: cb_on_tick,
            on_mouse_move: cb_on_mouse_move,
            on_mouse_down: cb_on_mouse_down,
            on_mouse_drag: cb_on_mouse_drag,
            on_mouse_up: cb_on_mouse_up,
            on_scroll: cb_on_scroll,
            on_key: cb_on_key,
            on_modifiers: cb_on_modifiers,
            on_file_drop: cb_on_file_drop,
            on_menu_action: cb_on_menu_action,
        };

        let view_ptr = unsafe {
            tbd16_macos_view_create(parent_nsview, EDITOR_WIDTH, EDITOR_HEIGHT, callbacks)
        };

        Box::new(NativeEditorHandle { view_ptr, inst_ptr })
    }

    fn size(&self) -> (u32, u32) {
        (EDITOR_WIDTH, EDITOR_HEIGHT)
    }

    fn set_scale_factor(&self, _factor: f32) -> bool {
        true
    }

    fn param_value_changed(&self, _id: &str, _normalized_value: f32) {}
    fn param_modulation_changed(&self, _id: &str, _modulation_offset: f32) {}
    fn param_values_changed(&self) {}
}
